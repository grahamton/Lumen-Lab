//! Patterns that remember their last frame. Such a pattern keeps a small stored picture that it
//! changes a little in many steps, and its look is drawn from that picture.
//!
//! What happens to a stored picture:
//! - **Another frame rate or a hitch**: the steps follow the clock of the pattern, not the frames. A
//!   frame takes at most [`MOST_STEPS`]. What is over is left out and never caught up, so that a slow
//!   frame does not make the next one slow.
//! - **Frozen**: the clock stands still, so there are no steps.
//! - **Resized or another projector**: nothing. Its size belongs to the pattern, not to the window.
//! - **Switched to another pattern and back**: it is kept, and goes on where it was.
//! - **The same look on two shapes**: one picture for both, as they share a source key.
//! - **Another look with the same pattern**: starts as a copy, so that it has not to grow first.
//! - **The still of a look**: as it is on screen, or else a new one that grows for it (`still.rs`).
//! - **Exported**: a 4K picture and a recording use the stored picture as it is on screen.
//! - **Two looks fading into each other**: give each side its own source key, and each has its own.
//!
//! To add a pattern, write its shader (see `growth.wgsl`), and add its [`Rules`] to [`GROWING`].

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};

use crate::bark::{BARK_WGSL, BarkGrowth};
use crate::filament::{FILAMENT_WGSL, FilamentGrowth};
use crate::file_pattern::FileGrowth;
use crate::ink::{INK_WGSL, InkGrowth};
use crate::light_toys::{Kind, LIGHT_TOYS_WGSL, ToyGrowth};
use crate::lightshow::{LIQUID_WGSL, LiquidGrowth};
use crate::still::STILL_KEY;
use crate::types::{GpuGeneratorType, GpuVisualizerParams, VisualizerUniformsRaw};

/// Most steps that one frame may take: twice what the fastest pattern needs at 30 frames a second.
const MOST_STEPS: u32 = 32;
/// Steps for each frame while a new picture grows, so that it takes about half a second.
const SETTLE_STEPS: u32 = 100;
/// The same for a still picture that grows behind the live one. Fewer, as that must stay smooth.
const BACKGROUND_STEPS: u32 = 50;
/// Steps that are handed to the graphics card at once.
const BATCH: u32 = 128;
/// Stored pictures to keep, also of looks that are not shown now.
const KEPT: usize = 8;
const STORED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const DEVELOPED_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Seconds of the pattern clock until pieces have mostly grown to a new height.
const REGROW_SECS: f64 = 8.0;
/// As far as a jump of Complexity zooms. Beyond it the pieces change at once.
const MOST_ZOOM: f32 = 2.0;
/// Uniforms of one step lie this far apart, as every graphics card can do that.
const STRIDE: u64 = 256;

/// The source key of the main picture.
pub(crate) const MAIN_KEY: &str = "live";

/// How one pattern grows.
struct Rules {
    /// Size of the stored picture.
    size: [u32; 2],
    /// For each second of the pattern clock, which runs at 1 with Pattern speed at 50.
    steps_per_sec: f64,
    /// Steps until a new picture looks right.
    settle: u32,
    /// Entry points of one step. Each reads what the one before it wrote.
    passes: &'static [&'static str],
    /// The picture for the look is this many times wider and higher than the stored one.
    developed_scale: [u32; 2],
    /// How high its pieces are at a Complexity, if a jump of Complexity zooms the whole picture. The
    /// shader gets this height in place of Complexity, and it follows slowly.
    piece_height: Option<fn(f32) -> f32>,
    shader: &'static str,
}

const FERROFLUID: Rules = Rules {
    size: [480, 270],
    steps_per_sec: 240.0,
    settle: 3000,
    passes: &["fs_step"],
    developed_scale: [2, 2],
    piece_height: None,
    shader: concat!(
        include_str!("shaders/growth.wgsl"),
        include_str!("shaders/random.wgsl"),
        include_str!("shaders/ferrofluid_shape.wgsl"),
        include_str!("shaders/ferrofluid_growth.wgsl"),
    ),
};

