//! Under the Bark: pale threads branch through dead wood, and banded fans open where they are fed. It
//! remembers its threads, how far each is from its root, and its small groups of fans. The shaders are in
//! `bark.wgsl`, and the top of it says what is stored. What happens to it when a look is switched, frozen
//! or exported is the same as for the others, see `growth.rs`.
//!
//! The music does not only count now. A surge of bass runs from the root of a fan to its rim, and mids send
//! food along the threads, so the shader gets the music of the last steps.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{
    Depth32Float, Rg8Unorm, Rg32Float, Rgb10a2Unorm, Rgba8Unorm, Rgba32Float,
};

use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::ink::{SMALL_HEIGHT, Vertices, texture, view};
use crate::still::STILL_KEY;
use crate::types::GpuVisualizerParams;

/// Cells of the wood that threads grow through.
const CELLS: [u32; 2] = [356, 200];
/// Places for small groups of fans, clusters, and fans in each cluster. The same as in the shader.
const TROOPS: [u32; 2] = [20, 12];
const CLUSTERS: [u32; 2] = [7, 5];
const FANS: u32 = 9;
/// Sparks that can be there at once. Most of them find no tip of a thread.
const SPARKS: u32 = 3600;
/// Length of the strip of random values. The same as in the shader.
const NOISE: u32 = 4096;
/// The finished picture. A 4K output or export gets the larger one.
const SIZES: [[u32; 2]; 2] = [[1920, 1080], [3840, 2160]];
const STEPS_PER_SEC: f64 = 60.0;
/// Most steps in one frame: at full speed, enough for 15 frames a second.
const MOST_STEPS: u32 = 16;
/// Steps until a new picture looks right, and how many of them one frame takes, live and behind it.
const SETTLE: u32 = 6000;
const SETTLE_STEPS: [u32; 2] = [160, 60];
/// Steps that are handed to the graphics card at once.
const BATCH: u32 = 64;
/// Stored pictures to keep, also of looks that are not shown now. Each takes about 15 MB, or 40 in 4K.
const KEPT: usize = 4;
/// Steps for which the music is kept. The same as in the shader. Longest for the mids, as food has a long
/// way to go.
const BASS: usize = 64;
const MIDS: usize = 192;
const HIGHS: usize = 32;

/// Matches `Uniforms` in `bark.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct BarkUniformsRaw {
    settings: [f32; 2],
    ahead: f32,
    time: f32,
    music: [f32; 4],
    size: [f32; 2],
    step: f32,
    unused: f32,
    heard: Heard,
}

/// Uniforms of one step lie this far apart, as every graphics card can do that.
const STRIDE: u64 = (size_of::<BarkUniformsRaw>() as u64).next_multiple_of(256);

/// The music at the last steps, newest first.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct Heard {
    bass: [f32; BASS],
    mids: [f32; MIDS],
    highs: [f32; HIGHS],
}

impl Heard {
    fn hear(&mut self, [_, bass, mids, highs]: [f32; 4]) {
        fn push(heard: &mut [f32], now: f32) {
            heard.rotate_right(1);
            heard[0] = now;
        }
        push(&mut self.bass, bass);
        push(&mut self.mids, mids);
        push(&mut self.highs, highs);
    }
}

struct Pipelines {
    seed: wgpu::RenderPipeline,
    grow: wgpu::RenderPipeline,
    troop: wgpu::RenderPipeline,
    eaten: wgpu::RenderPipeline,
    thread: wgpu::RenderPipeline,
    wood: wgpu::RenderPipeline,
    hides: wgpu::RenderPipeline,
    ground: wgpu::RenderPipeline,
    spark: wgpu::RenderPipeline,
    fan: wgpu::RenderPipeline,
}

/// What a finished picture is drawn from. All sources share it, one after the other.
struct Canvas {
    threads: wgpu::TextureView,
    eaten: wgpu::TextureView,
    depth: wgpu::TextureView,
    wood: [wgpu::TextureView; 2],
    has_wood: bool,
    group: wgpu::BindGroup,
}

/// What a picture was drawn with: small or large, and everything that changes it.
type Drawn = (usize, i64, f32, [f32; 2]);

struct StoredBark {
    clock: StepClock,
    /// Steps taken. Below 0 while it settles.
    step: i64,
    /// `now` is read and the other one written, and then they swap. Each has the threads, how far they
    /// are from their roots, and the small groups of fans.
    pictures: [[wgpu::Texture; 3]; 2],
    views: [[wgpu::TextureView; 3]; 2],
    /// For reading each of the two.
    groups: [wgpu::BindGroup; 2],
    now: usize,
    uniforms: wgpu::Buffer,
    /// Small and large.
    finished: [Option<wgpu::TextureView>; 2],
    drawn: Option<Drawn>,
    /// The music at the last step, and before it. It only goes on with the steps, so a frozen picture
    /// stands still.
    music: [f32; 4],
    heard: Heard,
    last_frame: u64,
}

