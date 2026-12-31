//! Poi Flowers and Whip Dance: glowing balls and strands of light swung in the dark, seen as one long exposure
//! that never ends. `poi.rs` and `whip.rs` say where every light is, and the shaders are in `light_toys.wgsl`.
//! What happens to them when a look is switched, frozen or exported is the same as for the others, see
//! `growth.rs`.
//!
//! No light is stored. The places of the last seconds are, and each picture draws all of those paths again,
//! so trails stay sharp at every size and can get longer or shorter at once.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{Rgb10a2Unorm, Rgba16Float, Rgba32Float};

use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::ink::{FULL, SMALL_HEIGHT, Vertices, texture, view};
use crate::poi::{Light, PARTS, POIS, Poi, RATE};
use crate::still::STILL_KEY;
use crate::types::{GpuGeneratorType, GpuVisualizerParams};
use crate::whip::{BoxKind, EVERY, MOST, NODES, Whip};
use crate::{poi, whip};

const STEPS_PER_SEC: f64 = RATE as f64;
/// Fine lines in the ribbon of one ball, and its body.
const BRAID: u32 = 17;
/// The finished picture. A 4K output or export gets the larger one.
const SIZES: [[u32; 2]; 2] = [[1920, 1080], [3840, 2160]];
/// The glow is worked out from the same size for both, so that it looks the same.
const GLOW: [u32; 2] = [960, 540];
const HALVES: usize = 6;
/// Most steps in one frame: at full speed, enough for 15 frames a second.
const MOST_STEPS: u32 = 64;
/// Steps until a new picture looks right. They only move the balls, so one frame can take all of them.
const SETTLE: u32 = 12 * RATE;
/// Moments between two shapes of a whip that stay in the picture.
const ECHO: i64 = 13;
/// Stored places to keep, also of looks that are not shown now. One of Poi Flowers takes about 10 MB, or 40 in
/// 4K, and one of Whip Dance 30 more.
const KEPT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Poi,
    Whip,
}

impl Kind {
    pub fn of(pattern: GpuGeneratorType) -> Option<Self> {
        match pattern {
            GpuGeneratorType::Poi => Some(Self::Poi),
            GpuGeneratorType::Whip => Some(Self::Whip),
            _ => None,
        }
    }

    /// Seconds that a trail lasts, with the fader at the left, in the middle and at the right.
    const fn trails(self) -> [f32; 3] {
        match self {
            Self::Poi => [0.45, 3.6, 8.0],
            Self::Whip => [0.30, 1.6, 3.2],
        }
    }

    /// Steps from one stored moment to the next.
    const fn every(self) -> i64 {
        match self {
            Self::Poi => 1,
            Self::Whip => EVERY,
        }
    }

    /// Moments that are stored, a few more than the longest trail needs.
    const fn moments(self) -> u32 {
        (self.trails()[2] * RATE as f32) as u32 / self.every() as u32 + 8
    }

    /// Things that come and go, people or strands, and values that are stored of each in one moment.
    const fn units(self) -> [usize; 2] {
        match self {
            Self::Poi => [POIS / 2, 2 * PARTS],
            Self::Whip => [MOST, NODES],
        }
    }

    const fn lanes(self) -> usize {
        let [units, values] = self.units();
        units * values
    }

    /// Steps to settle with in one frame, live and in the background.
    const fn settle_steps(self) -> [u32; 2] {
        match self {
            Self::Poi => [SETTLE; 2],
            Self::Whip => [RATE / 2, RATE / 4],
        }
    }
}

/// Matches `U` in `light_toys.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct ToyUniformsRaw {
    size: [f32; 2],
    /// Seconds since the newest stored moment, and seconds that light lasts.
    since: f32,
    window: f32,
    /// Where the newest moment is, and how many of them are drawn.
    head: u32,
    pieces: u32,
    /// Balls or strands that have been there while the trails last.
    lights: u32,
    /// Moments since the newest shape of the whips that stays.
    echo: u32,
    /// Seconds between two moments, how bright strands are, and how much light spreads.
    dt: f32,
    gain: f32,
    glow: f32,
    unused: f32,
}

/// What pictures are drawn with. All sources share it, one after the other.
struct Canvas {
    film: wgpu::TextureView,
    veil: wgpu::TextureView,
    halves: Vec<wgpu::TextureView>,
    /// For making the glow smaller and larger again, and for the finished picture.
    down: Vec<wgpu::BindGroup>,
    up: Vec<wgpu::BindGroup>,
    show: wgpu::BindGroup,
}