const ICE_DYE: Rules = Rules {
    size: [480, 270],
    steps_per_sec: 60.0,
    settle: 600,
    passes: &["fs_step"],
    // Two pictures side by side.
    developed_scale: [4, 2],
    piece_height: Some(|complexity| 1.05 - 0.78 * (complexity.clamp(0.0, 100.0) * 0.01).sqrt()),
    shader: concat!(
        include_str!("shaders/growth.wgsl"),
        include_str!("shaders/random.wgsl"),
        include_str!("shaders/ferrofluid_shape.wgsl"),
        include_str!("shaders/icedye_growth.wgsl"),
    ),
};

/// Patterns that remember, and how. Ink Channels, Liquid Light, Filament, Under the Bark, Poi Flowers
/// and Whip Dance remember more and have their own files (`ink.rs`, `lightshow.rs`, `filament.rs`, `bark.rs` and
/// `light_toys.rs`).
const GROWING: [(GpuGeneratorType, &Rules); 2] = [
    (GpuGeneratorType::Ferrofluid, &FERROFLUID),
    (GpuGeneratorType::IceDye, &ICE_DYE),
];

fn rules(pattern: GpuGeneratorType) -> Option<&'static Rules> {
    GROWING
        .iter()
        .find(|(grows, _)| *grows == pattern)
        .map(|(_, rules)| *rules)
}

/// Matches `GrowthUniforms` in `growth.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GrowthUniformsRaw {
    size: [f32; 2],
    time: f32,
    magnet: f32,
    settings: [f32; 2],
    between: f32,
    zoom: f32,
    own: [f32; 4],
    music: [f32; 4],
}

/// Counts steps by the clock of the pattern.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StepClock {
    /// Steps taken since it settled.
    pub taken: u64,
    /// Steps still to go until it looks right.
    pub settling: u32,
    /// The clock of the pattern in steps, when it was last looked at.
    pub seen: f64,
}

impl StepClock {
    /// Steps to take now that the pattern clock stands at `now` steps. Always the same number in all,
    /// however many frames the time is split into.
    fn advance(&mut self, now: f64, was_away: bool, most: u32) -> u32 {
        let seen = std::mem::replace(&mut self.seen, now);
        if was_away || now < seen {
            return 0;
        }
        let steps = (now.floor() - seen.floor()).min(f64::from(most)) as u32;
        self.taken += u64::from(steps);
        steps
    }

    /// Steps to take in this frame, at the start to settle and then to follow the clock.
    /// `settle_steps`: how many to settle with, live and in the background.
    pub fn take(
        &mut self,
        now: f64,
        was_away: bool,
        pace: GrowthPace,
        settle_steps: [u32; 2],
        most: u32,
    ) -> u32 {
        let settle = self.settling.min(match pace {
            GrowthPace::Live => settle_steps[0],
            GrowthPace::Background => settle_steps[1],
            GrowthPace::AtOnce | GrowthPace::Still => u32::MAX,
        });
        self.settling -= settle;
        if pace == GrowthPace::Still {
            settle
        } else if settle > 0 {
            // While it settles, its clock stands still, or everything would rush.
            self.seen = now;
            settle
        } else {
            self.advance(now, was_away, most)
        }
    }

