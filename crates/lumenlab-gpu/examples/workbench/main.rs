//! Takes photos apart, and shows a new pattern made of one shader file, before it goes into the app.
//! `cargo run --release -p lumenlab-gpu --example workbench -- photos <folder> <photo>...`
//! `cargo run --release -p lumenlab-gpu --example workbench -- <shader> <folder> [mode]`
//!
//! `photos` saves for each photo an upright copy without camera data, `study-1.png` with its main colors,
//! light and dark and close-ups, and `shapes-1.svg` with its shapes traced as curves.
//!
//! The shader needs `fn pattern(p: vec2<f32>) -> vec3<f32>`. `src/shaders/pattern_file.wgsl` says what it
//! can use, and it has the noise of `random.wgsl`. A pattern that remembers also needs `seed` and `grow`,
//! see `pattern_file_memory.wgsl`. All of that is the same in the app, so a finished `.lumenpattern` file
//! runs here too, with the memory and the faders from its comment. The file is read when this starts, so a
//! change to it needs no new build. Before anything is drawn it has to pass the safety check, see
//! `check.rs`.
//!
//! - `stills` saves a few pictures. With `PHOTO=<file>` also `beside.png`, the photo beside the last one.
//! - `clip` is a video with sound, a sheet of its frames, how much moves and how much flashes. Without
//!   `MUSIC` it goes from quiet to full energy and has no sound.
//! - `faders` puts every fader at 0, 50 and 100 on one sheet. `ONLY=FADER1` takes one.
//! - `views` shows the pattern mirrored and zoomed out, as the app draws it.
//! - `flashes` counts flashes with the music, with a strobe and in silence, without a video.
//! - `time` measures speed. `HEIGHT=2160` draws in 4K, also in the other modes.
//! - `long` runs 45 minutes of the pattern clock.
//! - `rates` compares frame rates.
//!
//! `MUSIC` is `drum`, `chord`, `hat`, `mix`, `hold`, `silence` or a file with a song. `LENGTH` is how many seconds
//! a clip takes, `START` where it begins in the song and `BPM` the speed of the pretend instruments. The modes
//! without a clip hear everything at full strength unless `MUSIC` says otherwise. Clips and songs need
//! ffmpeg.
//!
//! `ENERGY` is 0 to 1. `COMPLEXITY`, `DETAIL` and the faders of a file, `FADER1` to `FADER16`, are 0 to
//! 100. `KICK`, `BASS`, `MIDS` and `HIGHS` are how much of each the pattern gets, 0 to 1, also of a song.
//! A clip still plays the whole song.
//! For the memory, `STEPS` is its steps for each second, `SETTLE` the steps before the first picture and
//! `CELLS` its height. `WIDTH` gives another shape, and `GPU=vulkan` draws without DirectX. A pattern with
//! more drawing steps gets its own example, such as `filament_loom`, on the same `tools.rs`.
mod check;
mod study;
mod tools;
mod views;

use lumenlab_gpu::{GpuPatternMemory, PATTERN_FILE_MEMORY_WGSL, PATTERN_FILE_WGSL};
use serde_json::Value;
use tools::{Fader, Gpu, Pattern, music::Heard, setting};
use wgpu::*;

/// A shader, and what the comment at its top says. The settings go before the comment.
struct File {
    source: String,
    memory: Option<GpuPatternMemory>,
    /// Where its own faders are.
    faders: [f32; 16],
    /// Detail, if the file has a name for it, and its own faders.
    called: Vec<Fader>,
}

