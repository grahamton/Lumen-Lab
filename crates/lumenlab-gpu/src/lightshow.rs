//! Liquid Light, which remembers more than the other growing patterns: where oil is, how hard it is
//! pushed, a list of clear bubbles, and where the two glass plates are. Its steps are in
//! `lightshow.wgsl`. What happens to it when a look is switched, frozen or exported is the same as for
//! the others, see `growth.rs`.
//!
//! The finished picture is drawn here too, so the look only has to show it. It is soft enough for one
//! size to do for 1080p and 4K.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{R32Float, Rg16Float, Rgba16Float, Rgba32Float};

use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::ink::{FULL, STRIDE, Vertices, draw, spots, texture, view};
use crate::still::STILL_KEY;
use crate::types::GpuVisualizerParams;

/// The grid of the oil. A part in the middle is shown, so that liquid can come in from outside.
const FINE: [u32; 2] = [1280, 768];
const PICTURE: [u32; 2] = [1920, 1080];
/// Grids for the pressure, each half as fine as the one before it.
const LEVELS: usize = 7;
/// Length of the list. The same as in the shader.
const BUBBLES: u32 = 240;
const STEPS_PER_SEC: f64 = 240.0;
/// Most steps in one frame: three times as many as it needs at 60 frames a second.
const MOST_STEPS: u32 = 12;
/// Steps until a new picture looks right, and how many of them one frame takes, live and behind it.
/// It is pressed once in that time, so that it starts with fingers.
const SETTLE: u32 = 360;
const SETTLE_STEPS: [u32; 2] = [12, 6];
const BATCH: u32 = 64;
/// Stored pictures to keep, also of looks that are not shown now. Each takes about 60 MB.
const KEPT: usize = 4;
/// Texture slots of a pass, after the uniforms.
const SLOTS: usize = 4;

/// The least time from one press to the next, in seconds of the room and not of the pattern.
///
/// This is the limit on flashing. A press and its lift change much of the picture at once, and more than
/// three flashes in a second can harm people who are sensitive to them.
const BETWEEN_PRESSES: f32 = 0.4;

/// The upper glass plate. Bass presses it down, and when that lets go it lifts and then sinks back.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Plates {
    /// Middle of the press, 0 to 1 across the stored picture.
    middle: [f32; 2],
    /// Room between the plates, and how fast it changes.
    gap: f32,
    speed: f32,
    /// How hard it is pressed, 0 to 1, and how much of the last lift is left.
    press: f32,
    lift: f32,
    /// How hard the last press could be, and how loud the bass was lately.
    peak: f32,
    loud: f32,
    /// Seconds since the last press began, in the time of the pattern and in that of the room.
    since: f32,
    rested: f32,
    /// Whether the bass went down since the last hit, so that the next one counts.
    ready: bool,
    presses: u32,
}

impl Plates {
    const REST: f32 = 0.75;
    const DOWN: f32 = 0.42;
    const UP: f32 = 1.0;

    fn new() -> Self {
        Self {
            middle: [0.47, 0.5],
            gap: Self::REST,
            speed: 0.0,
            press: 0.0,
            lift: 0.0,
            peak: 0.0,
            loud: 0.0,
            since: 9.0,
            rested: 9.0,
            ready: true,
            presses: 0,
        }
    }

