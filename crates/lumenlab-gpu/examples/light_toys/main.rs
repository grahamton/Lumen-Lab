//! Prototype of two patterns made of long exposures of light toys. Not part of the app.
//! `cargo run --release -p lumenlab-gpu --example light_toys -- <whip|poi> <folder> [stills|clip|time|long|rates]`
//! What these do, and the settings for all prototypes, is at the top of `workbench/main.rs`.
//!
//! The processor works out where every light was over the last seconds. Each frame draws those paths again,
//! so nothing is stored on the graphics card but the places.
#[path = "../workbench/tools.rs"]
mod tools;
mod toys;

use std::sync::OnceLock;

use tools::{Gpu, Pattern, setting};
use toys::{FIBERS, NODES, PARTS, POIS, Poi, RATE, Walls, Whip};
use wgpu::TextureFormat::{Rgba8Unorm, Rgba16Float};
use wgpu::*;

const HALVES: usize = 6;
/// Fine lines in the ribbon of one poi, and its body.
const BRAID: u32 = 17;
/// Moments between two strands that stay in the picture, and how many stay.
const ECHO: u32 = 13;
const ECHOES: u32 = 14;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    size: [f32; 2],
    now: f32,
    /// Seconds since the newest stored moment.
    since: f32,
    head: u32,
    kept: u32,
    strands: u32,
    nodes: u32,
    music: [f32; 4],
    window: f32,
    dt: f32,
    poi: u32,
    /// Moments since the newest strand that stays.
    echo: u32,
    unused: [u32; 4],
}

enum Toy {
    Whip(Whip),
    Poi(Poi),
}

struct LightToys {
    toy: Toy,
    /// Steps between two stored moments, and stored moments.
    every: i64,
    kept: usize,
    window: f32,
    taken: Option<i64>,
    uniform: Buffer,
    places: Buffer,
    film: TextureView,
    veil: TextureView,
    halves: Vec<TextureView>,
    lay: BindGroup,
    show_group: BindGroup,
    down: Vec<BindGroup>,
    up: Vec<BindGroup>,
    pipes: Pipes,
}

struct Pipes {
    strands: RenderPipeline,
    balls: RenderPipeline,
    ribbons: RenderPipeline,
    sheets: RenderPipeline,
    lines: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    show: RenderPipeline,
}

