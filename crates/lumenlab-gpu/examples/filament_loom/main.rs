//! Prototype of Filament (LUMEN-73): threads strung between drifting points, which weave silk out of light.
//! Not part of the app.
//! `cargo run --release -p lumenlab-gpu --example filament_loom -- <folder> [stills|clip|time|long|rates]`
//! What these do, and the settings for all prototypes, is at the top of `workbench/main.rs`.
mod threads;
#[path = "../workbench/tools.rs"]
mod tools;

use threads::{POINTS, Point, RATE, Threads};
use tools::{Gpu, Pattern, music::Heard, setting};
use wgpu::TextureFormat::{Rgba8Unorm, Rgba16Float, Rgba32Float};
use wgpu::*;

/// Flashes in a step. All threads flash together.
const FLASHES: u32 = 4;
/// Most steps drawn at once. A slower frame is drawn in parts.
const MOST_STEPS: u32 = 8;
/// Pieces drawn between two points. The same as in the shader.
const FINER: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    size: [f32; 2],
    threads: u32,
    points: u32,
    first_flash: u32,
    flashes: u32,
    steps: u32,
    keep: f32,
    trail: f32,
    rate: f32,
    sources: u32,
    source_light: f32,
    silk: f32,
    calm: f32,
    ceiling: f32,
    line: f32,
}

struct Filament {
    threads: Threads,
    /// Where the threads were at the last step that was drawn.
    before: Vec<Point>,
    on: bool,
    uniform: Buffer,
    paths: Texture,
    stored: TextureView,
    group: BindGroup,
    group_show: BindGroup,
    fade: RenderPipeline,
    flash: RenderPipeline,
    show: RenderPipeline,
    thread: RenderPipeline,
    source: RenderPipeline,
}

impl Filament {
    fn new(gpu: &Gpu) -> Self {
        let (device, size) = (&gpu.device, gpu.size);
        let shader = gpu.shader(include_str!("loom.wgsl"));
        let threads = Threads::new(size[0] as f32 / size[1] as f32);
        let count = threads.count() as u32;
        println!("{count} threads at most");

        let texture = |[width, height]: [u32; 2], format, usage| {
            device.create_texture(&TextureDescriptor {
                label: None,
                size: Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: usage | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            })
        };
        let drawn = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
        let paths = texture(
            [POINTS as u32 + 1, count * (MOST_STEPS + 1) + 1],
            Rgba32Float,
            TextureUsages::COPY_DST,
        );
        let stored = texture(size, Rgba16Float, drawn).create_view(&Default::default());
        let buffer = |size, usage| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let uniform = buffer(
            size_of::<Uniform>() as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        let floats = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let numbers = BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[numbers, floats(1), floats(2)],
        });
        // What draws into the stored picture can't have it bound, and gets an empty one.
        let empty = texture([1, 1], Rgba16Float, drawn).create_view(&Default::default());
        let paths_view = paths.create_view(&Default::default());
        let bind = |picture: &TextureView| {
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::TextureView(&paths_view),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(picture),
                    },
                ],
            })
        };
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipe = |vs: &str, fs: &str, format, blend: Option<BlendComponent>| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: blend.map(|color| BlendState {
                            color,
                            alpha: BlendComponent::OVER,
                        }),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                primitive: PrimitiveState {
                    topology: PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let add = |dst_factor, operation| {
            Some(BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor,
                operation,
            })
        };
        let plus = add(BlendFactor::One, BlendOperation::Add);
        let screen = add(BlendFactor::OneMinusSrc, BlendOperation::Add);
        // Where a thread folds over itself it does not get brighter.
        let most = add(BlendFactor::One, BlendOperation::Max);
        // What is there times a constant, less a tiny bit.
        let less = add(BlendFactor::Constant, BlendOperation::ReverseSubtract);
        Self {
            fade: pipe("vs", "fs_fade", Rgba16Float, less),
            flash: pipe("vs_flash", "fs_flash", Rgba16Float, plus),
            show: pipe("vs", "fs_show", Rgba8Unorm, None),
            thread: pipe("vs_thread", "fs_thread", Rgba8Unorm, most),
            source: pipe("vs_source", "fs_source", Rgba8Unorm, screen),
            group: bind(&empty),
            group_show: bind(&stored),
            before: rows(&threads),
            on: true,
            threads,
            uniform,
            paths,
            stored,
        }
    }

    /// `first` and `show` are for the first and the last part of a frame.
    fn draw(&self, gpu: &Gpu, u: &Uniform, first: bool, show: bool) {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let pass =
            |enc: &mut CommandEncoder, view: &TextureView, work: &dyn Fn(&mut RenderPass)| {
                let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Load,
                            store: StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                work(&mut pass);
            };
        let corners = ((POINTS as u32 - 1) * FINER + 1) * 2;
        if first {
            gpu.begin(&mut enc);
        }
        if u.steps > 0 {
            pass(&mut enc, &self.stored, &|pass| {
                pass.set_bind_group(0, &self.group, &[]);
                pass.set_pipeline(&self.fade);
                let keep = f64::from(u.keep).powf(f64::from(u.steps * u.flashes));
                pass.set_blend_constant(Color {
                    r: keep,
                    g: keep,
                    b: keep,
                    a: keep,
                });
                pass.draw(0..3, 0..1);
                pass.set_pipeline(&self.flash);
                pass.draw(0..corners, 0..u.threads * u.steps * u.flashes);
            });
        }
        if show {
            pass(&mut enc, &gpu.view, &|pass| {
                pass.set_bind_group(0, &self.group_show, &[]);
                pass.set_pipeline(&self.show);
                pass.draw(0..3, 0..1);
                pass.set_pipeline(&self.thread);
                pass.draw(0..corners, 0..u.threads);
                pass.set_pipeline(&self.source);
                pass.draw(0..4, 0..u.sources);
            });
            gpu.end(&mut enc);
        }
        gpu.queue.submit([enc.finish()]);
    }
}

