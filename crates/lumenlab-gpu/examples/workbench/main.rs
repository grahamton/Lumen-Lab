//! Shows a new pattern made of one shader, before it goes into the app.
//! `cargo run --release -p lumenlab-gpu --example workbench -- <shader.wgsl> <folder> [stills|clip|time|long|rates]`
//! The shader needs `fn pattern(p: vec2<f32>) -> vec3<f32>`. `pattern.wgsl` says what it can use. It is
//! read when this starts, so a change to it needs no new build.
//!
//! - `stills` saves a few pictures. With `PHOTO=<file>` also `beside.png`, the photo beside the last one.
//! - `clip` is ten seconds from quiet to full energy, a sheet of its frames and how much flashes. Needs ffmpeg.
//! - `time` measures speed. `HEIGHT=2160` draws in 4K, also in the other modes.
//! - `long` runs 45 minutes of the pattern clock.
//! - `rates` compares frame rates.
//!
//! `ENERGY` is 0 to 1, `COMPLEXITY` and `DETAIL` are 0 to 100. `WIDTH` gives another shape, and `GPU=vulkan`
//! draws without DirectX. A pattern with more than one drawing step gets its own example, such as
//! `filament_loom`, on the same `tools.rs`.
mod tools;

use tools::{Gpu, Pattern, setting};
use wgpu::*;

struct OneShader {
    uniform: Buffer,
    group: BindGroup,
    pipeline: RenderPipeline,
}

impl OneShader {
    fn new(gpu: &Gpu, source: &str) -> Self {
        // The prototype comes first, so that the lines in a message are its own.
        let shader = gpu.shader(&format!("{source}\n{}", include_str!("pattern.wgsl")));
        let pipeline = gpu
            .device
            .create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("pattern"),
                layout: None,
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some("workbench_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some("workbench_fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(TextureFormat::Rgba8Unorm.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let uniform = gpu.device.create_buffer(&BufferDescriptor {
            label: None,
            size: 48,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = gpu.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            uniform,
            group,
            pipeline,
        }
    }
}

impl Pattern for OneShader {
    fn frame(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32) {
        let [width, height] = gpu.size.map(|side| side as f32);
        let uniform: [[f32; 4]; 3] = [
            [
                setting("COMPLEXITY", 50.0),
                setting("DETAIL", 50.0),
                50.0,
                until as f32,
            ],
            [energy(until); 4],
            [width, height, 0.0, 0.0],
        ];
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.begin(&mut enc);
        {
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &gpu.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.end(&mut enc);
        gpu.queue.submit([enc.finish()]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [shader, folder, mode @ ..] = &args[..] else {
        panic!("which shader, and a folder for the pictures?")
    };
    let source = std::fs::read_to_string(shader).expect("a shader file");
    let mode = mode.first().map_or("stills", String::as_str);
    tools::run(folder, mode, |gpu| OneShader::new(gpu, &source));
}
