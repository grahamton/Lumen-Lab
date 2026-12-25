//! Filament: electric threads whose movement leaves silky trails of light, like a long exposure that never
//! ends. It remembers where its threads are (`filament_threads.rs`) and the light they left behind, which
//! fades by the clock of the pattern. Its shaders are in `filament.wgsl`. What happens to it when a look is
//! switched, frozen or exported is the same as for the others, see `growth.rs`.
//!
//! The veils are made of nothing but the threads: every step draws each thread a few times into the stored
//! light. The finished picture is drawn here too, larger for a 4K output or export.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{Rgba16Float, Rgba32Float};

use crate::filament_threads::{POINTS, Point, RATE, SOURCES, Threads};
use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::ink::{FULL, SMALL_HEIGHT, Vertices, spots, texture, view};
use crate::still::STILL_KEY;
use crate::types::GpuVisualizerParams;

/// Size of the stored light. It is soft enough for one size to do for 1080p and 4K.
const SIZE: [u32; 2] = [1920, 1080];
const STEPS_PER_SEC: f64 = RATE as f64;
/// Times that a thread is drawn into the stored light in each step.
const FLASHES: u32 = 4;
/// Pieces drawn between two points of a thread. The same as in the shader.
const FINER: u32 = 4;
/// Most steps in one frame: twice as many as it needs at 15 frames a second.
const MOST_STEPS: u32 = 16;
/// Steps until a new picture looks right, and how many of them one frame takes, live and behind it.
const SETTLE: u32 = 720;
const SETTLE_STEPS: [u32; 2] = [24, 12];
/// Steps that are drawn at once.
const BATCH: u32 = 16;
/// Stored pictures to keep, also of looks that are not shown now. Each takes about 35 MB, or 85 in 4K.
const KEPT: usize = 4;

/// Matches `U` in `filament.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct FilamentUniformsRaw {
    size: [f32; 2],
    threads: u32,
    points: u32,
    first_flash: u32,
    flashes: u32,
    steps: u32,
    keep: f32,
    trail: f32,
    rate: f32,
    ahead: f32,
    unused: f32,
}

struct Pipelines {
    fade: wgpu::RenderPipeline,
    flash: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
    thread: wgpu::RenderPipeline,
    source: wgpu::RenderPipeline,
}

/// Where everything was at one step.
#[derive(Clone)]
struct Pose {
    rows: Vec<Point>,
    spots: [Point; SOURCES],
}

impl Pose {
    fn of(threads: &Threads) -> Self {
        Self {
            rows: threads.rows(),
            spots: threads.spots(),
        }
    }
}

struct StoredFilament {
    clock: StepClock,
    threads: Threads,
    /// The last two steps.
    poses: [Pose; 2],
    light: wgpu::Texture,
    light_view: wgpu::TextureView,
    paths: wgpu::Texture,
    uniforms: wgpu::Buffer,
    /// For drawing into the stored light, and for showing it.
    groups: [wgpu::BindGroup; 2],
    /// The finished picture, small and large.
    pictures: [Option<wgpu::TextureView>; 2],
    /// Which picture was drawn last, at which step and how far after it.
    drawn: Option<(usize, u32, f32)>,
    /// The music at the last step. It only goes on with the threads, so a frozen picture stands still.
    music: [f32; 4],
    last_frame: u64,
}

pub(crate) struct FilamentGrowth {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    empty: wgpu::TextureView,
    pipelines: Pipelines,
    kept: HashMap<String, StoredFilament>,
    frame: u64,
}

impl FilamentGrowth {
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_filament"),
            entries: &[
                entry(0, uniform),
                entry(1, read(false)),
                entry(2, read(true)),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("filament_sampler"),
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
        let (which, step, ahead) = stored.drawn?;
        let secs = (f64::from(step) + f64::from(ahead)) / STEPS_PER_SEC;
        Some((stored.pictures[which].as_ref()?, secs as f32))
    }

    /// Lets the threads of a source go on until its clock, and draws them for an output `height` pixels high.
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
        let base = (params.gen_param1 * 0.01).clamp(0.0, 1.0);
        if !self.kept.contains_key(key) {
            let new = self.create(device, queue, now, base, key != STILL_KEY);
            self.kept.insert(key.to_string(), new);
        }
        let Some(stored) = self.kept.get_mut(key) else {
            return;
        };
        let pipes = &self.pipelines;