impl File {
    fn read(path: &str) -> Self {
        let source = std::fs::read_to_string(path).expect("a shader file");
        // A shader that only begins does not have the comment yet.
        let comment = (source.trim_start().strip_prefix("/*"))
            .and_then(|rest| Some(rest.split_once("*/")?.0))
            .filter(|comment| comment.trim_start().starts_with('{'));
        let about: Value = comment.map_or(Value::Null, |comment| {
            serde_json::from_str(comment).expect("the comment at the top is not right")
        });
        let number = |name: &str, field: &str, usual: f32| {
            let usual = (about["memory"][field].as_u64()).map_or(usual, |v| v as f32);
            setting(name, usual) as u32
        };
        let memory = source.contains("fn grow(").then(|| GpuPatternMemory {
            cells: number("CELLS", "cells", 270.0),
            steps: number("STEPS", "steps", 60.0),
            settle: number("SETTLE", "settle", 600.0),
        });
        let own = about["faders"].as_array().cloned().unwrap_or_default();
        let name = |fader: &Value| fader["name"].as_str().unwrap_or("Fader").to_string();
        let faders = std::array::from_fn(|i| {
            own.get(i)
                .and_then(|fader| fader["default"].as_f64())
                .unwrap_or(50.0) as f32
        });
        let mut called: Vec<Fader> = (own.iter().enumerate())
            .map(|(i, fader)| (format!("FADER{}", i + 1), name(fader)))
            .collect();
        if about["detail"].is_object() {
            called.insert(0, ("DETAIL".into(), name(&about["detail"])));
        }
        Self {
            source,
            memory,
            faders,
            called,
        }
    }

    fn faders(&self) -> [f32; 16] {
        std::array::from_fn(|i| setting(&format!("FADER{}", i + 1), self.faders[i]))
    }
}

struct OneShader {
    faders: [f32; 16],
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
    fn new(gpu: &Gpu, file: &File) -> Self {
        let device = &gpu.device;
        let source = &file.source;
        // The prototype comes first, so that the lines in a message are its own.
        let mut whole = format!("{source}{PATTERN_FILE_WGSL}");
        if file.memory.is_some() {
            whole += PATTERN_FILE_MEMORY_WGSL;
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
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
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
                    entry_point: Some("vs_fullscreen"),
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
            size: 112,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Without a memory, one cell that nothing reads.
        let cells = file.memory.map_or(1, |memory| memory.cells);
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
                ],
            })
        });
        Self {
            show: pipeline("fs_show", TextureFormat::Rgba8Unorm),
            faders: file.faders(),
            memory: file.memory.map(|memory| Memory {
                seed: pipeline("fs_seed", TextureFormat::Rgba32Float),
                grow: pipeline("fs_grow", TextureFormat::Rgba32Float),
                pictures,
                steps_per_sec: f64::from(memory.steps),
                settle: memory.settle.into(),
                taken: None,
            }),
            uniform,
            groups,
            newest: 0,
        }
    }

    fn set(&self, gpu: &Gpu, now: f64, music: Heard) {
        let [width, height] = gpu.size.map(|side| side as f32);
        let step = self.memory.as_ref().map_or(0.0, |m| 1.0 / m.steps_per_sec) as f32;
        let own = |row: usize| std::array::from_fn(|i| self.faders[row * 4 + i]);
        let uniform: [[f32; 4]; 7] = [
            [
                setting("COMPLEXITY", 50.0),
                setting("DETAIL", 50.0),
                50.0,
                now as f32,
            ],
            music,
            [width, height, step, 0.0],
            own(0),
            own(1),
            own(2),
            own(3),
        ];
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    /// Takes the steps of the memory up to this time. Before the first frame it settles, at times below 0.
    fn remember(&mut self, gpu: &Gpu, until: f64, music: &dyn Fn(f64) -> Heard) {
        let Some(memory) = &self.memory else { return };
        let rate = memory.steps_per_sec;
        let from = memory.taken.unwrap_or(-memory.settle);
        let target = (until * rate + 1e-6) as i64;
        if memory.taken.is_none() {
            self.set(gpu, from as f64 / rate, music(0.0));
            draw(gpu, &memory.seed, &self.groups[1], &memory.pictures[0]);
        }
        for step in from..target {
            let now = step as f64 / rate;
            self.set(gpu, now, music(now.max(0.0)));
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
    fn frame(&mut self, gpu: &Gpu, until: f64, music: &dyn Fn(f64) -> Heard) {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.begin(&mut enc);
        gpu.queue.submit([enc.finish()]);
        self.remember(gpu, until, music);
        self.set(gpu, until, music(until));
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
    if what == check::FLAG {
        let file = File::read(folder);
        return check::check_and_tell(&file.source, file.memory);
    }
    let file = File::read(what);
    check::check(what, &file.source, file.memory);
    match rest.first().map_or("stills", String::as_str) {
        "views" => views::views(folder, &file.source, file.memory, file.faders()),
        mode => tools::run(folder, mode, &file.called, |gpu| OneShader::new(gpu, &file)),
    }
}