    /// `pace`: seconds of the pattern in each second of the room.
    fn step(&mut self, bass: f32, time: f32, pace: f32, dt: f32) {
        self.since += dt;
        // Added up step by step, as the speed can change in between. Slower patterns press less often still.
        let room_dt = dt / pace.max(1.0);
        self.rested += room_dt;
        let hit = ((bass - 0.12) / 0.6).clamp(0.0, 1.0);
        self.loud = hit.max(self.loud * (-room_dt / 0.8).exp());
        if hit > 0.25 && self.ready {
            // One that comes too early is left out. It must not press late, off the beat.
            self.ready = false;
            if self.rested >= BETWEEN_PRESSES {
                self.presses += 1;
                // Quick ones are weaker, so that fast music does not flicker.
                self.peak = 0.6 + 0.4 * ((self.rested - BETWEEN_PRESSES) / 0.2).clamp(0.0, 1.0);
                self.since = 0.0;
                self.rested = 0.0;
                self.press = hit * self.peak;
            }
        } else if self.since < 0.1 {
            self.press = self.press.max(hit * self.peak);
        } else if self.since > 0.2 {
            // Lets go with the bass, or slowly by itself under a long note.
            let held = self.press.min(hit * self.peak) * (-dt / 2.5).exp();
            self.lift = (self.lift + self.press - held).min(1.0);
            self.press = held;
        }
        if hit < 0.2 || hit < 0.6 * self.loud {
            self.ready = true;
        }
        self.lift *= (-dt / 1.1).exp();

        // Breathes a little between hits.
        let rest = Self::REST + 0.05 * (time * 0.45).sin() + 0.03 * (time * 0.71 + 1.0).sin();
        let to = rest - (rest - Self::DOWN) * self.press
            + (Self::UP - rest) * self.lift * (1.0 - self.press);
        // A spring that does not swing over.
        let quick = if to < self.gap { 20.0 } else { 13.0 };
        self.speed += (quick * quick * (to - self.gap) - 2.0 * quick * self.speed) * dt;
        self.gap += self.speed * dt;

        // It moves over to the next place while the plates are apart.
        let n = self.presses as f32;
        let next = [
            0.5 + 0.09 * (n * 2.4 + 1.9).sin() + 0.02 * (time * 0.23).sin(),
            0.5 + 0.06 * (n * 3.7 + 0.4).sin() + 0.02 * (time * 0.31).cos(),
        ];
        let part = 1.0 - (-dt / 0.45).exp();
        for (now, next) in self.middle.iter_mut().zip(next) {
            *now += (next - *now) * part;
        }
    }

    fn raw(&self) -> [f32; 4] {
        [self.middle[0], self.middle[1], self.gap, 0.35]
    }
}

/// The press that a new picture starts with.
fn first_press(step: u64) -> f32 {
    if (36..130).contains(&step) { 1.0 } else { 0.0 }
}

/// Matches `U` in `lightshow.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct LiquidUniformsRaw {
    now: [f32; 4],
    before: [f32; 4],
    step: f32,
    tension: f32,
    bubbles: f32,
    time: f32,
    music: [f32; 4],
}

struct Pipelines {
    start: wgpu::RenderPipeline,
    half: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    state: wgpu::RenderPipeline,
    need: wgpu::RenderPipeline,
    smooth: wgpu::RenderPipeline,
    /// The same, from no pressure at all.
    start_smooth: wgpu::RenderPipeline,
    coarser: wgpu::RenderPipeline,
    finer: wgpu::RenderPipeline,
    amount: wgpu::RenderPipeline,
    flow: wgpu::RenderPipeline,
    carry: wgpu::RenderPipeline,
    sharpen: wgpu::RenderPipeline,
    bubbles: wgpu::RenderPipeline,
    bubble: wgpu::RenderPipeline,
    wet: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
}

struct Views {
    oil: [wgpu::TextureView; 2],
    half: wgpu::TextureView,
    blurred: [wgpu::TextureView; 2],
    state: wgpu::TextureView,
    flow: wgpu::TextureView,
    need: Vec<wgpu::TextureView>,
    /// Pressure on each level.
    push: Vec<[wgpu::TextureView; 2]>,
    /// How much oil there is, in one pixel.
    amount: wgpu::TextureView,
    list: [wgpu::TextureView; 2],
    air: wgpu::TextureView,
    wet: wgpu::TextureView,
    soft: [wgpu::TextureView; 3],
    wide: [wgpu::TextureView; 3],
    picture: wgpu::TextureView,
}