pub(crate) struct BarkGrowth {
    layout: wgpu::BindGroupLayout,
    layout_ground: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Made when the pattern is first shown.
    pipelines: Option<(Pipelines, wgpu::TextureView)>,
    /// Small and large.
    canvases: [Option<Canvas>; 2],
    kept: HashMap<String, StoredBark>,
    frame: u64,
}

impl BarkGrowth {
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
            has_dynamic_offset: true,
            min_binding_size: None,
        };
        let layout = |label, entries: &[_]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        Self {
            layout: layout(
                "bgl_bark",
                &[
                    entry(0, uniform),
                    entry(1, read(false)),
                    entry(2, read(false)),
                    entry(3, read(false)),
                    entry(4, read(false)),
                ],
            ),
            layout_ground: layout(
                "bgl_bark_ground",
                &[
                    entry(0, read(false)),
                    entry(1, read(true)),
                    entry(
                        2,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    entry(3, read(false)),
                    entry(4, read(false)),
                ],
            ),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("bark_sampler"),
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
        self.kept.remove(key);
    }

    pub fn is_grown(&self, key: &str) -> bool {
        (self.kept.get(key)).is_some_and(|stored| stored.clock.settling == 0)
    }

    pub fn picture(&self, key: &str) -> Option<(&wgpu::TextureView, f32)> {
        let stored = self.kept.get(key)?;
        let (which, step, ahead, _) = stored.drawn?;
        let secs = (step as f64 + f64::from(ahead)) / STEPS_PER_SEC;
        Some((stored.finished[which].as_ref()?, secs as f32))
    }

    /// Lets the wood of a source grow until its clock, and draws it for an output `height` pixels high.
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
        if self.pipelines.is_none() {
            let pipelines = Pipelines::new(device, &self.layout, &self.layout_ground);
            self.pipelines = Some((pipelines, random_strip(device, queue)));
        }
        if !self.kept.contains_key(key) {
            let Some(new) = self.create(device, queue, now, key != STILL_KEY) else {
                return;
            };
            self.kept.insert(key.to_string(), new);
        }
        let (Some(stored), Some((pipes, _))) = (self.kept.get_mut(key), &self.pipelines) else {
            return;
        };

        let was_away = stored.last_frame + 1 < self.frame;
        let is_settling = stored.clock.settling > 0;
        let total = (stored.clock).take(now, was_away, pace, SETTLE_STEPS, MOST_STEPS);
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }
        let settings = [params.gen_param1, params.gen_param2].map(|v| (v * 0.02).clamp(0.0, 2.0));

        // The steps of one frame go from the music of the last frame to that of this one. Without
        // that, a beat would look different at other frame rates.
        let last_music = stored.music;
        let heard = if is_settling { [0.0; 4] } else { params.music };
        let mut done = 0;
        while done < total {
            let steps = (total - done).min(BATCH);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_bark_enc"),
            });
            if stored.step == -i64::from(SETTLE) {
                stored.grow(&mut encoder, &pipes.seed, None, 0);
            }
            let mut bytes = vec![0; (u64::from(steps) * STRIDE) as usize];
            for i in 0..steps {
                let part = (done + i + 1) as f32 / total as f32;
                stored.music =
                    std::array::from_fn(|n| last_music[n] + (heard[n] - last_music[n]) * part);
                stored.heard.hear(stored.music);
                let raw = stored.uniforms(settings, CELLS, 0.0);
                let start = (u64::from(i) * STRIDE) as usize;
                bytes[start..start + size_of_val(&raw)].copy_from_slice(bytemuck::bytes_of(&raw));
                stored.grow(&mut encoder, &pipes.grow, Some(&pipes.troop), i);
                stored.step += 1;
            }
            queue.write_buffer(&stored.uniforms, 0, &bytes);
            queue.submit([encoder.finish()]);
            done += steps;
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let which = usize::from(height > SMALL_HEIGHT);
        // While it settles, its clock stands still.
        let ahead = match stored.clock.settling {
            0 => stored.clock.seen.fract() as f32,
            _ => 0.0,
        };
        let drawn = Some((which, stored.step, ahead, settings));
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
        let canvas = self.canvases[which]
            .get_or_insert_with(|| Canvas::new(device, &self.layout_ground, &self.sampler, size));
        let raw = stored.uniforms(settings, SIZES[which], ahead);
        queue.write_buffer(&stored.uniforms, 0, bytemuck::bytes_of(&raw));
        stored.show(device, queue, pipes, &picture, canvas);
        stored.drawn = drawn;
    }

    /// With `copies` it starts as a copy of another one, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        now: f64,
        copies: bool,
    ) -> Option<StoredBark> {
        let (_, strip) = self.pipelines.as_ref()?;
        // The main picture, or else the one shown last.
        let other = (self.kept.iter())
            .filter(|(key, stored)| copies && *key != STILL_KEY && stored.clock.settling < SETTLE)
            .max_by_key(|(key, stored)| (*key == MAIN_KEY, stored.last_frame))
            .map(|(_, stored)| stored);

        let pictures = [(); 2].map(|()| {
            [
                texture(device, CELLS, Rgba32Float),
                texture(device, CELLS, Rg32Float),
                texture(device, TROOPS, Rgba32Float),
            ]
        });
        let views = pictures.each_ref().map(|half| half.each_ref().map(view));
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_bark_u"),
            size: STRIDE * u64::from(BATCH),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groups = views.each_ref().map(|[wood, reach, troops]| {
            let picture = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_bark"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<BarkUniformsRaw>() as u64),
                        }),
                    },
                    picture(1, wood),
                    picture(2, troops),
                    picture(3, strip),
                    picture(4, reach),
                ],
            })
        });
        if let Some(other) = other {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_bark_copy_enc"),
            });
            for (from, to) in other.pictures[other.now].iter().zip(&pictures[0]) {
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    to.size(),
                );
            }
            queue.submit([encoder.finish()]);
        }
        let new = StepClock {
            taken: 0,
            settling: SETTLE,
            seen: now,
        };
        Some(StoredBark {
            clock: StepClock {
                seen: now,
                ..other.map_or(new, |other| other.clock)
            },
            step: other.map_or(-i64::from(SETTLE), |other| other.step),
            pictures,
            views,
            groups,
            now: 0,
            uniforms,
            finished: [None, None],
            drawn: None,
            music: other.map_or([0.0; 4], |other| other.music),
            heard: other.map_or_else(Heard::zeroed, |other| other.heard),
            last_frame: self.frame,
        })
    }
}