impl LightToys {
    fn new(gpu: &Gpu, which: &str) -> Self {
        let device = &gpu.device;
        let (toy, every, window) = match which {
            "whip" => (Toy::Whip(Whip::new()), 2, setting("WINDOW", 1.6)),
            "poi" => (Toy::Poi(Poi::new()), 1, setting("WINDOW", 3.6)),
            other => panic!("no toy {other}, only whip and poi"),
        };
        let kept = (window * RATE as f32 / every as f32) as usize + 4;
        let lanes = match toy {
            Toy::Whip(_) => FIBERS * NODES,
            Toy::Poi(_) => POIS * PARTS,
        };
        let shader = gpu.shader(&format!(
            "{}\n{}",
            std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/examples/light_toys/toys.wgsl"
            ))
            .unwrap(),
            include_str!("../../src/shaders/random.wgsl")
        ));
        let buffer = |size: usize, usage| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size: size as u64,
                usage: usage | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniform = buffer(size_of::<Uniform>(), BufferUsages::UNIFORM);
        let places = buffer(kept * lanes * 16, BufferUsages::STORAGE);
        let texture = |[width, height]: [u32; 2]| {
            device
                .create_texture(&TextureDescriptor {
                    label: None,
                    size: Extent3d {
                        width: width.max(1),
                        height: height.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: Rgba16Float,
                    usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        let film = texture(gpu.size);
        let small = [960 * gpu.size[0] / (gpu.size[1] * 16 / 9), 540];
        let veil = texture(small);
        // The glow is worked out from the same size for every output, so that it looks the same.
        let wide = 960 * gpu.size[0] / (gpu.size[1] * 16 / 9);
        let halves: Vec<_> = (0..HALVES)
            .map(|n| texture([wide >> n, 540 >> n]))
            .collect();
        let blank = texture([1, 1]);

        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty,
            count: None,
        };
        let held = |ty| BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let picture = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(0, held(BufferBindingType::Uniform)),
                entry(1, held(BufferBindingType::Storage { read_only: true })),
                entry(3, BindingType::Sampler(SamplerBindingType::Filtering)),
                entry(4, picture),
                entry(5, picture),
                entry(6, picture),
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let group = |pictures: [&TextureView; 3]| {
            let mut entries = vec![
                BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: places.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::Sampler(&sampler),
                },
            ];
            for (i, view) in pictures.into_iter().enumerate() {
                entries.push(BindGroupEntry {
                    binding: 4 + i as u32,
                    resource: BindingResource::TextureView(view),
                });
            }
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &entries,
            })
        };
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |vs: &str, fs: &str, format: TextureFormat, targets: usize, adds: bool| {
            let sum = BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            };
            let target = Some(ColorTargetState {
                format,
                blend: adds.then_some(BlendState {
                    color: sum,
                    alpha: sum,
                }),
                write_mask: ColorWrites::ALL,
            });
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fs),
                layout: Some(&pipeline_layout),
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
                    targets: &vec![target; targets],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let none = &blank;
        Self {
            lay: group([none; 3]),
            show_group: group([&film, &halves[0], &veil]),
            down: (0..HALVES)
                .map(|n| group([if n == 0 { &film } else { &halves[n - 1] }, none, none]))
                .collect(),
            up: (1..HALVES)
                .map(|n| group([&halves[n], none, none]))
                .collect(),
            pipes: Pipes {
                balls: pipeline("ball_vs", "ball_fs", Rgba16Float, 1, true),
                strands: pipeline("strand_vs", "line_fs", Rgba16Float, 1, true),
                ribbons: pipeline("ribbon_vs", "ribbon_fs", Rgba16Float, 1, true),
                sheets: pipeline("sheet_vs", "sheet_fs", Rgba16Float, 1, true),
                lines: pipeline("line_vs", "line_fs", Rgba16Float, 1, true),
                down: pipeline("whole_vs", "down_fs", Rgba16Float, 1, false),
                up: pipeline("whole_vs", "up_fs", Rgba16Float, 1, true),
                show: pipeline("whole_vs", "show_fs", Rgba8Unorm, 1, false),
            },
            toy,
            every,
            kept,
            window,
            taken: None,
            uniform,
            places,
            film,
            veil,
            halves,
        }
    }

    /// Moves the toy up to this time and stores where its lights were.
    fn play(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32) -> i64 {
        let target = (until * RATE as f64 + 1e-6) as i64;
        let from = self.taken.unwrap_or(-12 * RATE);
        for step in from..target {
            let t = step as f64 / RATE as f64;
            let song = song(t);
            let now = energy(t.max(0.0));
            let gain = ["KICK", "BASS", "MIDS", "HIGHS"].map(|band| setting(band, 1.0));
            let heard = song.unwrap_or_else(|| pretend(t).map(|v| v * now));
            let heard = [0, 1, 2, 3].map(|i| heard[i] * gain[i]);
            match &mut self.toy {
                Toy::Whip(whip) => {
                    // 0 is no box, 1 one that moves, 2 one that stays at the edges of the picture.
                    let walls = match setting("BOX", 1.0) as i32 {
                        0 => None,
                        1 => Some(Walls::moving(t)),
                        _ => Some(Walls::REST),
                    };
                    let [kick, drum, chord, hat] = heard;
                    // It was tuned with a pretend bass drum that is not a kick.
                    let kick = if song.is_some() { kick } else { 0.0 };
                    whip.step(t, setting("BASE", 0.30), [kick, drum, chord, hat], walls);
                }
                Toy::Poi(poi) => poi.step(t, heard),
            }
            if step.rem_euclid(self.every) != 0 {
                continue;
            }
            let moment = match &self.toy {
                Toy::Whip(whip) => whip.moment(),
                Toy::Poi(poi) => poi.moment(),
            };
            let slot = (step / self.every).rem_euclid(self.kept as i64) as usize;
            let bytes: &[u8] = bytemuck::cast_slice(&moment);
            (gpu.queue).write_buffer(&self.places, (slot * bytes.len()) as u64, bytes);
        }
        self.taken = Some(target);
        target
    }
}

/// Pretend music: a drum on every beat, a hi-hat twice a beat, and a chord every four beats that swells
/// and dies away. In the order kick, bass, mids and highs.
fn pretend(t: f64) -> [f32; 4] {
    let beats = t * f64::from(setting("BPM", 120.0)) / 60.0;
    let beat = beats.rem_euclid(1.0) as f32;
    let drum = (-beat * 4.5).exp();
    let bar = (beats / 4.0).rem_euclid(1.0) as f32;
    let chord = (bar / 0.12).min(1.0) * (1.0 - ((bar - 0.45) / 0.25).clamp(0.0, 1.0));
    [drum, drum, chord, (-(beat * 2.0).fract() * 6.0).exp()]
}