    /// Seconds that the picture has grown for. Not the pattern clock, as steps can be left out.
    fn secs(&self, steps_per_sec: f64) -> f64 {
        // Not from 0, where everything that sways is in line.
        9.0 + (self.taken as f64 + self.seen.fract()) / steps_per_sec
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrowthPace {
    /// A new picture grows over some frames, so that the app never stands still.
    Live,
    /// The same, but slower.
    Background,
    /// A new picture is finished first.
    AtOnce,
    /// The same, and it takes no other steps, for a picture of what is on screen now.
    Still,
}

struct Pipelines {
    seed: wgpu::RenderPipeline,
    passes: Vec<wgpu::RenderPipeline>,
    develop: wgpu::RenderPipeline,
}

struct StoredPicture {
    clock: StepClock,
    /// `now` is read and the other one written, and then they swap.
    pictures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    /// For reading each of the two.
    bind_groups: [wgpu::BindGroup; 2],
    now: usize,
    developed: wgpu::TextureView,
    uniforms: wgpu::Buffer,
    pointer_view: wgpu::TextureView,
    pointer_uniform: wgpu::Buffer,
    last_music: [f32; 4],
    last_pointer: Option<[f32; 2]>,
    last_frame: u64,
    /// How high the pieces are now, for patterns with a `piece_height`.
    pieces: f32,
    /// How much larger the picture is shown, until the pieces have grown.
    zoom: f32,
}

pub(crate) struct Growth {
    ink: InkGrowth,
    liquid: LiquidGrowth,
    filament: FilamentGrowth,
    bark: BarkGrowth,
    toys: ToyGrowth,
    pub files: FileGrowth,
    layout: wgpu::BindGroupLayout,
    pipelines: HashMap<GpuGeneratorType, Pipelines>,
    kept: HashMap<(String, GpuGeneratorType), StoredPicture>,
    frame: u64,
}

/// Draws where the magnet is in the pattern, with the shader of the picture (`fs_pointer`).
pub(crate) type DrawPointer<'a> =
    &'a dyn Fn(&mut wgpu::CommandEncoder, &wgpu::Buffer, &wgpu::TextureView);

impl Growth {
    pub fn new(device: &wgpu::Device) -> Self {
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_growth"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1),
                texture(2),
            ],
        });
        let pipelines = GROWING
            .iter()
            .map(|(pattern, rules)| (*pattern, Pipelines::new(device, &layout, rules)))
            .collect();
        Self {
            ink: InkGrowth::new(device),
            liquid: LiquidGrowth::new(device),
            filament: FilamentGrowth::new(device),
            bark: BarkGrowth::new(device),
            toys: ToyGrowth::new(device),
            files: FileGrowth::new(device),
            layout,
            pipelines,
            kept: HashMap::new(),
            frame: 0,
        }
    }

    /// Call once before the sources of a frame. Drops what was not shown for longest.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.ink.begin_frame();
        self.liquid.begin_frame();
        self.filament.begin_frame();
        self.bark.begin_frame();
        self.toys.begin_frame();
        self.files.begin_frame();
        while self.kept.len() > KEPT {
            let oldest = self
                .kept
                .iter()
                .filter(|(_, stored)| stored.last_frame + 1 < self.frame)
                .min_by_key(|(_, stored)| stored.last_frame)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => self.kept.remove(&key),
                None => break,
            };
        }
    }

    pub fn forget(&mut self) {
        self.ink.forget();
        self.liquid.forget();
        self.filament.forget();
        self.bark.forget();
        self.toys.forget();
        self.files.forget();
        self.kept.clear();
    }

    /// Drops the stored pictures of one source.
    pub fn forget_source(&mut self, key: &str) {
        self.ink.forget_source(key);
        self.liquid.forget_source(key);
        self.filament.forget_source(key);
        self.bark.forget_source(key);
        self.toys.forget_source(key);
        self.files.forget_source(key);
        self.kept.retain(|(source, _), _| source != key);
    }

    /// Whether the picture of a source looks right by now. Always, for a pattern that does not grow.
    pub fn is_grown(&self, key: &str, pattern: GpuGeneratorType, file: u64) -> bool {
        if pattern == GpuGeneratorType::FerroInk {
            return self.ink.is_grown(key);
        }
        if pattern == GpuGeneratorType::LightShow {
            return self.liquid.is_grown(key);
        }
        if pattern == GpuGeneratorType::Filament {
            return self.filament.is_grown(key);
        }
        if pattern == GpuGeneratorType::Bark {
            return self.bark.is_grown(key);
        }
        if let Some(kind) = Kind::of(pattern) {
            return self.toys.is_grown(key, kind);
        }
        if pattern == GpuGeneratorType::File {
            return self.files.is_grown(key, file);
        }
        rules(pattern).is_none()
            || (self.kept.get(&(key.to_string(), pattern)))
                .is_some_and(|stored| stored.clock.settling == 0)
    }

    /// The grown picture of a source, and its clock in seconds.
    pub fn picture(
        &self,
        key: &str,
        pattern: GpuGeneratorType,
        file: u64,
    ) -> Option<(&wgpu::TextureView, f32)> {
        if pattern == GpuGeneratorType::FerroInk {
            return self.ink.picture(key);
        }
        if pattern == GpuGeneratorType::LightShow {
            return self.liquid.picture(key);
        }
        if pattern == GpuGeneratorType::Filament {
            return self.filament.picture(key);
        }
        if pattern == GpuGeneratorType::Bark {
            return self.bark.picture(key);
        }
        if let Some(kind) = Kind::of(pattern) {
            return self.toys.picture(key, kind);
        }
        if pattern == GpuGeneratorType::File {
            return self.files.picture(key, file);
        }
        let rules = rules(pattern)?;
        let stored = self.kept.get(&(key.to_string(), pattern))?;
        let secs = stored.clock.secs(rules.steps_per_sec) as f32;
        Some((&stored.developed, secs))
    }

    /// How much larger the picture of a source has to be shown.
    pub fn zoom(&self, key: &str, pattern: GpuGeneratorType) -> Option<f32> {
        rules(pattern)?.piece_height?;
        Some(self.kept.get(&(key.to_string(), pattern))?.zoom)
    }

    /// Lets the pattern of a source grow until its clock.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        params: &GpuVisualizerParams,
        raw: &VisualizerUniformsRaw,
        pace: GrowthPace,
        draw_pointer: DrawPointer<'_>,
    ) {
        let pattern = params.gen_type;
        if pattern == GpuGeneratorType::FerroInk {
            let height = raw.resolution[1] as u32;
            (self.ink).advance(device, queue, key, params, height, pace);
            return;
        }
        if pattern == GpuGeneratorType::LightShow {
            (self.liquid).advance(device, queue, key, params, pace);
            return;
        }
        if pattern == GpuGeneratorType::Filament {
            let height = raw.resolution[1] as u32;
            (self.filament).advance(device, queue, key, params, height, pace);
            return;
        }
        if pattern == GpuGeneratorType::Bark {
            let height = raw.resolution[1] as u32;
            (self.bark).advance(device, queue, key, params, height, pace);
            return;
        }
        if let Some(kind) = Kind::of(pattern) {
            let height = raw.resolution[1] as u32;
            (self.toys).advance(device, queue, key, kind, params, height, pace);
            return;
        }
        if pattern == GpuGeneratorType::File {
            let height = raw.resolution[1] as u32;
            (self.files).advance(device, queue, key, params, height, pace);
            return;
        }
        let is_still = pace == GrowthPace::Still;
        let Some(rules) = rules(pattern) else {
            return;
        };
        let now = f64::from(params.gen_time) * rules.steps_per_sec;
        let id = (key.to_string(), pattern);
        let created = !self.kept.contains_key(&id);
        if created {
            let copies = key != STILL_KEY;
            let new = self.create(device, queue, rules, pattern, now, params.music, copies);
            self.kept.insert(id.clone(), new);
        }
        let Some(stored) = self.kept.get_mut(&id) else {
            return;
        };
        let pipelines = &self.pipelines[&pattern];

        let was_away = stored.last_frame + 1 < self.frame;
        let is_new = stored.clock.settling == rules.settle;
        let taken = stored.clock.taken;
        let is_settling = stored.clock.settling > 0;
        let settle_steps = [SETTLE_STEPS, BACKGROUND_STEPS];
        let total = (stored.clock).take(now, was_away, pace, settle_steps, MOST_STEPS);
        let steps = if is_settling { 0 } else { total };
        if !is_still {
            stored.last_frame = self.frame;
        }
        if was_away {
            stored.last_pointer = None;
        }
        if let Some(height) = rules.piece_height {
            let wanted = height(params.gen_param1);
            if is_settling {
                stored.pieces = wanted;
            } else if total > 0 {
                let left = (-f64::from(total) / (REGROW_SECS * rules.steps_per_sec)).exp() as f32;
                stored.pieces = (wanted + (stored.pieces - wanted) * left)
                    .clamp(wanted / MOST_ZOOM, wanted * MOST_ZOOM);
            }
            stored.zoom = (wanted / stored.pieces).clamp(1.0 / MOST_ZOOM, MOST_ZOOM);
        }
        let complexity = match rules.piece_height {
            Some(_) => stored.pieces,
            None => params.gen_param1,
        };
        let zoom = stored.zoom;
        if total == 0 && !created {
            return;
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lumenlab_growth_enc"),
        });
        if let Some([x, y]) = params.pointer {
            let [last_x, last_y] = stored.last_pointer.unwrap_or([x, y]);
            let raw = VisualizerUniformsRaw {
                pointer: [x, 1.0 - y, last_x, 1.0 - last_y],
                ..*raw
            };
            queue.write_buffer(&stored.pointer_uniform, 0, bytemuck::bytes_of(&raw));
            draw_pointer(&mut encoder, &stored.pointer_uniform, &stored.pointer_view);
        }

        let last_music = stored.last_music;
        let music = |t: f32| -> [f32; 4] {
            std::array::from_fn(|i| last_music[i] + (params.music[i] - last_music[i]) * t)
        };
        let uniforms = |step: u32| {
            let between = if steps > 0 {
                (step + 1) as f32 / steps as f32
            } else {
                1.0
            };
            let clock = StepClock {
                taken: taken + if steps > 0 { u64::from(step) + 1 } else { 0 },
                settling: 0,
                seen: 0.0,
            };
            GrowthUniformsRaw {
                size: rules.size.map(|side| side as f32),
                time: clock.secs(rules.steps_per_sec) as f32,
                magnet: if params.pointer.is_some() { 1.0 } else { 0.0 },
                settings: [complexity, params.gen_param2],
                between,
                zoom,
                own: params.gen_own,
                music: music(between),
            }
        };
        let mut done = 0;
        loop {
            let count = (total - done).min(BATCH);
            let mut bytes = vec![0u8; (count.max(1) as u64 * STRIDE) as usize];
            for i in 0..count.max(1) {
                let raw = uniforms(done + i);
                let start = (u64::from(i) * STRIDE) as usize;
                let raw = bytemuck::bytes_of(&raw);
                bytes[start..start + raw.len()].copy_from_slice(raw);
            }
            queue.write_buffer(&stored.uniforms, 0, &bytes);
            if done == 0 && is_new {
                stored.draw(&mut encoder, &pipelines.seed, 0);
            }
            for i in 0..count {
                for pass in &pipelines.passes {
                    stored.draw(&mut encoder, pass, i);
                }
            }
            done += count;
            if done >= total {
                draw(
                    &mut encoder,
                    &stored.developed,
                    &pipelines.develop,
                    &stored.bind_groups[stored.now],
                    count.max(1) - 1,
                );
                queue.submit([encoder.finish()]);
                break;
            }
            queue.submit([encoder.finish()]);
            encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_growth_enc"),
            });
        }
        stored.last_music = params.music;
        stored.last_pointer = params.pointer;
    }

    /// With `copies` it starts as a copy of another picture of the pattern, if there is one.
    #[allow(clippy::too_many_arguments)]
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rules: &Rules,
        pattern: GpuGeneratorType,
        now: f64,
        music: [f32; 4],
        copies: bool,
    ) -> StoredPicture {
        let picture = |label, [width, height]: [u32; 2], format, copies| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | copies,
                texture_binding_view_dimension: None,
                view_formats: &[],
            })
        };
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let none = wgpu::TextureUsages::empty();
        let copied = wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST;
        let pictures =
            [(); 2].map(|()| picture("lumenlab_growth", rules.size, STORED_FORMAT, copied));
        let views = [view(&pictures[0]), view(&pictures[1])];
        let developed = view(&picture(
            "lumenlab_growth_developed",
            std::array::from_fn(|i| rules.size[i] * rules.developed_scale[i]),
            DEVELOPED_FORMAT,
            none,
        ));
        let pointer_view = view(&picture(
            "lumenlab_growth_pointer",
            [1, 1],
            STORED_FORMAT,
            none,
        ));
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniforms = buffer("lumenlab_growth_u", u64::from(BATCH) * STRIDE);
        let pointer_uniform = buffer(
            "lumenlab_growth_pointer_u",
            size_of::<VisualizerUniformsRaw>() as u64,
        );
        let bind_groups = [0, 1].map(|i: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_growth"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<GrowthUniformsRaw>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&views[i]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&pointer_view),
                    },
                ],
            })
        });
        let mut new = StoredPicture {
            clock: StepClock {
                taken: 0,
                settling: rules.settle,
                seen: now,
            },
            pictures,
            views,
            bind_groups,
            now: 0,
            developed,
            uniforms,
            pointer_view,
            pointer_uniform,
            last_music: music,
            last_pointer: None,
            last_frame: self.frame,
            pieces: 1.0,
            zoom: 1.0,
        };

        // The main picture, or else the one shown last.
        let other = self
            .kept
            .iter()
            .filter(|((key, grows), stored)| {
                copies
                    && key != STILL_KEY
                    && *grows == pattern
                    && stored.clock.settling < rules.settle
            })
            .max_by_key(|((key, _), stored)| (key == MAIN_KEY, stored.last_frame));
        if let Some((_, other)) = other {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_growth_copy_enc"),
            });
            encoder.copy_texture_to_texture(
                other.pictures[other.now].as_image_copy(),
                new.pictures[0].as_image_copy(),
                new.pictures[0].size(),
            );
            queue.submit([encoder.finish()]);
            (new.pieces, new.zoom) = (other.pieces, other.zoom);
            new.clock = StepClock {
                seen: now,
                ..other.clock
            };
        }
        new
    }
}