        let was_away = stored.last_frame + 1 < self.frame;
        let is_settling = stored.clock.settling > 0;
        let total = (stored.clock).take(now, was_away, pace, SETTLE_STEPS, MOST_STEPS);
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }

        // Silk: bare threads on the left, and light that is stronger and stays longer on the right. As
        // approved at 50.
        let silk = (params.gen_param2 * 0.02).clamp(0.0, 2.0);
        let lasts = 2.2 * (silk - 1.0).exp2();
        let count = stored.threads.count() as u32;
        let uniforms = FilamentUniformsRaw {
            size: SIZE.map(|side| side as f32),
            threads: count,
            points: POINTS as u32,
            first_flash: 0,
            flashes: FLASHES,
            steps: 0,
            keep: (-1.0 / (lasts * (RATE * FLASHES) as f32)).exp(),
            trail: 0.17 * silk,
            rate: RATE as f32,
            ahead: 0.0,
            unused: 0.0,
        };

        // The steps of one frame go from the music of the last frame to that of this one. Without
        // that, a beat would look different at other frame rates.
        let last_music = stored.music;
        let heard = if is_settling { [0.0; 4] } else { params.music };
        let mut done = 0;
        while done < total {
            let steps = (total - done).min(BATCH);
            let raw = FilamentUniformsRaw {
                first_flash: stored.threads.step.wrapping_mul(FLASHES),
                steps,
                ..uniforms
            };
            let mut rows = stored.poses[1].rows.clone();
            for i in 0..steps {
                let part = (done + i + 1) as f32 / total as f32;
                let music =
                    std::array::from_fn(|n| last_music[n] + (heard[n] - last_music[n]) * part);
                stored.threads.advance(base, music, params.gen_pace);
                stored.poses.swap(0, 1);
                stored.poses[1] = Pose::of(&stored.threads);
                rows.extend_from_slice(&stored.poses[1].rows);
            }
            stored.write(queue, &raw, &rows);
            stored.burn(device, queue, pipes, &raw);
            done += steps;
        }
        if total > 0 {
            stored.music = heard;
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let which = usize::from(height > SMALL_HEIGHT);
        // While it settles, its clock stands still.
        let ahead = match stored.clock.settling {
            0 => stored.clock.seen.fract() as f32,
            _ => 0.0,
        };
        let drawn = Some((which, stored.threads.step, ahead));
        if stored.drawn == drawn {
            return;
        }
        if which == 0 && pace != GrowthPace::Still {
            stored.pictures[1] = None;
        }
        let size = SIZE.map(|side| side << which);
        let picture = stored.pictures[which]
            .get_or_insert_with(|| view(&texture(device, size, Rgba16Float)))
            .clone();
        let raw = FilamentUniformsRaw {
            size: size.map(|side| side as f32),
            ahead,
            ..uniforms
        };
        let mut rows = Vec::new();
        for pose in &stored.poses {
            rows.extend_from_slice(&pose.rows);
        }
        for pose in &stored.poses {
            let mut row = [[0.0; 4]; POINTS + 1];
            row[..SOURCES].copy_from_slice(&pose.spots);
            rows.extend(row);
        }
        stored.write(queue, &raw, &rows);
        stored.show(device, queue, pipes, &picture, count);
        stored.drawn = drawn;
    }

    /// With `copies` it starts as a copy of another one, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: f64,
        base: f32,
        copies: bool,
    ) -> StoredFilament {
        // The main picture, or else the one shown last.
        let other = (self.kept.iter())
            .filter(|(key, stored)| copies && *key != STILL_KEY && stored.clock.settling < SETTLE)
            .max_by_key(|(key, stored)| (*key == MAIN_KEY, stored.last_frame))
            .map(|(_, stored)| stored);

        let threads = match other {
            Some(other) => other.threads.clone(),
            None => Threads::new(SIZE[0] as f32 / SIZE[1] as f32, base),
        };
        let pose = Pose::of(&threads);
        let light = texture(device, SIZE, Rgba16Float);
        let light_view = view(&light);
        // The threads before a batch and after each of its steps.
        let rows = threads.count() as u32 * (BATCH + 1);
        let paths = texture(device, [POINTS as u32 + 1, rows], Rgba32Float);
        let paths_view = view(&paths);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_filament_u"),
            size: size_of::<FilamentUniformsRaw>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // What draws into the stored light can't read it, and gets an empty one.
        let groups = [&self.empty, &light_view].map(|light| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_filament"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&paths_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(light),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        });
        if let Some(other) = other {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_filament_copy_enc"),
            });
            encoder.copy_texture_to_texture(
                other.light.as_image_copy(),
                light.as_image_copy(),
                light.size(),
            );
            queue.submit([encoder.finish()]);
        }
        StoredFilament {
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
            poses: other.map_or_else(|| [pose.clone(), pose.clone()], |other| other.poses.clone()),
            threads,
            light,
            light_view,
            paths,
            uniforms,
            groups,
            pictures: [None, None],
            drawn: None,
            music: other.map_or([0.0; 4], |other| other.music),
            last_frame: self.frame,
        }
    }
}

