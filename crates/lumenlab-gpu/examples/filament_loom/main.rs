//! Prototype of Filament (LUMEN-73): threads strung between drifting points, which weave silk out of light.
//! Not part of the app.
//! `cargo run --release -p lumenlab-gpu --example filament_loom -- <folder> [stills|clip|time|long|rates]`
//! `clip` is ten seconds from quiet to full energy, and needs ffmpeg. `long` runs 45 minutes of the pattern
//! clock and then puts all threads out. `rates` compares frame rates. With `HEIGHT=2160` it draws in 4K,
//! with `WIDTH` in another shape, and with `GPU=vulkan` without DirectX.
mod threads;

use std::{
    future::Future,
    io::Write,
    pin::pin,
    process::{Command, Stdio},
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};
use threads::{POINTS, Point, RATE, Threads};
use wgpu::TextureFormat::{Rgba8Unorm, Rgba16Float, Rgba32Float};
use wgpu::*;

/// Flashes in a step. All threads flash together.
const FLASHES: u32 = 4;
/// Most steps drawn at once. A slower frame is drawn in parts.
const MOST_STEPS: u32 = 8;
/// Pieces drawn between two points. The same as in the shader.
const FINER: u32 = 4;
/// Frames that can be timed at once.
const QUERIES: u32 = 600;

fn wait<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return v;
        }
    }
}

/// A number to try out, from the environment.
fn setting(name: &str, default: f32) -> f32 {
    std::env::var(name).map_or(default, |v| v.parse().expect("a number"))
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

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
    device: Device,
    queue: Queue,
    size: [u32; 2],
    threads: Threads,
    /// Where the threads were at the last step that was drawn.
    before: Vec<Point>,
    on: bool,
    uniform: Buffer,
    paths: Texture,
    stored: TextureView,
    shown: Texture,
    shown_view: TextureView,
    group: BindGroup,
    group_show: BindGroup,
    fade: RenderPipeline,
    flash: RenderPipeline,
    show: RenderPipeline,
    thread: RenderPipeline,
    source: RenderPipeline,
    queries: QuerySet,
    solved: Buffer,
    read_ticks: Buffer,
    read: Buffer,
}

impl Filament {
    fn new(size: [u32; 2]) -> Self {
        let backends = match std::env::var("GPU").as_deref() {
            Ok("vulkan") => Backends::VULKAN,
            _ => Backends::DX12,
        };
        let instance = Instance::new(InstanceDescriptor {
            backends,
            ..InstanceDescriptor::new_without_display_handle()
        });
        let adapter = wait(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .unwrap();
        let (device, queue) = wait(adapter.request_device(&DeviceDescriptor {
            required_features: Features::TIMESTAMP_QUERY
                | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
            ..Default::default()
        }))
        .unwrap();
        println!(
            "{}, {}",
            adapter.get_info().name,
            adapter.get_info().backend
        );
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(include_str!("loom.wgsl").into()),
        });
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
        let shown = texture(size, Rgba8Unorm, drawn);
        let shown_view = shown.create_view(&Default::default());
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
        let ticks = u64::from(3 * QUERIES) * 8;
        Self {
            fade: pipe("vs", "fs_fade", Rgba16Float, less),
            flash: pipe("vs_flash", "fs_flash", Rgba16Float, plus),
            show: pipe("vs", "fs_show", Rgba8Unorm, None),
            thread: pipe("vs_thread", "fs_thread", Rgba8Unorm, most),
            source: pipe("vs_source", "fs_source", Rgba8Unorm, screen),
            group: bind(&empty),
            group_show: bind(&stored),
            queries: device.create_query_set(&QuerySetDescriptor {
                label: None,
                ty: QueryType::Timestamp,
                count: 3 * QUERIES,
            }),
            solved: buffer(ticks, BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            read_ticks: buffer(ticks, BufferUsages::COPY_DST | BufferUsages::MAP_READ),
            read: buffer(
                u64::from((size[0] * 4).next_multiple_of(256) * size[1]),
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            ),
            before: rows(&threads),
            on: true,
            size,
            threads,
            uniform,
            paths,
            stored,
            shown,
            shown_view,
            device,
            queue,
        }
    }