struct Pipelines {
    ribbon: wgpu::RenderPipeline,
    ball: wgpu::RenderPipeline,
    veil: wgpu::RenderPipeline,
    tip: wgpu::RenderPipeline,
    strand: wgpu::RenderPipeline,
    sheet: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
}

/// What a picture was drawn with: small or large, and everything that changes it.
type Drawn = (usize, i64, f32, f32);

#[derive(Clone)]
enum Toy {
    Poi(Box<Poi>),
    Whip(Box<Whip>),
}

struct StoredToy {
    kind: Kind,
    clock: StepClock,
    toy: Toy,
    /// The step at which each person or strand was last there.
    seen: Vec<i64>,
    /// Moments that the graphics card doesn't have yet, the oldest first.
    fresh: Vec<[f32; 4]>,
    /// The last moments, one row for each, as a ring.
    places: wgpu::Texture,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Small and large.
    finished: [Option<wgpu::TextureView>; 2],
    drawn: Option<Drawn>,
    /// The music at the last step. It only goes on with the steps, so a frozen picture stands still.
    music: [f32; 4],
    last_frame: u64,
}

pub(crate) struct ToyGrowth {
    layout: wgpu::BindGroupLayout,
    layout_canvas: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Made when the pattern is first shown.
    pipelines: Option<Pipelines>,
    /// Small and large.
    canvases: [Option<Canvas>; 2],
    kept: HashMap<(String, Kind), StoredToy>,
    frame: u64,
}

fn poi_wanted(params: &GpuVisualizerParams) -> poi::Wanted {
    let [orbit, light, ..] = params.gen_own;
    poi::Wanted {
        people: 1.0 + 0.04 * params.gen_param1.clamp(0.0, 100.0),
        orbit: (orbit * 0.01).clamp(0.0, 1.0),
        light: Light::from_setting(light),
    }
}

fn whip_wanted(params: &GpuVisualizerParams) -> whip::Wanted {
    let [walls, room, ..] = params.gen_own;
    whip::Wanted {
        strands: whip::strands(params.gen_param1),
        kind: BoxKind::from_setting(walls),
        size: (room * 0.01).clamp(0.0, 1.0),
    }
}

impl Toy {
    fn new(kind: Kind, params: &GpuVisualizerParams) -> Self {
        let start = -i64::from(SETTLE);
        match kind {
            Kind::Poi => Self::Poi(Box::new(Poi::new(start, poi_wanted(params)))),
            Kind::Whip => Self::Whip(Box::new(Whip::new(start, whip_wanted(params)))),
        }
    }

    fn step(&self) -> i64 {
        match self {
            Self::Poi(poi) => poi.step,
            Self::Whip(whip) => whip.step,
        }
    }

    /// One step. `draws` is whether this moment can still be in the picture when it has settled.
    fn advance(&mut self, params: &GpuVisualizerParams, music: [f32; 4], draws: bool) {
        match self {
            Self::Poi(poi) => poi.advance(poi_wanted(params), music, params.gen_pace),
            Self::Whip(whip) => whip.advance(whip_wanted(params), music, params.gen_pace, draws),
        }
    }
}

/// How long trails last, from the fader.
fn trail(kind: Kind, setting: f32) -> f32 {
    let at = (setting * 0.02).clamp(0.0, 2.0);
    let [short, middle, long] = kind.trails();
    if at < 1.0 {
        short * (middle / short).powf(at)
    } else {
        middle * (long / middle).powf(at - 1.0)
    }
}