/// What passes read. Pairs are for each of the two sides that something can lie on.
struct BindGroups {
    none: wgpu::BindGroup,
    half: [wgpu::BindGroup; 2],
    across: wgpu::BindGroup,
    down: wgpu::BindGroup,
    state: wgpu::BindGroup,
    need: wgpu::BindGroup,
    level: Vec<[wgpu::BindGroup; 2]>,
    finer: Vec<wgpu::BindGroup>,
    amount: wgpu::BindGroup,
    flow: wgpu::BindGroup,
    carry: wgpu::BindGroup,
    oil: [wgpu::BindGroup; 2],
    bubbles: [wgpu::BindGroup; 2],
    bubble: [wgpu::BindGroup; 2],
    wet: wgpu::BindGroup,
    soft: [wgpu::BindGroup; 3],
    wide: [wgpu::BindGroup; 3],
    show: wgpu::BindGroup,
}

struct StoredLiquid {
    clock: StepClock,
    plates: Plates,
    /// What a copy needs, in a fixed order.
    textures: Vec<wgpu::Texture>,
    views: Views,
    groups: BindGroups,
    uniforms: wgpu::Buffer,
    /// Which of the two lists of bubbles is the newest.
    list: usize,
    /// What the picture was drawn with.
    drawn: Option<LiquidUniformsRaw>,
    /// The music at the last step. It only goes on with the liquid, so a frozen picture stands still.
    music: [f32; 4],
    last_frame: u64,
}

pub(crate) struct LiquidGrowth {
    layout: wgpu::BindGroupLayout,
    empty: wgpu::TextureView,
    pipelines: Pipelines,
    kept: HashMap<String, StoredLiquid>,
    frame: u64,
}