    /// Runs the pattern up to this time and draws it. `query` is where to note how long it takes.
    fn frame(&mut self, until: f64, energy: impl Fn(f64) -> f32, query: Option<u32>) {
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
                size: self.size.map(|side| side as f32),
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
            self.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
            let wide = POINTS as u32 + 1;
            self.queue.write_texture(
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
            let query = query.filter(|_| done);
            self.draw(&uniform, done, query);
            if done {
                return;
            }
        }
    }

    fn draw(&self, u: &Uniform, show: bool, query: Option<u32>) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        let note = |enc: &mut CommandEncoder, n| {
            if let Some(query) = query {
                enc.write_timestamp(&self.queries, 3 * query + n);
            }
        };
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
        note(&mut enc, 0);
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
        note(&mut enc, 1);
        if show {
            pass(&mut enc, &self.shown_view, &|pass| {
                pass.set_bind_group(0, &self.group_show, &[]);
                pass.set_pipeline(&self.show);
                pass.draw(0..3, 0..1);
                pass.set_pipeline(&self.thread);
                pass.draw(0..corners, 0..u.threads);
                pass.set_pipeline(&self.source);
                pass.draw(0..4, 0..u.sources);
            });
        }
        note(&mut enc, 2);
        self.queue.submit([enc.finish()]);
    }

    fn done(&self) {
        self.device.poll(PollType::wait_indefinitely()).unwrap();
    }

    /// The picture, as red, green, blue and alpha.
    fn picture(&self) -> Vec<u8> {
        let row = (self.size[0] * 4).next_multiple_of(256);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.shown.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &self.read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            self.shown.size(),
        );
        self.queue.submit([enc.finish()]);
        let bytes = self.bytes(&self.read);
        bytes
            .chunks(row as usize)
            .flat_map(|line| &line[..self.size[0] as usize * 4])
            .copied()
            .collect()
    }

    fn bytes(&self, buffer: &Buffer) -> Vec<u8> {
        buffer.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        self.done();
        let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        buffer.unmap();
        bytes
    }

    /// Milliseconds on the graphics card for every noted frame: the stored light, and what is shown.
    fn times(&self) -> Vec<[f64; 2]> {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.queries, 0..3 * QUERIES, &self.solved, 0);
        enc.copy_buffer_to_buffer(&self.solved, 0, &self.read_ticks, 0, self.solved.size());
        self.queue.submit([enc.finish()]);
        let ticks: Vec<[u64; 3]> = bytemuck::pod_collect_to_vec(&self.bytes(&self.read_ticks));
        let ms = f64::from(self.queue.get_timestamp_period()) / 1e6;
        ticks
            .iter()
            .map(|t| [0, 1].map(|n| (t[n + 1] - t[n]) as f64 * ms))
            .collect()
    }

    fn save(&self, path: &str) {
        let [width, height] = self.size;
        image::RgbaImage::from_raw(width, height, self.picture())
            .unwrap()
            .save(path)
            .unwrap();
        println!("{path}");
    }
}

/// Where all threads are now, with a place at the end of each for its color.
fn rows(threads: &Threads) -> Vec<Point> {
    (0..threads.count())
        .flat_map(|i| threads.points(i).into_iter().chain([threads.info(i)]))
        .collect()
}

/// How bright a picture is in 64 x 36 places, 0 to 1 as light and not as numbers in a file.
fn brightness(rgba: &[u8], [width, height]: [u32; 2]) -> Vec<f64> {
    let light: Vec<f64> = (0..256)
        .map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let mut sums = vec![(0.0, 0.0); 64 * 36];
    for y in (0..height).step_by(3) {
        for x in (0..width).step_by(3) {
            let i = ((y * width + x) * 4) as usize;
            let [r, g, b] = [0, 1, 2].map(|c| light[rgba[i + c] as usize]);
            let sum = &mut sums[(y * 36 / height * 64 + x * 64 / width) as usize];
            sum.0 += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum.1 += 1.0;
        }
    }
    sums.iter().map(|(sum, count)| sum / count).collect()
}