impl StoredBark {
    fn uniforms(&self, settings: [f32; 2], size: [u32; 2], ahead: f32) -> BarkUniformsRaw {
        BarkUniformsRaw {
            settings,
            ahead,
            time: ((self.step as f64 + f64::from(ahead)) / STEPS_PER_SEC) as f32,
            music: self.music,
            size: size.map(|side| side as f32),
            step: (1.0 / STEPS_PER_SEC) as f32,
            unused: 0.0,
            heard: self.heard,
        }
    }

    /// One step, or the start of everything, with the uniforms at `slot`.
    fn grow(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        wood: &wgpu::RenderPipeline,
        troop: Option<&wgpu::RenderPipeline>,
        slot: u32,
    ) {
        let next = 1 - self.now;
        let [to_wood, to_reach, to_troops] = &self.views[next];
        let group = &self.groups[self.now];
        draw(
            encoder,
            &[to_wood, to_reach],
            group,
            slot,
            None,
            &[(wood, FULL)],
        );
        if let Some(troop) = troop {
            draw(encoder, &[to_troops], group, slot, None, &[(troop, FULL)]);
        }
        self.now = next;
    }

    fn show(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pipes: &Pipelines,
        picture: &wgpu::TextureView,
        from: &mut Canvas,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lumenlab_bark_show_enc"),
        });
        let group = &self.groups[self.now];
        let mut pass = |targets: &[_], ground, work: &[_]| {
            draw(&mut encoder, targets, group, 0, ground, work);
        };
        if !from.has_wood {
            pass(
                &[&from.wood[0], &from.wood[1]],
                None,
                &[(&pipes.wood, FULL)],
            );
            from.has_wood = true;
        }
        pass(&[&from.eaten], None, &[(&pipes.eaten, FULL)]);
        let pieces = (6 * CELLS[0] * CELLS[1], 1);
        pass(&[&from.threads], None, &[(&pipes.thread, pieces)]);
        let fans = (
            6,
            3 * TROOPS[0] * TROOPS[1] + FANS * CLUSTERS[0] * CLUSTERS[1],
        );
        pass(
            &[picture],
            Some((&from.group, &from.depth)),
            &[
                // First where the fans are, so that nothing is drawn behind them.
                (&pipes.hides, fans),
                (&pipes.ground, FULL),
                (&pipes.spark, (6, SPARKS)),
                (&pipes.fan, fans),
            ],
        );
        queue.submit([encoder.finish()]);
    }
}

