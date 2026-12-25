//! Ink Channels, which remembers more than the other growing patterns: where ink is, its colors, its
//! stains, and a list of single bubbles and specks. Its steps are in `ferroink.wgsl`. What happens to
//! it when a look is switched, frozen or exported is the same as for the others, see `growth.rs`.
//!
//! The finished picture is drawn here too, so the look only has to show it. That one is larger for a 4K
//! output or export, and goes back when it is not needed anymore.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{R16Float, Rgba16Float, Rgba32Float};

use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::still::STILL_KEY;
use crate::types::GpuVisualizerParams;

const SIZE: [u32; 2] = [960, 540];
/// The size of what changes slowly from place to place.
const COARSE: [u32; 2] = [240, 135];
const STEPS_PER_SEC: f64 = 60.0;
/// Most steps in one frame: as many as it needs at 15 frames a second.
const MOST_STEPS: u32 = 4;
/// Steps until a new picture looks right, and how many of them one frame takes, live and behind it.
const SETTLE: u32 = 720;
const SETTLE_STEPS: [u32; 2] = [12, 6];
const BATCH: u32 = 64;
/// Uniforms of one step lie this far apart, as every graphics card can do that.
pub(crate) const STRIDE: u64 = 256;
/// Stored pictures to keep, also of looks that are not shown now. Each takes about 45 MB.
const KEPT: usize = 4;
/// Length of the list, and how many of it are bubbles. The same as in the shader.
const LIST: [u32; 2] = [128, 64];
const BUBBLES: u32 = 22 * LIST[0];
/// Textures that a pass can read, after the uniforms and the sampler.
const SLOTS: usize = 15;
/// Outputs higher than this get the large picture.
pub(crate) const SMALL_HEIGHT: u32 = 1200;

/// The palettes, in the order of `INK_PALETTES` in `ui_config.rs`. Where each of the eight inks goes is
/// in `ink_of` in the shader: 0 the top left corner, 1 the top, 2 the left, 3 right of the middle, 4 the
/// lower right, 5 the middle and the bottom, 6 the right side, 7 the lower left and the upper right.
const PALETTES: [[[f32; 3]; 8]; 6] = [
    // Candy
    [
        [1.0, 0.6, 0.42],
        [1.0, 0.14, 0.5],
        [0.8, 0.12, 0.85],
        [1.0, 0.32, 0.4],
        [0.27, 0.82, 0.3],
        [0.17, 0.38, 1.0],
        [0.0, 0.8, 0.9],
        [1.0, 0.14, 0.5],
    ],
    // Lava
    [
        [1.0, 0.9, 0.62],
        [1.0, 0.78, 0.12],
        [0.82, 0.05, 0.1],
        [1.0, 0.58, 0.05],
        [1.0, 0.78, 0.12],
        [1.0, 0.36, 0.04],
        [0.6, 0.03, 0.08],
        [1.0, 0.16, 0.06],
    ],
    // Reef
    [
        [1.0, 0.45, 0.36],
        [0.1, 0.9, 0.82],
        [0.42, 0.2, 0.92],
        [0.15, 0.55, 1.0],
        [0.1, 0.9, 0.82],
        [0.06, 0.36, 0.95],
        [0.0, 0.62, 0.6],
        [0.95, 0.2, 0.7],
    ],
    // Neon
    [
        [1.0, 0.4, 0.2],
        [0.55, 1.0, 0.1],
        [0.5, 0.25, 1.0],
        [1.0, 0.1, 0.78],
        [1.0, 0.92, 0.1],
        [0.05, 0.82, 1.0],
        [0.1, 1.0, 0.6],
        [1.0, 0.1, 0.78],
    ],
    // Bone
    [
        [1.0, 1.0, 1.0],
        [0.95, 0.9, 0.8],
        [0.6, 0.57, 0.53],
        [0.88, 0.12, 0.1],
        [1.0, 1.0, 1.0],
        [0.95, 0.9, 0.8],
        [0.4, 0.38, 0.36],
        [0.88, 0.12, 0.1],
    ],
    // Paintbox
    [
        [0.93, 0.6, 0.48],
        [0.97, 0.68, 0.09],
        [0.57, 0.27, 0.67],
        [0.95, 0.52, 0.12],
        [0.99, 0.78, 0.06],
        [0.1, 0.7, 0.83],
        [0.16, 0.54, 0.45],
        [0.92, 0.29, 0.5],
    ],
];