impl LiquidGrowth {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let mut entries = vec![entry(
            0,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: true,
                min_binding_size: None,
            },
        )];
        entries.extend((0..SLOTS as u32).map(|slot| {
            entry(
                slot + 1,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            )
        }));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_liquid"),
            entries: &entries,
        });
        Self {
            pipelines: Pipelines::new(device, &layout),
            layout,
            empty: view(&texture(device, [1, 1], R32Float)),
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
        Some((&stored.views.picture, stored.drawn?.time))
    }

    /// Lets the liquid of a source go on until its clock, and draws it.
    pub fn advance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        params: &GpuVisualizerParams,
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
        let is_settling = stored.clock.settling > 0;
        let first = steps_so_far(&stored.clock);
        let total = (stored.clock).take(now, was_away, pace, SETTLE_STEPS, MOST_STEPS);
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }

        let dt = (1.0 / STEPS_PER_SEC) as f32;
        // Fewer, wider fingers on the left and many fine ones on the right. As approved at 50.
        let fine = ((50.0 - params.gen_param1) / 32.0).exp2();
        let uniforms = |now: Plates, before: Plates, step: u64, music: [f32; 4]| {
            // Tension is only strong while the liquid rushes. At rest it would undo the fingers.
            let rush = ((now.gap - before.gap) / dt).abs() / now.gap;
            LiquidUniformsRaw {
                now: now.raw(),
                before: before.raw(),
                step: dt,
                tension: (250.0 + 2000.0 * (rush / 2.0).min(1.0)) * fine,
                bubbles: params.gen_param2 * 0.01 * BUBBLES as f32,
                time: (step as f64 / STEPS_PER_SEC) as f32,
                music,
            }
        };

        // The steps of one frame go from the music of the last frame to that of this one. Without
        // that, a beat would look different at other frame rates.
        let last_music = stored.music;
        let heard = if is_settling { [0.0; 4] } else { params.music };
        let mut done = 0;
        while done < total {
            let count = (total - done).min(BATCH);
            let mut bytes = vec![0u8; (u64::from(count) * STRIDE) as usize];
            for i in 0..count {
                let step = first + u64::from(done + i) + 1;
                let part = (done + i + 1) as f32 / total as f32;
                let mut music: [f32; 4] =
                    std::array::from_fn(|n| last_music[n] + (heard[n] - last_music[n]) * part);
                if is_settling {
                    music[1] = first_press(step);
                }
                let before = stored.plates;
                let time = (step as f64 / STEPS_PER_SEC) as f32;
                stored.plates.step(music[1], time, params.gen_pace, dt);
                let raw = uniforms(stored.plates, before, step, music);
                let start = (u64::from(i) * STRIDE) as usize;
                bytes[start..start + size_of::<LiquidUniformsRaw>()]
                    .copy_from_slice(bytemuck::bytes_of(&raw));
            }
            queue.write_buffer(&stored.uniforms, 0, &bytes);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_liquid_enc"),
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
            stored.music = heard;
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let step = steps_so_far(&stored.clock);
        let raw = uniforms(stored.plates, stored.plates, step, stored.music);
        if total == 0 && stored.drawn == Some(raw) {
            return;
        }
        queue.write_buffer(&stored.uniforms, 0, bytemuck::bytes_of(&raw));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lumenlab_liquid_show_enc"),
        });
        stored.show(&mut encoder, pipes);
        queue.submit([encoder.finish()]);
        stored.drawn = Some(raw);
    }

    /// With `copies` it starts as a copy of another one, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: f64,
        copies: bool,
    ) -> StoredLiquid {
        let half = |level: usize| FINE.map(|side| side >> (level + 1));
        let one = |size, format| view(&texture(device, size, format));
        let mut textures = Vec::new();
        let mut copied = |size, format| {
            let texture = texture(device, size, format);
            let view = view(&texture);
            textures.push(texture);
            view
        };
        let views = Views {
            oil: [copied(FINE, R32Float), one(FINE, R32Float)],
            half: copied(half(0), R32Float),
            blurred: [one(half(0), R32Float), copied(half(0), R32Float)],
            state: one(half(0), Rgba32Float),
            flow: one(half(0), Rgba32Float),
            need: (0..LEVELS).map(|l| one(half(l), Rgba32Float)).collect(),
            push: (0..LEVELS)
                .map(|l| match l {
                    0 => [copied(half(l), R32Float), one(half(l), R32Float)],
                    _ => [one(half(l), R32Float), one(half(l), R32Float)],
                })
                .collect(),
            amount: copied([1, 1], R32Float),
            list: [(); 2].map(|()| copied([BUBBLES, 1], Rgba32Float)),
            air: one(FINE, Rg16Float),
            wet: one(FINE, R32Float),
            soft: [(); 3].map(|()| one(half(0), R32Float)),
            wide: [(); 3].map(|()| one(half(1), R32Float)),
            picture: one(PICTURE, Rgba16Float),
        };
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_liquid_u"),
            size: u64::from(BATCH) * STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut new = StoredLiquid {
            clock: StepClock {
                taken: 0,
                settling: SETTLE,
                seen: now,
            },
            plates: Plates::new(),
            textures,
            groups: self.bind_groups(device, &views, &uniforms),
            views,
            uniforms,
            list: 0,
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
                label: Some("lumenlab_liquid_copy_enc"),
            });
            for (from, to) in other.textures.iter().zip(&new.textures) {
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    to.size(),
                );
            }
            queue.submit([encoder.finish()]);
            new.list = other.list;
            new.plates = other.plates;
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
        let group = |slots: &[&wgpu::TextureView]| {
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: uniforms,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<LiquidUniformsRaw>() as u64),
                }),
            }];
            entries.extend((0..SLOTS).map(|slot| wgpu::BindGroupEntry {
                binding: slot as u32 + 1,
                resource: wgpu::BindingResource::TextureView(slots.get(slot).unwrap_or(&none)),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_liquid"),
                layout: &self.layout,
                entries: &entries,
            })
        };
        let v = views;
        BindGroups {
            none: group(&[]),
            half: [0, 1].map(|i: usize| group(&[&v.oil[i]])),
            across: group(&[&v.half]),
            down: group(&[&v.blurred[0]]),
            state: group(&[&v.half, &v.blurred[1]]),
            need: group(&[&v.state, &v.amount]),
            level: (0..LEVELS)
                .map(|l| [0, 1].map(|i: usize| group(&[&v.need[l], &v.push[l][i]])))
                .collect(),
            finer: (0..LEVELS - 1)
                .map(|l| group(&[&v.push[l][0], &v.push[l + 1][0]]))
                .collect(),
            amount: group(&[&v.need[LEVELS - 1]]),
            flow: group(&[&v.state, &v.push[0][0]]),
            carry: group(&[&v.oil[0], &v.flow]),
            oil: [0, 1].map(|i: usize| group(&[&v.oil[i], &v.blurred[1]])),
            bubbles: [0, 1].map(|i: usize| group(&[&v.list[i], &v.flow, &v.blurred[1]])),
            bubble: [0, 1].map(|i: usize| group(&[&v.list[i]])),
            wet: group(&[&v.oil[0], &v.air]),
            soft: [&v.wet, &v.soft[0], &v.soft[1]].map(|from| group(&[from])),
            wide: [&v.soft[2], &v.wide[0], &v.wide[1]].map(|from| group(&[from])),
            show: group(&[&v.wet, &v.soft[2], &v.wide[2], &v.air]),
        }
    }
}