impl StoredPicture {
    /// Draws the next picture from the one that is there now.
    fn draw(&mut self, encoder: &mut wgpu::CommandEncoder, pass: &wgpu::RenderPipeline, slot: u32) {
        let next = 1 - self.now;
        draw(
            encoder,
            &self.views[next],
            pass,
            &self.bind_groups[self.now],
            slot,
        );
        self.now = next;
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, rules: &Rules) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_growth_wgsl"),
            source: wgpu::ShaderSource::Wgsl(rules.shader.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_growth"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, format| {
            crate::pipeline::fullscreen_pipeline(
                device,
                "pipe_growth",
                &layout,
                &shader,
                entry,
                &[],
                format,
                None,
            )
        };
        Self {
            seed: pipeline("fs_seed", STORED_FORMAT),
            passes: rules
                .passes
                .iter()
                .map(|entry| pipeline(entry, STORED_FORMAT))
                .collect(),
            develop: pipeline("fs_develop", DEVELOPED_FORMAT),
        }
    }
}

fn draw(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    slot: u32,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pass_growth"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind_group, &[slot * STRIDE as u32]);
    pass.draw(0..3, 0..1);
}

/// The shader of the pictures, with the parts that it shares with the growth.
pub const VISUALIZER_WGSL: &str = concat!(
    include_str!("shaders/visualizer.wgsl"),
    include_str!("shaders/random.wgsl"),
    include_str!("shaders/ferrofluid_shape.wgsl"),
    include_str!("shaders/icedye.wgsl"),
);