/// The inks of a palette, or between two while one glides into the other, in squares.
fn inks(palette: f32) -> [[f32; 4]; 8] {
    let palette = palette.clamp(0.0, (PALETTES.len() - 1) as f32);
    let (from, to) = (palette.floor() as usize, palette.ceil() as usize);
    std::array::from_fn(|ink| {
        let part = |i: usize| {
            let [a, b] = [from, to].map(|palette| PALETTES[palette][ink][i].powi(2));
            a + (b - a) * palette.fract()
        };
        [part(0), part(1), part(2), 1.0]
    })
}

/// Matches `InkUniforms` in `ferroink.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct InkUniformsRaw {
    time: f32,
    step: f32,
    ahead: f32,
    pixels: f32,
    settings: [f32; 2],
    unused: [f32; 2],
    music: [f32; 4],
    inks: [[f32; 4]; 8],
}

struct Pipelines {
    seed_ink: wgpu::RenderPipeline,
    seed_parts: wgpu::RenderPipeline,
    seed_spots: wgpu::RenderPipeline,
    map: wgpu::RenderPipeline,
    flow: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    across_half: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    ink: wgpu::RenderPipeline,
    parts: wgpu::RenderPipeline,
    silk: wgpu::RenderPipeline,
    room: wgpu::RenderPipeline,
    spots: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
    show_spots: wgpu::RenderPipeline,
}

/// What passes read, for each of the two sides that the pictures can lie on.
struct BindGroups {
    /// Nothing but the uniforms.
    alone: wgpu::BindGroup,
    seed_parts: wgpu::BindGroup,
    blur_ink: [wgpu::BindGroup; 2],
    across: [wgpu::BindGroup; 3],
    down: [wgpu::BindGroup; 4],
    room: [wgpu::BindGroup; 2],
    now: [wgpu::BindGroup; 2],
}

struct Views {
    /// Pairs: one is read and the other one written, and then they swap.
    ink: [wgpu::TextureView; 2],
    spots: [wgpu::TextureView; 2],
    tints: [wgpu::TextureView; 2],
    parts_a: [wgpu::TextureView; 2],
    parts_b: [wgpu::TextureView; 2],
    silk: [wgpu::TextureView; 2],
    /// Blurred across, and then also down.
    levels: [[wgpu::TextureView; 2]; 4],
    flow: wgpu::TextureView,
    map: [wgpu::TextureView; 2],
    room: wgpu::TextureView,
}

struct StoredInk {
    clock: StepClock,
    /// All that a copy needs, in a fixed order.
    textures: Vec<wgpu::Texture>,
    views: Views,
    groups: BindGroups,
    uniforms: wgpu::Buffer,
    now: usize,
    /// The finished picture, for outputs up to 1080p and for larger ones.
    pictures: [Option<wgpu::TextureView>; 2],
    /// Which of the two was drawn last, and with what.
    drawn: Option<(usize, InkUniformsRaw)>,
    /// The music at the last step. It only goes on with the ink, so a frozen picture stands still.
    music: [f32; 4],
    last_frame: u64,
}

pub(crate) struct InkGrowth {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// For slots that a pass must not or need not read.
    empty: wgpu::TextureView,
    pipelines: Pipelines,
    kept: HashMap<String, StoredInk>,
    frame: u64,
}

impl InkGrowth {
    pub fn new(device: &wgpu::Device) -> Self {
        let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let mut entries = vec![
            entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: None,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ];
        entries.extend((0..SLOTS as u32).map(|slot| {
            // The list has more exact numbers, which not every graphics card can blend.
            let filterable = slot != 1;
            entry(
                slot + 2,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        }));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_ink"),
            entries: &entries,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ink_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipelines: Pipelines::new(device, &layout),
            layout,
            sampler,
            empty: view(&texture(device, [1, 1], Rgba16Float)),
            kept: HashMap::new(),
            frame: 0,
        }
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        while self.kept.len() > KEPT {
            let oldest = (self.kept.iter())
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
        self.kept.clear();
    }

    pub fn forget_source(&mut self, key: &str) {
        self.kept.remove(key);
    }

    pub fn is_grown(&self, key: &str) -> bool {
        (self.kept.get(key)).is_some_and(|stored| stored.clock.settling == 0)
    }

    pub fn picture(&self, key: &str) -> Option<(&wgpu::TextureView, f32)> {
        let stored = self.kept.get(key)?;
        let (which, drawn) = stored.drawn?;
        Some((stored.pictures[which].as_ref()?, drawn.time))
    }

    /// Lets the ink of a source go on until its clock, and draws it for an output `height` pixels high.
    pub fn advance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        params: &GpuVisualizerParams,
        height: u32,
        pace: GrowthPace,
    ) {
        let now = f64::from(params.gen_time) * STEPS_PER_SEC;
        if !self.kept.contains_key(key) {
            let new = self.create(device, queue, now, key != STILL_KEY);
            self.kept.insert(key.to_string(), new);
        }
        let Some(stored) = self.kept.get_mut(key) else {
            return;
        };
        let pipes = &self.pipelines;

        let was_away = stored.last_frame + 1 < self.frame;
        let is_new = stored.clock.settling == SETTLE;
        let before = stored.clock;
        let total = (stored.clock).take(now, was_away, pace, SETTLE_STEPS, MOST_STEPS);
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }

        let inks = inks(params.gen_own[0]);
        let uniforms = |step: u64, ahead: f64, pixels: f32, music: [f32; 4]| InkUniformsRaw {
            time: ((step as f64 + ahead) / STEPS_PER_SEC) as f32,
            step: step as f32,
            ahead: ahead as f32,
            pixels,
            settings: [params.gen_param1, params.gen_param2],
            unused: [0.0; 2],
            music,
            inks,
        };
        let first = steps_so_far(&before);
        // The steps of one frame go from the music of the last frame to that of this one. Without
        // that, a beat would look different at other frame rates.
        let last_music = stored.music;
        let music = |step: u32| -> [f32; 4] {
            let part = step as f32 / total as f32;
            std::array::from_fn(|i| last_music[i] + (params.music[i] - last_music[i]) * part)
        };

        let mut done = 0;
        while done < total {
            let count = (total - done).min(BATCH);
            let mut bytes = vec![0u8; (u64::from(count) * STRIDE) as usize];
            for i in 0..count {
                let raw = uniforms(first + u64::from(done + i), 0.0, 1.0, music(done + i + 1));
                let start = (u64::from(i) * STRIDE) as usize;
                bytes[start..start + size_of::<InkUniformsRaw>()]
                    .copy_from_slice(bytemuck::bytes_of(&raw));
            }
            queue.write_buffer(&stored.uniforms, 0, &bytes);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_ink_enc"),
            });
            if done == 0 && is_new {
                stored.seed(&mut encoder, pipes);
            }
            for i in 0..count {
                stored.step(&mut encoder, pipes, i);
            }
            queue.submit([encoder.finish()]);
            done += count;
        }

        if total > 0 {
            stored.music = params.music;
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let which = usize::from(height > SMALL_HEIGHT);
        let scale = 2 << which;
        // While it settles, its clock stands still.
        let ahead = if stored.clock.settling == 0 {
            stored.clock.seen.fract()
        } else {
            0.0
        };
        let raw = uniforms(
            steps_so_far(&stored.clock),
            ahead,
            scale as f32,
            stored.music,
        );
        if total == 0 && stored.drawn == Some((which, raw)) {
            return;
        }
        if which == 0 && pace != GrowthPace::Still {
            stored.pictures[1] = None;
        }
        let target = stored.pictures[which].get_or_insert_with(|| {
            view(&texture(device, SIZE.map(|side| side * scale), Rgba16Float))
        });
        queue.write_buffer(&stored.uniforms, 0, bytemuck::bytes_of(&raw));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lumenlab_ink_show_enc"),
        });
        draw(
            &mut encoder,
            &[target],
            &stored.groups.now[stored.now],
            0,
            &[
                (&pipes.show, FULL),
                (&pipes.show_spots, spots(LIST[0] * LIST[1])),
            ],
        );
        queue.submit([encoder.finish()]);
        stored.drawn = Some((which, raw));
    }

    /// With `copies` it starts as a copy of another one, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: f64,
        copies: bool,
    ) -> StoredInk {
        let mut textures = Vec::new();
        let mut one = |size, format| {
            let texture = texture(device, size, format);
            let view = view(&texture);
            textures.push(texture);
            view
        };
        let mut pair = |size, format| [one(size, format), one(size, format)];
        let views = Views {
            ink: pair(SIZE, R16Float),
            spots: pair(LIST, Rgba32Float),
            tints: pair(LIST, Rgba16Float),
            parts_a: pair(SIZE, Rgba16Float),
            parts_b: pair(SIZE, Rgba16Float),
            silk: pair(SIZE, Rgba16Float),
            levels: [0, 1, 2, 3].map(|i| pair(SIZE.map(|side| side >> i), R16Float)),
            map: pair(COARSE, Rgba16Float),
            flow: one(COARSE, Rgba16Float),
            room: one(SIZE.map(|side| side / 2), R16Float),
        };
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_ink_u"),
            size: u64::from(BATCH) * STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groups = self.bind_groups(device, &views, &uniforms);
        let mut new = StoredInk {
            clock: StepClock {
                taken: 0,
                settling: SETTLE,
                seen: now,
            },
            textures,
            views,
            groups,
            uniforms,
            now: 0,
            pictures: [None, None],
            drawn: None,
            music: [0.0; 4],
            last_frame: self.frame,
        };

        // The main picture, or else the one shown last.
        let other = (self.kept.iter())
            .filter(|(key, stored)| copies && *key != STILL_KEY && stored.clock.settling < SETTLE)
            .max_by_key(|(key, stored)| (*key == MAIN_KEY, stored.last_frame));
        if let Some((_, other)) = other {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_ink_copy_enc"),
            });
            for (from, to) in other.textures.iter().zip(&new.textures) {
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    to.size(),
                );
            }
            queue.submit([encoder.finish()]);
            new.now = other.now;
            new.music = other.music;
            new.clock = StepClock {
                seen: now,
                ..other.clock
            };
        }
        new
    }

    fn bind_groups(
        &self,
        device: &wgpu::Device,
        views: &Views,
        uniforms: &wgpu::Buffer,
    ) -> BindGroups {
        let none = &self.empty;
        let group = |slots: [&wgpu::TextureView; SLOTS]| {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: uniforms,
                        offset: 0,
                        size: wgpu::BufferSize::new(size_of::<InkUniformsRaw>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ];
            entries.extend(
                slots
                    .iter()
                    .enumerate()
                    .map(|(slot, view)| wgpu::BindGroupEntry {
                        binding: slot as u32 + 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    }),
            );
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_ink"),
                layout: &self.layout,
                entries: &entries,
            })
        };
        // The slots are in the order of the bindings in the shader. A blur only reads what it blurs.
        let blur = |src| {
            let mut slots = [none; SLOTS];
            slots[10] = src;
            group(slots)
        };
        let everything = |i: usize, room| {
            let [l0, l1, l2, l3] = &views.levels;
            group([
                &views.ink[i],
                &views.spots[i],
                &views.tints[i],
                &views.parts_a[i],
                &views.parts_b[i],
                &views.silk[i],
                &l0[1],
                &l1[1],
                &l2[1],
                &l3[1],
                none,
                &views.flow,
                &views.map[0],
                &views.map[1],
                room,
            ])
        };
        let mut only_map = [none; SLOTS];
        (only_map[12], only_map[13]) = (&views.map[0], &views.map[1]);
        BindGroups {
            alone: group([none; SLOTS]),
            seed_parts: group(only_map),
            blur_ink: [0, 1].map(|i: usize| blur(&views.ink[i])),
            across: [0, 1, 2].map(|i: usize| blur(&views.levels[i][1])),
            down: [0, 1, 2, 3].map(|i: usize| blur(&views.levels[i][0])),
            room: [0, 1].map(|i| everything(i, none)),
            now: [0, 1].map(|i| everything(i, &views.room)),
        }
    }
}