impl ToyGrowth {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let read = |filterable| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = |label, entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        Self {
            layout: layout("bgl_toys", &[entry(0, uniform), entry(1, read(false))]),
            layout_canvas: layout(
                "bgl_toys_canvas",
                &[
                    entry(0, sampler),
                    entry(1, read(true)),
                    entry(2, read(true)),
                    entry(3, read(true)),
                ],
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("toys_sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipelines: None,
            canvases: [None, None],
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
        self.kept.retain(|(source, _), _| source != key);
    }

    pub fn is_grown(&self, key: &str, kind: Kind) -> bool {
        (self.kept.get(&(key.to_string(), kind))).is_some_and(|stored| stored.clock.settling == 0)
    }

    pub fn picture(&self, key: &str, kind: Kind) -> Option<(&wgpu::TextureView, f32)> {
        let stored = self.kept.get(&(key.to_string(), kind))?;
        let (which, step, ahead, _) = stored.drawn?;
        let secs = (step as f64 + f64::from(ahead)) / STEPS_PER_SEC;
        Some((stored.finished[which].as_ref()?, secs as f32))
    }

    /// Lets the lights of a source go on until its clock, and draws them for an output `height` pixels high.
    #[allow(clippy::too_many_arguments)]
    pub fn advance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        kind: Kind,
        params: &GpuVisualizerParams,
        height: u32,
        pace: GrowthPace,
    ) {
        let now = f64::from(params.gen_time) * STEPS_PER_SEC;
        let id = (key.to_string(), kind);
        if !self.kept.contains_key(&id) {
            let new = self.create(device, queue, now, kind, params, key != STILL_KEY);
            self.kept.insert(id.clone(), new);
        }
        let Some(stored) = self.kept.get_mut(&id) else {
            return;
        };

        let was_away = stored.last_frame + 1 < self.frame;
        let is_settling = stored.clock.settling > 0;
        let total = (stored.clock).take(now, was_away, pace, kind.settle_steps(), MOST_STEPS);
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }

        // The steps of one frame go from the music of the last frame to that of this one. Without
        // that, a beat would look different at other frame rates.
        let last_music = stored.music;
        let heard = if is_settling { [0.0; 4] } else { params.music };
        let trail = trail(kind, params.gen_param2);
        // Moments before this can't be seen when it has settled. Strands also need a moment to come.
        let needed = ((trail + 1.5) * RATE as f32) as u32;
        for i in 0..total {
            let part = (i + 1) as f32 / total as f32;
            let music = std::array::from_fn(|n| last_music[n] + (heard[n] - last_music[n]) * part);
            let draws = stored.clock.settling + total - i <= needed;
            stored.toy.advance(params, music, draws);
            stored.remember();
        }
        if total > 0 {
            stored.music = heard;
            stored.write(queue);
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let which = usize::from(height > SMALL_HEIGHT);
        // While it settles, its clock stands still.
        let ahead = match stored.clock.settling {
            0 => stored.clock.seen.fract() as f32,
            _ => 0.0,
        };
        let step = stored.toy.step();
        let (window, gain, glow) = match &stored.toy {
            Toy::Poi(_) => (trail, 1.0, 0.045),
            // Shorter trails in busy moments, so that old sweeps make room for new ones.
            Toy::Whip(whip) => (trail * (1.0 - 0.36 * whip.busy), whip.gain(), 0.030),
        };
        let drawn = Some((which, step, ahead, window));
        if stored.drawn == drawn {
            return;
        }
        if which == 0 && pace != GrowthPace::Still {
            stored.finished[1] = None;
        }
        let size = SIZES[which];
        let picture = stored.finished[which]
            .get_or_insert_with(|| view(&texture(device, size, Rgb10a2Unorm)))
            .clone();
        let pipes = self
            .pipelines
            .get_or_insert_with(|| Pipelines::new(device, &self.layout, &self.layout_canvas));
        let canvas = self.canvases[which]
            .get_or_insert_with(|| Canvas::new(device, &self.layout_canvas, &self.sampler, size));

        let every = kind.every();
        let newest = step.div_euclid(every);
        let lasts = (window * RATE as f32) as i64 + 2 * every;
        let units = (stored.seen.iter())
            .rposition(|seen| step - seen <= lasts)
            .map_or(0, |last| last + 1);
        let raw = ToyUniformsRaw {
            size: size.map(|side| side as f32),
            since: (ahead + step.rem_euclid(every) as f32) / RATE as f32,
            window,
            head: newest.rem_euclid(i64::from(kind.moments())) as u32,
            pieces: ((lasts / every) as u32).min(kind.moments() - 4),
            lights: match kind {
                Kind::Poi => 2 * units as u32,
                Kind::Whip => units as u32,
            },
            echo: newest.rem_euclid(ECHO) as u32,
            dt: every as f32 / RATE as f32,
            gain,
            glow,
            unused: 0.0,
        };
        queue.write_buffer(&stored.uniforms, 0, bytemuck::bytes_of(&raw));
        let group = &stored.group;
        show(device, queue, pipes, group, canvas, &picture, kind, &raw);
        stored.drawn = drawn;
    }