fn average(places: &[f64]) -> f64 {
    places.iter().sum::<f64>() / places.len() as f64
}

/// How much of the picture flashes, by the web guidelines: more than 3 pairs of a rise and a fall of a tenth
/// of full white or more in one second, over more than a quarter of the picture.
fn report_flashes(frames: &[Vec<f64>]) {
    let places = frames[0].len();
    let turns: Vec<Vec<usize>> = (0..places)
        .map(|p| {
            let (mut low, mut high, mut up) = (frames[0][p], frames[0][p], None);
            let mut turns = Vec::new();
            for (n, frame) in frames.iter().enumerate() {
                let now = frame[p];
                low = now.min(low);
                high = now.max(high);
                if now - low >= 0.1 && up != Some(true) {
                    (up, high) = (Some(true), now);
                    turns.push(n);
                } else if high - now >= 0.1 && up != Some(false) {
                    (up, low) = (Some(false), now);
                    turns.push(n);
                }
                // From here on only the way back counts.
                match up {
                    Some(true) => low = now.max(low),
                    Some(false) => high = now.min(high),
                    None => {}
                }
            }
            turns
        })
        .collect();
    let within = |from: usize, least: usize| {
        let count = |t: &&Vec<usize>| t.iter().filter(|n| (from..from + 60).contains(n)).count();
        turns.iter().filter(|t| count(t) >= least).count() as f64 * 100.0 / places as f64
    };
    let worst = |least| {
        (0..frames.len())
            .map(|from| within(from, least))
            .fold(0.0, f64::max)
    };
    let jump = (frames.windows(2))
        .map(|w| (average(&w[1]) - average(&w[0])).abs())
        .fold(0.0, f64::max);
    println!(
        "flashes: more than 3 in a second in at most {:.2}% of the picture (the limit is 25%), one or more in {:.1}%. The whole picture changes by at most {:.2} points of full white in one frame",
        worst(7),
        worst(2),
        jump * 100.0
    );
}