impl Pattern for Filament {
    fn frame(&mut self, gpu: &Gpu, until: f64, music: &dyn Fn(f64) -> Heard) {
        // It follows the loudest part of the music.
        let energy = |t: f64| music(t).into_iter().fold(0.0, f32::max);
        let mut first = true;
        let last = (until * f64::from(RATE) + 1e-6) as u32;
        loop {
            let steps = (last - self.threads.step).min(MOST_STEPS);
            let first_flash = self.threads.step * FLASHES;
            let mut data = self.before.clone();
            for _ in 0..steps {
                let now = f64::from(self.threads.step) / f64::from(RATE);
                self.threads.advance(energy(now), self.on);
                self.before = rows(&self.threads);
                data.extend_from_slice(&self.before);
            }
            let mut spots = vec![[0.0; 4]; POINTS + 1];
            let sources = self.threads.sources();
            for (i, (spot, at)) in spots.iter_mut().zip(&sources).enumerate() {
                *spot = [at[0], at[1], self.threads.source_light(i), 0.0];
            }
            data.extend(spots);
            // The stored light falls to about a third in this many seconds.
            let lasts = setting("LASTS", 2.2);
            let uniform = Uniform {
                size: gpu.size.map(|side| side as f32),
                threads: self.threads.count() as u32,
                points: POINTS as u32,
                first_flash,
                flashes: FLASHES,
                steps,
                keep: (-1.0 / (lasts * (RATE * FLASHES) as f32)).exp(),
                // More threads leave less each.
                trail: setting("TRAIL", 0.17) * (1.0 - 0.45 * energy(until)),
                rate: RATE as f32,
                sources: sources.len() as u32,
                source_light: setting("SOURCE", 1.0),
                silk: setting("SILK", 1.0),
                calm: setting("CALM", 0.12),
                ceiling: setting("CEILING", 1.4),
                line: setting("LINE", 0.0014),
            };
            gpu.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
            let wide = POINTS as u32 + 1;
            gpu.queue.write_texture(
                self.paths.as_image_copy(),
                bytemuck::cast_slice(&data),
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wide * 16),
                    rows_per_image: None,
                },
                Extent3d {
                    width: wide,
                    height: data.len() as u32 / wide,
                    depth_or_array_layers: 1,
                },
            );
            let done = self.threads.step == last;
            self.draw(gpu, &uniform, first, done);
            first = false;
            if done {
                return;
            }
        }
    }

    fn put_out(&mut self) -> bool {
        self.on = false;
        true
    }
}

/// Where all threads are now, with a place at the end of each for its color.
fn rows(threads: &Threads) -> Vec<Point> {
    (0..threads.count())
        .flat_map(|i| threads.points(i).into_iter().chain([threads.info(i)]))
        .collect()
}

fn main() {
    let folder = std::env::args().nth(1).expect("folder");
    let mode = std::env::args().nth(2).unwrap_or("stills".into());
    tools::run(&folder, &mode, &[], Filament::new);
}