    /// With `copies` it starts as a copy of another one, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: f64,
        kind: Kind,
        params: &GpuVisualizerParams,
        copies: bool,
    ) -> StoredToy {
        // The main picture, or else the one shown last.
        let other = (self.kept.iter())
            .filter(|((key, other), stored)| {
                copies && *other == kind && key != STILL_KEY && stored.clock.settling < SETTLE
            })
            .max_by_key(|((key, _), stored)| (key == MAIN_KEY, stored.last_frame))
            .map(|(_, stored)| stored);

        let places = texture(device, [kind.lanes() as u32, kind.moments()], Rgba32Float);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_toys_u"),
            size: size_of::<ToyUniformsRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_toys"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view(&places)),
                },
            ],
        });
        if let Some(other) = other {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_toys_copy_enc"),
            });
            encoder.copy_texture_to_texture(
                other.places.as_image_copy(),
                places.as_image_copy(),
                places.size(),
            );
            queue.submit([encoder.finish()]);
        }
        StoredToy {
            kind,
            clock: StepClock {
                seen: now,
                ..other.map_or(
                    StepClock {
                        taken: 0,
                        settling: SETTLE,
                        seen: now,
                    },
                    |other| other.clock,
                )
            },
            toy: other.map_or_else(|| Toy::new(kind, params), |other| other.toy.clone()),
            seen: other.map_or_else(
                || vec![i64::MIN / 2; kind.units()[0]],
                |other| other.seen.clone(),
            ),
            fresh: Vec::new(),
            places,
            uniforms,
            group,
            finished: [None, None],
            drawn: None,
            music: other.map_or([0.0; 4], |other| other.music),
            last_frame: self.frame,
        }
    }
}

impl StoredToy {
    /// Keeps where everything is after this step.
    fn remember(&mut self) {
        let step = self.toy.step();
        if step.rem_euclid(self.kind.every()) != 0 {
            return;
        }
        let mut see = |i: usize, there: bool| {
            if there {
                self.seen[i] = step;
            }
        };
        match &self.toy {
            Toy::Poi(poi) => {
                let moment = poi.moment();
                for (w, person) in moment.chunks(2).enumerate() {
                    // How much of the person is there.
                    see(w, person[0][2][2] > 0.0);
                }
                self.fresh.extend(moment.as_flattened());
            }
            Toy::Whip(whip) => {
                whip.there()
                    .enumerate()
                    .for_each(|(f, there)| see(f, there));
                whip.moment(&mut self.fresh);
            }
        }
    }

    /// Hands the new moments to the graphics card.
    fn write(&mut self, queue: &wgpu::Queue) {
        let (lanes, moments) = (self.kind.lanes(), self.kind.moments() as usize);
        let count = self.fresh.len() / lanes;
        let left_out = count.saturating_sub(moments);
        let newest = self.toy.step().div_euclid(self.kind.every());
        let first = newest + 1 - (count - left_out) as i64;
        let mut row = first.rem_euclid(moments as i64) as usize;
        let mut rest = &self.fresh[left_out * lanes..];
        // The rows are a ring, so some can be at its other end.
        while !rest.is_empty() {
            let rows = (rest.len() / lanes).min(moments - row);
            let (now, later) = rest.split_at(rows * lanes);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: row as u32,
                        z: 0,
                    },
                    ..self.places.as_image_copy()
                },
                bytemuck::cast_slice(now),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some((lanes * size_of::<[f32; 4]>()) as u32),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: lanes as u32,
                    height: rows as u32,
                    depth_or_array_layers: 1,
                },
            );
            (row, rest) = (0, later);
        }
        self.fresh.clear();
    }
}