fn main() {
    let folder = std::env::args().nth(1).expect("folder");
    let mode = std::env::args().nth(2).unwrap_or("stills".into());
    let height = setting("HEIGHT", 1080.0) as u32;
    let size = [setting("WIDTH", (height * 16 / 9) as f32) as u32, height];
    let mut pattern = Filament::new(size);
    let steady = setting("ENERGY", 1.0);
    match mode.as_str() {
        "stills" => {
            // Every few seconds at one energy.
            let name = std::env::var("NAME").unwrap_or("still".into());
            for n in 1..=(60.0 * setting("UNTIL", 16.0)) as u32 {
                pattern.frame(f64::from(n) / 60.0, |_| steady, None);
                if n % 240 == 0 && n >= 480 {
                    pattern.save(&format!("{folder}/{name}-{:02}.png", n / 60));
                }
            }
        }
        "clip" => {
            // Six seconds first, so that it starts in the middle of the quiet state.
            let energy = |t: f64| ease((t as f32 - 7.5) / 6.5);
            let args = format!(
                "-v error -y -f rawvideo -pix_fmt rgba -s {}x{} -r 60 -i - -c:v libx264 -crf 15 -pix_fmt yuv420p -movflags +faststart",
                size[0], size[1]
            );
            let mut film = Command::new("ffmpeg")
                .args(args.split(' '))
                .arg(format!("{folder}/clip.mp4"))
                .stdin(Stdio::piped())
                .spawn()
                .expect("ffmpeg");
            let mut bright = Vec::new();
            for n in 1..=960 {
                pattern.frame(f64::from(n) / 60.0, energy, None);
                if n > 360 {
                    let picture = pattern.picture();
                    film.stdin.as_mut().unwrap().write_all(&picture).unwrap();
                    bright.push(brightness(&picture, size));
                }
            }
            drop(film.stdin.take());
            film.wait().unwrap();
            report_flashes(&bright);
        }
        "time" => {
            // Without reading pictures back. Every frame waits for the graphics card.
            for n in 1..=600 {
                pattern.frame(f64::from(n) / 60.0, |_| steady, None);
            }
            pattern.done();
            for paced in [false, true] {
                let (mut whole, mut work) = (Vec::new(), Vec::new());
                let begin = Instant::now();
                let first = pattern.threads.step / 2;
                for n in 0..QUERIES {
                    if paced {
                        while begin.elapsed().as_secs_f64() * 60.0 < f64::from(n) {
                            std::thread::sleep(Duration::from_micros(300));
                        }
                    }
                    let start = Instant::now();
                    pattern.frame(f64::from(first + n + 1) / 60.0, |_| steady, Some(n));
                    work.push(start.elapsed().as_secs_f64() * 1000.0);
                    pattern.done();
                    whole.push(start.elapsed().as_secs_f64() * 1000.0);
                }
                let card = pattern.times();
                println!(
                    "{} x {}, {}:",
                    size[0],
                    size[1],
                    if paced { "60 a second" } else { "flat out" }
                );
                for (name, mut times) in [
                    ("whole frame", whole),
                    ("processor", work),
                    ("graphics card", card.iter().map(|t| t[0] + t[1]).collect()),
                    ("  stored light", card.iter().map(|t| t[0]).collect()),
                    ("  shown", card.iter().map(|t| t[1]).collect()),
                ] {
                    times.drain(..30);
                    times.sort_by(f64::total_cmp);
                    let count = times.len();
                    println!(
                        "  {name}: middle {:.2} ms, slowest 1% from {:.2} ms, slowest {:.2} ms",
                        times[count / 2],
                        times[count * 99 / 100],
                        times[count - 1]
                    );
                }
            }
        }
        "long" => {
            let report = |name: &str, pattern: &Filament| {
                let picture = pattern.picture();
                let count = picture.len() as f64 / 4.0;
                let (pixels, _) = picture.as_chunks::<4>();
                let share = |test: &dyn Fn(&[u8; 4]) -> bool| {
                    pixels.iter().filter(|p| test(p)).count() as f64 * 100.0 / count
                };
                println!(
                    "{name}: {:.2}% of full white on average, {:.1}% of the picture is black (0, 0, 0), {:.2}% is near white",
                    average(&brightness(&picture, pattern.size)) * 100.0,
                    share(&|p| p[..3] == [0, 0, 0]),
                    share(&|p| p[..3].iter().all(|v| *v > 235)),
                );
            };
            let minutes = setting("MINUTES", 45.0) as u32;
            for n in 1..=minutes * 3600 {
                pattern.frame(f64::from(n) / 60.0, |_| steady, None);
                if n % 600 == 0 {
                    pattern.done();
                }
                if n == 900 || n % (minutes * 360) == 0 {
                    report(&format!("{:5.1} min", f64::from(n) / 3600.0), &pattern);
                }
            }
            pattern.save(&format!("{folder}/long-end.png"));
            pattern.on = false;
            for n in 1..=1200 {
                let n = minutes * 3600 + n;
                pattern.frame(f64::from(n) / 60.0, |_| steady, None);
                if n.is_multiple_of(300) {
                    let seconds = (n - minutes * 3600) / 60;
                    report(&format!("{seconds} s after all threads went out"), &pattern);
                }
            }
        }
        "rates" => {
            // The same twelve seconds, at other frame rates.
            let mut pictures = Vec::new();
            for rate in [60, 30, 24, 120, 12] {
                let mut pattern = Filament::new(size);
                for n in 1..=12 * rate {
                    pattern.frame(f64::from(n) / f64::from(rate), |_| steady, None);
                }
                pictures.push(pattern.picture());
                let apart = (pictures[0].iter().zip(&pictures[pictures.len() - 1]))
                    .map(|(a, b)| a.abs_diff(*b))
                    .collect::<Vec<_>>();
                println!(
                    "{rate} frames a second: at most {} of 255 away from 60, on average {:.4}",
                    apart.iter().max().unwrap(),
                    apart.iter().map(|a| f64::from(*a)).sum::<f64>() / apart.len() as f64
                );
            }
        }
        other => panic!("no mode {other}"),
    }
}