/// Steps since it was seeded.
fn steps_so_far(clock: &StepClock) -> u64 {
    u64::from(SETTLE - clock.settling) + clock.taken
}

/// One pass with the uniforms in `slot`. Without work it only clears.
fn pass(
    encoder: &mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    group: &wgpu::BindGroup,
    slot: u32,
    work: Option<(&wgpu::RenderPipeline, Vertices)>,
) {
    draw(encoder, &[target], group, slot, work.as_slice());
}

impl StoredLiquid {
    fn seed(&mut self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines) {
        let (v, g) = (&self.views, &self.groups);
        pass(encoder, &v.oil[0], &g.none, 0, Some((&pipes.start, FULL)));
        for cleared in [&v.push[0][0], &v.amount, &v.list[self.list]] {
            pass(encoder, cleared, &g.none, 0, None);
        }
        self.blur(encoder, pipes, 0, 0);
    }

    fn blur(&self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines, oil: usize, slot: u32) {
        let (v, g) = (&self.views, &self.groups);
        let mut full = |to, group, pipe| pass(encoder, to, group, slot, Some((pipe, FULL)));
        full(&v.half, &g.half[oil], &pipes.half);
        full(&v.blurred[0], &g.across, &pipes.across);
        full(&v.blurred[1], &g.down, &pipes.down);
    }