/// How loud the kick, bass, mids and highs of a real song are, if `SONG` names a file with them: one
/// line for each frame, 60 a second. It starts at second 6, where the clip does.
fn song(t: f64) -> Option<[f32; 4]> {
    static SONG: OnceLock<Option<Vec<[f32; 4]>>> = OnceLock::new();
    let song = SONG.get_or_init(|| {
        let lines = std::fs::read_to_string(std::env::var_os("SONG")?).expect("the song");
        let numbers = |line: &str| {
            let mut all = line.split(' ').map(|v| v.parse().expect("a number"));
            [0; 4].map(|_| all.next().expect("four numbers"))
        };
        Some(lines.lines().map(numbers).collect())
    });
    let frame = ((t - 6.0) * 60.0).floor();
    let heard = (frame >= 0.0).then(|| song.as_ref()?.get(frame as usize).copied());
    song.as_ref().map(|_| heard.flatten().unwrap_or_default())
}

fn pass(
    enc: &mut CommandEncoder,
    into: &[&TextureView],
    keep: bool,
    draw: impl FnOnce(&mut RenderPass),
) {
    let attachments: Vec<_> = (into.iter())
        .map(|view| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: if keep {
                        LoadOp::Load
                    } else {
                        LoadOp::Clear(Color::BLACK)
                    },
                    store: StoreOp::Store,
                },
            })
        })
        .collect();
    draw(&mut enc.begin_render_pass(&RenderPassDescriptor {
        color_attachments: &attachments,
        ..Default::default()
    }));
}

impl Pattern for LightToys {
    fn frame(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32) {
        let steps = self.play(gpu, until, energy);
        let now = energy(until);
        let newest = (steps - 1).div_euclid(self.every);
        let poi = matches!(self.toy, Toy::Poi(_));
        let (strands, nodes) = if poi { (POIS, PARTS) } else { (FIBERS, NODES) };
        let dt = self.every as f32 / RATE as f32;
        let uniform = Uniform {
            size: gpu.size.map(|v| v as f32),
            now: until as f32,
            since: (until - (newest * self.every) as f64 / RATE as f64) as f32,
            head: newest.rem_euclid(self.kept as i64) as u32,
            kept: self.kept as u32,
            strands: strands as u32,
            nodes: nodes as u32,
            music: ["KICK", "BASS", "MIDS", "HIGHS"].map(|band| now * setting(band, 1.0)),
            // Shorter trails in busy moments, so that old sweeps make room for new ones.
            window: match &self.toy {
                Toy::Whip(whip) => self.window * (1.0 - 0.36 * whip.busy),
                Toy::Poi(_) => self.window,
            },
            dt,
            poi: u32::from(poi),
            echo: newest.rem_euclid(i64::from(ECHO)) as u32,
            unused: [0; 4],
        };
        (gpu.queue).write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        gpu.begin(&mut enc);
        let whole = |pipe: &RenderPipeline, group: &BindGroup, pass: &mut RenderPass| {
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        let pieces = self.kept as u32 - 3;
        pass(&mut enc, &[&self.film], false, |p| {
            p.set_bind_group(0, &self.lay, &[]);
            if poi {
                p.set_pipeline(&self.pipes.ribbons);
                p.draw(0..12, 0..pieces * POIS as u32 * BRAID);
                p.set_pipeline(&self.pipes.balls);
                p.draw(0..6, 0..POIS as u32);
            } else {
                p.set_pipeline(&self.pipes.lines);
                p.draw(0..12, 0..pieces * strands as u32 * 2);
                p.set_pipeline(&self.pipes.strands);
                let shown = (ECHOES + 1) * strands as u32 * (NODES as u32 - 1);
                p.draw(0..18, 0..shown);
            }
        });
        // The veil is soft, so a small picture is enough for every output.
        pass(&mut enc, &[&self.veil], false, |p| {
            p.set_bind_group(0, &self.lay, &[]);
            p.set_pipeline(&self.pipes.sheets);
            let swept = if poi { POIS } else { FIBERS / 4 * (NODES - 2) };
            p.draw(0..6, 0..pieces / 2 * swept as u32);
        });
        for n in 0..HALVES {
            pass(&mut enc, &[&self.halves[n]], false, |p| {
                whole(&self.pipes.down, &self.down[n], p);
            });
        }
        for n in (1..HALVES).rev() {
            pass(&mut enc, &[&self.halves[n - 1]], true, |p| {
                whole(&self.pipes.up, &self.up[n - 1], p);
            });
        }
        pass(&mut enc, &[&gpu.view], false, |p| {
            whole(&self.pipes.show, &self.show_group, p);
        });
        gpu.end(&mut enc);
        gpu.queue.submit([enc.finish()]);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [which, folder, rest @ ..] = &args[..] else {
        panic!("whip or poi, and a folder for the pictures?")
    };
    let mode = rest.first().map_or("stills", String::as_str);
    tools::run(folder, mode, |gpu| LightToys::new(gpu, which));
}