/// The shaders of all patterns that remember.
pub fn growth_wgsl() -> impl Iterator<Item = (GpuGeneratorType, &'static str)> {
    GROWING
        .iter()
        .map(|(pattern, rules)| (*pattern, rules.shader))
        .chain([
            (GpuGeneratorType::FerroInk, INK_WGSL),
            (GpuGeneratorType::LightShow, LIQUID_WGSL),
            (GpuGeneratorType::Filament, FILAMENT_WGSL),
            (GpuGeneratorType::Bark, BARK_WGSL),
            (GpuGeneratorType::Poi, LIGHT_TOYS_WGSL),
            (GpuGeneratorType::Whip, LIGHT_TOYS_WGSL),
        ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_follow_the_clock_and_a_hitch_is_not_caught_up() {
        let clock = StepClock {
            taken: 0,
            settling: 0,
            seen: 1000.25,
        };
        for frames in [20, 60, 144, 1000] {
            let mut clock = clock;
            let mut taken = 0;
            for i in 1..=frames {
                taken += clock.advance(
                    1000.25 + 240.0 * f64::from(i) / f64::from(frames),
                    false,
                    MOST_STEPS,
                );
            }
            assert_eq!((taken, clock.taken), (240, 240), "{frames} frames");
        }
        let mut late = clock;
        assert_eq!(late.advance(5000.0, false, MOST_STEPS), MOST_STEPS);
        assert_eq!(late.advance(5004.0, false, MOST_STEPS), 4);
        // Frozen, set back, and away for a while.
        assert_eq!(late.advance(5004.0, false, MOST_STEPS), 0);
        assert_eq!(late.advance(3.0, false, MOST_STEPS), 0);
        assert_eq!(late.advance(20.0, true, MOST_STEPS), 0);
        assert_eq!(late.advance(21.0, false, MOST_STEPS), 1);
    }
}