    /// One step, with the uniforms in `slot`.
    fn step(&mut self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines, slot: u32) {
        let (v, g) = (&self.views, &self.groups);
        let mut full = |to, group, pipe| pass(encoder, to, group, slot, Some((pipe, FULL)));
        full(&v.state, &g.state, &pipes.state);
        full(&v.need[0], &g.need, &pipes.need);
        // Large differences in pressure are found on coarse grids, small ones on fine grids. The
        // pressure of a level always ends in the first of its pair, so smoothing goes in twos.
        let last = LEVELS - 1;
        for l in 0..last {
            if l == 0 {
                full(&v.push[0][1], &g.level[0][0], &pipes.smooth);
            } else {
                // The first round on a grid starts from no pressure at all.
                full(&v.push[l][1], &g.level[l][0], &pipes.start_smooth);
            }
            full(&v.push[l][0], &g.level[l][1], &pipes.smooth);
            full(&v.need[l + 1], &g.level[l][0], &pipes.coarser);
        }
        full(&v.push[last][1], &g.level[last][0], &pipes.start_smooth);
        full(&v.push[last][0], &g.level[last][1], &pipes.smooth);
        for _ in 0..5 {
            full(&v.push[last][1], &g.level[last][0], &pipes.smooth);
            full(&v.push[last][0], &g.level[last][1], &pipes.smooth);
        }
        for l in (0..last).rev() {
            full(&v.push[l][1], &g.finer[l], &pipes.finer);
            full(&v.push[l][0], &g.level[l][1], &pipes.smooth);
            full(&v.push[l][1], &g.level[l][0], &pipes.smooth);
            full(&v.push[l][0], &g.level[l][1], &pipes.smooth);
        }
        full(&v.amount, &g.amount, &pipes.amount);
        full(&v.flow, &g.flow, &pipes.flow);
        full(&v.oil[1], &g.carry, &pipes.carry);
        self.blur(encoder, pipes, 1, slot);
        let next = 1 - self.list;
        let mut full = |to, group, pipe| pass(encoder, to, group, slot, Some((pipe, FULL)));
        full(&v.list[next], &g.bubbles[self.list], &pipes.bubbles);
        full(&v.oil[0], &g.oil[1], &pipes.sharpen);
        full(&v.oil[1], &g.oil[0], &pipes.sharpen);
        full(&v.oil[0], &g.oil[1], &pipes.sharpen);
        self.list = next;
    }

    fn show(&self, encoder: &mut wgpu::CommandEncoder, pipes: &Pipelines) {
        let (v, g) = (&self.views, &self.groups);
        let bubbles = Some((&pipes.bubble, spots(BUBBLES)));
        pass(encoder, &v.air, &g.bubble[self.list], 0, bubbles);
        pass(encoder, &v.wet, &g.wet, 0, Some((&pipes.wet, FULL)));
        for (to, groups) in [(&v.soft, &g.soft), (&v.wide, &g.wide)] {
            for (i, pipe) in [&pipes.half, &pipes.across, &pipes.down]
                .into_iter()
                .enumerate()
            {
                pass(encoder, &to[i], &groups[i], 0, Some((pipe, FULL)));
            }
        }
        pass(encoder, &v.picture, &g.show, 0, Some((&pipes.show, FULL)));
    }
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_liquid_wgsl"),
            source: wgpu::ShaderSource::Wgsl(LIQUID_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_liquid"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let full = |entry, format| {
            crate::pipeline::fullscreen_pipeline(
                device,
                "pipe_liquid",
                &layout,
                &shader,
                entry,
                &[],
                format,
                None,
            )
        };
        // Where bubbles touch, the clearer one counts.
        let most = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Max,
        };
        let bubble = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pipe_liquid_bubble"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_bubble"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_bubble"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: Rg16Float,
                    blend: Some(wgpu::BlendState {
                        color: most,
                        alpha: most,
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            start: full("fs_start", R32Float),
            half: full("fs_half", R32Float),
            across: full("fs_across", R32Float),
            down: full("fs_down", R32Float),
            state: full("fs_state", Rgba32Float),
            need: full("fs_need", Rgba32Float),
            smooth: full("fs_smooth", R32Float),
            start_smooth: full("fs_smooth_first", R32Float),
            coarser: full("fs_coarser", Rgba32Float),
            finer: full("fs_finer", R32Float),
            amount: full("fs_amount", R32Float),
            flow: full("fs_flow", Rgba32Float),
            carry: full("fs_carry", R32Float),
            sharpen: full("fs_sharpen", R32Float),
            bubbles: full("fs_bubbles", Rgba32Float),
            bubble,
            wet: full("fs_wet", R32Float),
            show: full("fs_show", Rgba16Float),
        }
    }
}