/// Steps since it was seeded.
fn steps_so_far(clock: &StepClock) -> u64 {
    u64::from(SETTLE - clock.settling) + clock.taken
}

impl StoredInk {
    fn seed(&mut self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines) {
        let (views, groups, now) = (&self.views, &self.groups, self.now);
        let mut pass = |targets: &[&wgpu::TextureView], group, pipe| {
            draw(encoder, targets, group, 0, &[(pipe, FULL)]);
        };
        pass(&[&views.ink[now]], &groups.alone, &pipes.seed_ink);
        let spots = [&views.spots[now], &views.tints[now]];
        pass(&spots, &groups.alone, &pipes.seed_spots);
        pass(&[&views.map[0], &views.map[1]], &groups.alone, &pipes.map);
        let parts = [&views.parts_a[now], &views.parts_b[now]];
        pass(&parts, &groups.seed_parts, &pipes.seed_parts);
    }

    /// One step, with the uniforms in `slot`.
    fn step(&mut self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines, slot: u32) {
        let (views, groups, now, next) = (&self.views, &self.groups, self.now, 1 - self.now);
        let mut pass = |targets: &[&wgpu::TextureView], group, pipe, vertices| {
            draw(encoder, targets, group, slot, &[(pipe, vertices)]);
        };
        let all = &groups.now[now];
        pass(&[&views.flow], &groups.alone, &pipes.flow, FULL);
        let map = [&views.map[0], &views.map[1]];
        pass(&map, &groups.alone, &pipes.map, FULL);
        for (i, [across, down]) in views.levels.iter().enumerate() {
            match i {
                0 => pass(&[across], &groups.blur_ink[now], &pipes.across, FULL),
                _ => pass(&[across], &groups.across[i - 1], &pipes.across_half, FULL),
            }
            pass(&[down], &groups.down[i], &pipes.down, FULL);
        }
        pass(&[&views.ink[next]], all, &pipes.ink, FULL);
        let parts = [&views.parts_a[next], &views.parts_b[next]];
        pass(&parts, all, &pipes.parts, FULL);
        pass(&[&views.silk[next]], all, &pipes.silk, FULL);
        pass(
            &[&views.room],
            &groups.room[now],
            &pipes.room,
            spots(BUBBLES),
        );
        let list = [&views.spots[next], &views.tints[next]];
        pass(&list, all, &pipes.spots, FULL);
        self.now = next;
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_ink_wgsl"),
            source: wgpu::ShaderSource::Wgsl(INK_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_ink"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let pipeline = |vertex: &str, fragment: &str, formats: &[wgpu::TextureFormat], blend| {
            let targets: Vec<_> = (formats.iter())
                .map(|format| {
                    Some(wgpu::ColorTargetState {
                        format: *format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                })
                .collect();
            // Spots are squares of four corners, and everything else is one large triangle.
            let topology = match vertex {
                "vs_fullscreen" => wgpu::PrimitiveTopology::TriangleList,
                _ => wgpu::PrimitiveTopology::TriangleStrip,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let full = |entry, formats| pipeline("vs_fullscreen", entry, formats, None);
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let add = wgpu::BlendState {
            color: add,
            alpha: add,
        };
        let over = wgpu::BlendState::ALPHA_BLENDING;
        Self {
            seed_ink: full("fs_seed_ink", &[R16Float]),
            seed_parts: full("fs_seed_parts", &[Rgba16Float; 2]),
            seed_spots: full("fs_spots_start", &[Rgba32Float, Rgba16Float]),
            map: full("fs_map", &[Rgba16Float; 2]),
            flow: full("fs_flow", &[Rgba16Float]),
            across: full("fs_across_full", &[R16Float]),
            across_half: full("fs_across", &[R16Float]),
            down: full("fs_down", &[R16Float]),
            ink: full("fs_ink", &[R16Float]),
            parts: full("fs_parts", &[Rgba16Float; 2]),
            silk: full("fs_silk", &[Rgba16Float]),
            room: pipeline("vs_room", "fs_room", &[R16Float], Some(add)),
            spots: full("fs_spots", &[Rgba32Float, Rgba16Float]),
            show: full("fs_show", &[Rgba16Float]),
            show_spots: pipeline("vs_spot", "fs_spot", &[Rgba16Float], Some(over)),
        }
    }
}

/// Corners, and how often to draw them.
pub(crate) type Vertices = (u32, u32);
pub(crate) const FULL: Vertices = (3, 1);
pub(crate) const fn spots(count: u32) -> Vertices {
    (4, count)
}

pub(crate) fn draw(
    encoder: &mut wgpu::CommandEncoder,
    targets: &[&wgpu::TextureView],
    group: &wgpu::BindGroup,
    slot: u32,
    work: &[(&wgpu::RenderPipeline, Vertices)],
) {
    let attachments: Vec<_> = (targets.iter())
        .map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        })
        .collect();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pass_ink"),
        color_attachments: &attachments,
        ..Default::default()
    });
    pass.set_bind_group(0, group, &[slot * STRIDE as u32]);
    for (pipeline, (corners, count)) in work {
        pass.set_pipeline(pipeline);
        pass.draw(0..*corners, 0..*count);
    }
}

pub(crate) fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lumenlab_ink"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        texture_binding_view_dimension: None,
        view_formats: &[],
    })
}

pub(crate) fn view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

pub(crate) const INK_WGSL: &str = include_str!("shaders/ferroink.wgsl");