impl Canvas {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
    ) -> Self {
        let empty = |size| view(&texture(device, size, Rgba16Float));
        let film = empty(size);
        let veil = empty(GLOW);
        let halves: Vec<_> = (0..HALVES)
            .map(|n| empty(GLOW.map(|side| side >> n)))
            .collect();
        let none = empty([1, 1]);
        let group = |pictures: [&wgpu::TextureView; 3]| {
            let picture = |i: usize| wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: wgpu::BindingResource::TextureView(pictures[i]),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_toys_canvas"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                    picture(0),
                    picture(1),
                    picture(2),
                ],
            })
        };
        Self {
            down: (0..HALVES)
                .map(|n| group([if n == 0 { &film } else { &halves[n - 1] }, &none, &none]))
                .collect(),
            up: (1..HALVES)
                .map(|n| group([&halves[n], &none, &none]))
                .collect(),
            show: group([&film, &halves[0], &veil]),
            film,
            veil,
            halves,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipes: &Pipelines,
    group: &wgpu::BindGroup,
    canvas: &Canvas,
    picture: &wgpu::TextureView,
    kind: Kind,
    raw: &ToyUniformsRaw,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("lumenlab_toys_enc"),
    });
    let mut pass = |target: &wgpu::TextureView,
                    keeps: bool,
                    from: Option<&wgpu::BindGroup>,
                    work: &[(&wgpu::RenderPipeline, Vertices)]| {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("pass_toys"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if keeps {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_bind_group(0, group, &[]);
        if let Some(from) = from {
            pass.set_bind_group(1, from, &[]);
        }
        for (pipeline, (corners, count)) in work {
            pass.set_pipeline(pipeline);
            pass.draw(0..*corners, 0..*count);
        }
    };
    let ToyUniformsRaw { pieces, lights, .. } = *raw;
    let (film, veil) = match kind {
        Kind::Poi => (
            [
                (&pipes.ribbon, (12, pieces * lights * BRAID)),
                (&pipes.ball, (6, lights)),
            ],
            (&pipes.veil, (6, pieces / 2 * lights)),
        ),
        Kind::Whip => {
            let shapes = 2 + pieces / ECHO as u32;
            let nodes = NODES as u32;
            (
                [
                    // Two lights on each strand, and the strands themselves.
                    (&pipes.tip, (12, pieces * lights * 2)),
                    (&pipes.strand, (18, shapes * lights * (nodes - 1))),
                ],
                (
                    &pipes.sheet,
                    (6, pieces / 2 * lights.div_ceil(4) * (nodes - 2)),
                ),
            )
        }
    };
    pass(&canvas.film, false, None, &film);
    pass(&canvas.veil, false, None, &[veil]);
    for (half, from) in canvas.halves.iter().zip(&canvas.down) {
        pass(half, false, Some(from), &[(&pipes.down, FULL)]);
    }
    for (half, from) in canvas.halves.iter().zip(&canvas.up).rev() {
        pass(half, true, Some(from), &[(&pipes.up, FULL)]);
    }
    pass(picture, false, Some(&canvas.show), &[(&pipes.show, FULL)]);
    queue.submit([encoder.finish()]);
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        own_layout: &wgpu::BindGroupLayout,
        layout_canvas: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_toys_wgsl"),
            source: wgpu::ShaderSource::Wgsl(LIGHT_TOYS_WGSL.into()),
        });
        let layout = |label, groups: &[_]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let alone = layout("pl_toys", &[Some(own_layout)]);
        let with_canvas = layout("pl_toys_canvas", &[Some(own_layout), Some(layout_canvas)]);
        let pipeline = |vertex, fragment, format, layout, adds: bool| {
            let sum = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: adds.then_some(wgpu::BlendState {
                            color: sum,
                            alpha: sum,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            ribbon: pipeline("vs_ribbon", "fs_ribbon", Rgba16Float, &alone, true),
            ball: pipeline("vs_ball", "fs_ball", Rgba16Float, &alone, true),
            veil: pipeline("vs_veil", "fs_veil", Rgba16Float, &alone, true),
            tip: pipeline("vs_tip", "fs_line", Rgba16Float, &alone, true),
            strand: pipeline("vs_strand", "fs_line", Rgba16Float, &alone, true),
            sheet: pipeline("vs_sheet", "fs_veil", Rgba16Float, &alone, true),
            down: pipeline("vs_all", "fs_down", Rgba16Float, &with_canvas, false),
            up: pipeline("vs_all", "fs_up", Rgba16Float, &with_canvas, true),
            show: pipeline("vs_all", "fs_show", Rgb10a2Unorm, &with_canvas, false),
        }
    }
}

pub(crate) const LIGHT_TOYS_WGSL: &str = concat!(
    include_str!("shaders/light_toys.wgsl"),
    include_str!("shaders/random.wgsl"),
);