impl StoredFilament {
    fn write(&self, queue: &wgpu::Queue, raw: &FilamentUniformsRaw, rows: &[Point]) {
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(raw));
        let width = POINTS as u32 + 1;
        queue.write_texture(
            self.paths.as_image_copy(),
            bytemuck::cast_slice(rows),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * size_of::<Point>() as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height: rows.len() as u32 / width,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Lets the stored light fade and draws the threads of some steps into it.
    fn burn(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipes: &Pipelines,
        raw: &FilamentUniformsRaw,
    ) {
        let flashes = raw.steps * raw.flashes;
        let keep = f64::from(raw.keep).powf(f64::from(flashes));
        draw(
            device,
            queue,
            &self.light_view,
            &self.groups[0],
            keep,
            &[
                (&pipes.fade, FULL),
                (&pipes.flash, (CORNERS, raw.threads * flashes)),
            ],
        );
    }

    fn show(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipes: &Pipelines,
        picture: &wgpu::TextureView,
        threads: u32,
    ) {
        draw(
            device,
            queue,
            picture,
            &self.groups[1],
            1.0,
            &[
                (&pipes.show, FULL),
                (&pipes.thread, (CORNERS, threads)),
                (&pipes.source, spots(SOURCES as u32)),
            ],
        );
    }
}

/// Corners of the strip that one thread is.
const CORNERS: u32 = ((POINTS as u32 - 1) * FINER + 1) * 2;

/// Draws over what is there. `keep` is the part of it that stays, for the fade.
fn draw(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    group: &wgpu::BindGroup,
    keep: f64,
    work: &[(&wgpu::RenderPipeline, Vertices)],
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("lumenlab_filament_enc"),
    });
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("pass_filament"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    pass.set_bind_group(0, group, &[]);
    pass.set_blend_constant(wgpu::Color {
        r: keep,
        g: keep,
        b: keep,
        a: keep,
    });
    for (pipeline, (corners, count)) in work {
        pass.set_pipeline(pipeline);
        pass.draw(0..*corners, 0..*count);
    }
    drop(pass);
    queue.submit([encoder.finish()]);
}

impl Pipelines {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_filament_wgsl"),
            source: wgpu::ShaderSource::Wgsl(FILAMENT_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_filament"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let pipeline = |vertex, fragment, blend: Option<(wgpu::BlendFactor, _)>| {
            let blend = blend.map(|(dst_factor, operation)| {
                let part = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor,
                    operation,
                };
                wgpu::BlendState {
                    color: part,
                    alpha: part,
                }
            });
            // One large triangle covers everything as a strip too.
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
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: Rgba16Float,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        use wgpu::{BlendFactor as Factor, BlendOperation as Op};
        Self {
            // What is there times a constant, less a tiny bit.
            fade: pipeline(
                "vs",
                "fs_fade",
                Some((Factor::Constant, Op::ReverseSubtract)),
            ),
            flash: pipeline("vs_flash", "fs_flash", Some((Factor::One, Op::Add))),
            show: pipeline("vs", "fs_show", None),
            // Where a thread folds over itself it does not get brighter.
            thread: pipeline("vs_thread", "fs_thread", Some((Factor::One, Op::Max))),
            source: pipeline(
                "vs_source",
                "fs_source",
                Some((Factor::OneMinusSrc, Op::Add)),
            ),
        }
    }
}

pub(crate) const FILAMENT_WGSL: &str = include_str!("shaders/filament.wgsl");
