//! Takes photos apart, and shows a new pattern made of one shader file, before it goes into the app.
//! `cargo run --release -p lumenlab-gpu --example workbench -- photos <folder> <photo>...`
//! `cargo run --release -p lumenlab-gpu --example workbench -- <shader.wgsl> <folder> [stills|clip|time|long|rates]`
//!
//! `photos` saves for each photo an upright copy without camera data, `study-1.png` with its main colors,
//! light and dark and close-ups, and `shapes-1.svg` with its shapes traced as curves.
//!
//! The shader needs `fn pattern(p: vec2<f32>) -> vec3<f32>`. `pattern.wgsl` says what it can use, and it has
//! the noise of `random.wgsl`. A pattern that remembers also needs `seed` and `grow`, see `memory.wgsl`. The
//! file is read when this starts, so a change to it needs no new build.
//!
//! - `stills` saves a few pictures. With `PHOTO=<file>` also `beside.png`, the photo beside the last one.
//! - `clip` is ten seconds from quiet to full energy, a sheet of its frames and how much flashes. Needs ffmpeg.
//! - `time` measures speed. `HEIGHT=2160` draws in 4K, also in the other modes.
//! - `long` runs 45 minutes of the pattern clock.
//! - `rates` compares frame rates.
//!
//! `ENERGY` is 0 to 1, `COMPLEXITY` and `DETAIL` are 0 to 100. `KICK`, `BASS`, `MIDS` and `HIGHS` are how much
//! of the energy each gets, 0 to 1. For the memory, `STEPS` is its steps for each second, `SETTLE` the steps
//! before the first picture and `CELLS` its height. `WIDTH` gives another shape, and `GPU=vulkan` draws
//! without DirectX. A pattern with more drawing steps gets its own example, such as `filament_loom`, on the
//! same `tools.rs`.
mod study;
mod tools;

use tools::{Gpu, Pattern, setting};
use wgpu::*;

struct OneShader {
    uniform: Buffer,
    show: RenderPipeline,
    memory: Option<Memory>,
    /// Reads the first picture of the memory, and the second.
    groups: [BindGroup; 2],
    /// Which of the two pictures is the newest.
    newest: usize,
}

struct Memory {
    pictures: [TextureView; 2],
    seed: RenderPipeline,
    grow: RenderPipeline,
    steps_per_sec: f64,
    settle: i64,
    /// Steps taken since it settled. None before the first frame.
    taken: Option<i64>,
}

impl OneShader {
    fn new(gpu: &Gpu, source: &str) -> Self {
        let device = &gpu.device;
        let remembers = source.contains("fn grow(");
        // The prototype comes first, so that the lines in a message are its own.
        let mut whole = format!(
            "{source}\n{}\n{}",
            include_str!("pattern.wgsl"),
            include_str!("../../src/shaders/random.wgsl")
        );
        if remembers {
            whole += include_str!("memory.wgsl");
        }
        let shader = gpu.shader(&whole);
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(2, BindingType::Sampler(SamplerBindingType::Filtering)),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry_point, format: TextureFormat| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("workbench_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let uniform = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 48,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Without a memory, one cell that nothing reads.
        let cells = if remembers {
            setting("CELLS", 270.0) as u32
        } else {
            1
        };
        let pictures = [0, 1].map(|_| {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("memory"),
                size: Extent3d {
                    width: (cells * 16).div_ceil(9),
                    height: cells,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba32Float,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            texture.create_view(&Default::default())
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            address_mode_u: AddressMode::MirrorRepeat,
            address_mode_v: AddressMode::MirrorRepeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let groups = [0, 1].map(|i: usize| {
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&pictures[i]),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::Sampler(&sampler),
                    },
                ],
            })
        });
        Self {
            show: pipeline("workbench_fs", TextureFormat::Rgba8Unorm),
            memory: remembers.then(|| Memory {
                seed: pipeline("workbench_seed", TextureFormat::Rgba32Float),
                grow: pipeline("workbench_grow", TextureFormat::Rgba32Float),
                pictures,
                steps_per_sec: f64::from(setting("STEPS", 60.0)),
                settle: setting("SETTLE", 600.0) as i64,
                taken: None,
            }),
            uniform,
            groups,
            newest: 0,
        }
    }

    fn set(&self, gpu: &Gpu, now: f64, energy: f32) {
        let [width, height] = gpu.size.map(|side| side as f32);
        let step = self.memory.as_ref().map_or(0.0, |m| 1.0 / m.steps_per_sec) as f32;
        let music = ["KICK", "BASS", "MIDS", "HIGHS"].map(|band| energy * setting(band, 1.0));
        let uniform: [[f32; 4]; 3] = [
            [
                setting("COMPLEXITY", 50.0),
                setting("DETAIL", 50.0),
                50.0,
                now as f32,
            ],
            music,
            [width, height, step, 0.0],
        ];
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    /// Takes the steps of the memory up to this time. Before the first frame it settles, at times below 0.
    fn remember(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32) {
        let Some(memory) = &self.memory else { return };
        let rate = memory.steps_per_sec;
        let from = memory.taken.unwrap_or(-memory.settle);
        let target = (until * rate + 1e-6) as i64;
        if memory.taken.is_none() {
            self.set(gpu, from as f64 / rate, energy(0.0));
            draw(gpu, &memory.seed, &self.groups[1], &memory.pictures[0]);
        }
        for step in from..target {
            let now = step as f64 / rate;
            self.set(gpu, now, energy(now.max(0.0)));
            let next = 1 - self.newest;
            let group = &self.groups[self.newest];
            draw(gpu, &memory.grow, group, &memory.pictures[next]);
            self.newest = next;
        }
        self.memory.as_mut().unwrap().taken = Some(target);
    }
}

fn draw(gpu: &Gpu, pipeline: &RenderPipeline, group: &BindGroup, into: &TextureView) {
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            color_attachments: &[Some(RenderPassColorAttachment {
                view: into,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([enc.finish()]);
}

impl Pattern for OneShader {
    fn frame(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32) {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.begin(&mut enc);
        gpu.queue.submit([enc.finish()]);
        self.remember(gpu, until, energy);
        self.set(gpu, until, energy(until));
        draw(gpu, &self.show, &self.groups[self.newest], &gpu.view);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.end(&mut enc);
        gpu.queue.submit([enc.finish()]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, folder, rest @ ..] = &args[..] else {
        panic!("which shader, and a folder for the pictures?")
    };
    if what == "photos" {
        assert!(!rest.is_empty(), "which photos?");
        return study::study(folder, rest);
    }
    let source = std::fs::read_to_string(what).expect("a shader file");
    let mode = rest.first().map_or("stills", String::as_str);
    tools::run(folder, mode, |gpu| OneShader::new(gpu, &source));
}