pub(crate) const LIQUID_WGSL: &str = include_str!("shaders/lightshow.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays `bass` for `secs` of the room and returns the gap at every step.
    fn play(secs: f32, pace: f32, bass: impl Fn(f32) -> f32) -> (Plates, Vec<f32>) {
        let mut plates = Plates::new();
        let dt = 1.0 / STEPS_PER_SEC as f32;
        let gaps = (0..(secs * pace / dt) as u32)
            .map(|i| {
                let time = i as f32 * dt;
                plates.step(bass(time / pace), time, pace, dt);
                plates.gap
            })
            .collect();
        (plates, gaps)
    }

    fn kicks(per_sec: f32) -> impl Fn(f32) -> f32 {
        move |t| (-(t * per_sec).fract() / per_sec * 9.0).exp()
    }

    #[test]
    fn every_beat_presses_and_lifts_the_plates() {
        for bpm in [70.0, 90.0, 120.0, 140.0] {
            let (plates, gaps) = play(20.0, 1.0, kicks(bpm / 60.0));
            let beats = (20.0 * bpm / 60.0) as u32;
            assert!(plates.presses.abs_diff(beats) <= 1, "{bpm}: {plates:?}");
            let [low, high] =
                [f32::min, f32::max].map(|f| gaps[960..].iter().copied().fold(0.75, f));
            println!("{bpm} beats a minute: gap from {low:.2} to {high:.2}");
            // Weaker when they come fast.
            assert!(high - low > 0.25, "{bpm}: from {low} to {high}");
        }
    }

    #[test]
    fn it_never_presses_more_than_three_times_a_second() {
        for pace in [0.3, 1.0, 2.0, 8.0] {
            for per_sec in [2.6, 4.0, 7.0, 15.0] {
                let (plates, _) = play(20.0, pace, kicks(per_sec));
                let rate = plates.presses as f32 / 20.0;
                println!("{per_sec} hits a second at pace {pace}: {rate:.2} presses");
                assert!(rate <= 2.55, "{rate} a second");
                // Fifteen a second is one long rumble.
                let is_heard = rate > 1.0 || pace < 1.0 || per_sec > 10.0;
                assert!(is_heard, "only {rate} a second");
            }
        }
    }

    #[test]
    fn a_changing_speed_does_not_bring_presses_closer_together() {
        let dt = 1.0 / STEPS_PER_SEC as f32;
        for (at_hit, between) in [(1.0, 2.0), (1.0, 8.0), (8.0, 1.0), (0.3, 8.0)] {
            let mut plates = Plates::new();
            let (mut room, mut last, mut closest) = (0.0_f32, -9.0, f32::MAX);
            while room < 10.0 {
                // Nine hits a second, each with its own speed.
                let is_hit = (room * 9.0).fract() < 0.3;
                let pace = if is_hit { at_hit } else { between };
                let before = plates.presses;
                plates.step(f32::from(is_hit), room, pace, dt);
                room += dt / pace;
                if plates.presses > before {
                    closest = closest.min(room - last);
                    last = room;
                }
            }
            println!("speed {at_hit} and {between}: {closest:.2} s between presses");
            assert!(plates.presses > 5, "{plates:?}");
            assert!(closest > BETWEEN_PRESSES - 0.01, "{closest} s");
        }
    }

    #[test]
    fn the_gap_stays_within_reason_and_a_long_note_lets_go() {
        let (_, noise) = play(60.0, 1.0, |t| ((t * 91.7).sin() * 43_758.547).fract().abs());
        assert!(noise.iter().all(|gap| (0.38..1.05).contains(gap)));
        let (plates, _) = play(12.0, 1.0, |_| 1.0);
        assert_eq!(plates.presses, 1);
        assert!(plates.gap > 0.6, "{plates:?}");
        // Silence.
        let (plates, gaps) = play(30.0, 1.0, |_| 0.0);
        assert_eq!(plates.presses, 0);
        assert!(gaps.iter().all(|gap| (0.66..0.84).contains(gap)));
    }
}