impl Canvas {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        size: [u32; 2],
    ) -> Self {
        let threads = view(&texture(device, size, Rgba8Unorm));
        let eaten = view(&texture(device, CELLS, Rgba8Unorm));
        let wood = [Rgb10a2Unorm, Rg8Unorm].map(|format| view(&texture(device, size, format)));
        let picture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_bark_ground"),
            layout,
            entries: &[
                picture(0, &threads),
                picture(1, &eaten),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                picture(3, &wood[0]),
                picture(4, &wood[1]),
            ],
        });
        Self {
            threads,
            eaten,
            depth: view(&texture(device, size, Depth32Float)),
            wood,
            has_wood: false,
            group,
        }
    }
}

/// One triangle over everything.
const FULL: Vertices = (3, 1);

/// Draws into empty pictures, with the uniforms at `slot`.
fn draw(
    encoder: &mut wgpu::CommandEncoder,
    targets: &[&wgpu::TextureView],
    group: &wgpu::BindGroup,
    slot: u32,
    ground: Option<(&wgpu::BindGroup, &wgpu::TextureView)>,
    work: &[(&wgpu::RenderPipeline, Vertices)],
) {
    let targets: Vec<_> = (targets.iter())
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
        label: Some("pass_bark"),
        color_attachments: &targets,
        depth_stencil_attachment: ground.map(|(_, view)| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    });
    pass.set_bind_group(0, group, &[slot * STRIDE as u32]);
    if let Some((ground, _)) = ground {
        pass.set_bind_group(1, ground, &[]);
    }
    for (pipeline, (corners, count)) in work {
        pass.set_pipeline(pipeline);
        pass.draw(0..*corners, 0..*count);
    }
}

/// One long strip of random values, which every fan reads from another place.
fn random_strip(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let mut state = 0x9e37_79b9_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 8) as f32 / 8_388_607.5 - 1.0
    };
    let values: Vec<f32> = (0..NOISE).map(|_| 0.5 * (random() + random())).collect();
    // Each with the next one, so that the shader reads both at once.
    let pairs: Vec<[f32; 2]> = (0..values.len())
        .map(|i| [values[i], values[(i + 1) % values.len()]])
        .collect();
    let strip = texture(device, [NOISE, 1], Rg32Float);
    queue.write_texture(
        strip.as_image_copy(),
        bytemuck::cast_slice(&pairs),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(NOISE * 8),
            rows_per_image: None,
        },
        strip.size(),
    );
    view(&strip)
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        own_layout: &wgpu::BindGroupLayout,
        layout_ground: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_bark_wgsl"),
            source: wgpu::ShaderSource::Wgsl(BARK_WGSL.into()),
        });
        let layout = |label, groups: &[_]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let alone = layout("pl_bark", &[Some(own_layout)]);
        let with_ground = layout("pl_bark_ground", &[Some(own_layout), Some(layout_ground)]);
        // `depth`: for the finished picture only, and whether it says what is hidden.
        let pipeline =
            |vertex, fragment, formats: &[wgpu::TextureFormat], blend, depth: Option<bool>| {
                let layout = if depth.is_some() {
                    &with_ground
                } else {
                    &alone
                };

                let targets: Vec<_> = (formats.iter())
                    .map(|format| {
                        Some(wgpu::ColorTargetState {
                            format: *format,
                            blend,
                            write_mask: match depth {
                                Some(true) => wgpu::ColorWrites::empty(),
                                _ => wgpu::ColorWrites::ALL,
                            },
                        })
                    })
                    .collect();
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
                    depth_stencil: depth.map(|writes| wgpu::DepthStencilState {
                        format: Depth32Float,
                        depth_write_enabled: Some(writes),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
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
        // Where threads cross or join, the highest one counts.
        let highest = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Max,
        };
        let highest = Some(wgpu::BlendState {
            color: highest,
            alpha: highest,
        });
        let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let grown = [Rgba32Float, Rg32Float];
        let last = [Rgb10a2Unorm];
        Self {
            seed: pipeline("vs_all", "fs_seed", &grown, None, None),
            grow: pipeline("vs_all", "fs_grow", &grown, None, None),
            troop: pipeline("vs_all", "fs_troop", &grown[..1], None, None),
            eaten: pipeline("vs_all", "fs_eaten", &[Rgba8Unorm], None, None),
            thread: pipeline("vs_thread", "fs_thread", &[Rgba8Unorm], highest, None),
            wood: pipeline("vs_all", "fs_wood", &[Rgb10a2Unorm, Rg8Unorm], None, None),
            hides: pipeline("vs_fan", "fs_fan_hides", &last, None, Some(true)),
            ground: pipeline("vs_ground", "fs_ground", &last, None, Some(false)),
            spark: pipeline("vs_spark", "fs_spark", &last, over, Some(false)),
            fan: pipeline("vs_fan", "fs_fan", &last, over, Some(false)),
        }
    }
}

pub(crate) const BARK_WGSL: &str = concat!(
    include_str!("shaders/bark.wgsl"),
    include_str!("shaders/random.wgsl"),
);
