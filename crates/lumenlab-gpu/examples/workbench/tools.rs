//! What every prototype of a pattern needs: stills, a photo beside them, a clip, speed and a long run.
//! A prototype brings its own shader and drawing steps as a `Pattern`, and calls `run`.
use std::{
    future::Future,
    io::Write,
    pin::pin,
    process::{Command, Stdio},
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

use image::{
    RgbaImage,
    imageops::{self, FilterType},
};
use wgpu::*;

/// Frames that are timed in one go.
const TIMED: u32 = 600;

pub trait Pattern {
    /// Runs the pattern up to this time in seconds and draws it into `gpu.view`. Call `gpu.begin` before
    /// the first and `gpu.end` after the last drawing step of a frame. `energy` is 0 when quiet, 1 when full.
    fn frame(&mut self, gpu: &Gpu, until: f64, energy: &dyn Fn(f64) -> f32);

    /// Stops adding light, for a pattern that remembers its last frame. False if it can't.
    fn put_out(&mut self) -> bool {
        false
    }
}

/// The graphics card, and the picture to draw into.
pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
    pub size: [u32; 2],
    pub view: TextureView,
    shown: Texture,
    read: Buffer,
    queries: QuerySet,
    /// The frame that is being timed.
    timed: Option<u32>,
}

pub fn wait<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return v;
        }
    }
}

/// A number to try out, from the environment.
pub fn setting(name: &str, default: f32) -> f32 {
    std::env::var(name).map_or(default, |v| v.parse().expect("a number"))
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Gpu {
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
        .expect("a graphics card");
        let (device, queue) = wait(adapter.request_device(&DeviceDescriptor {
            required_features: Features::TIMESTAMP_QUERY
                | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                | Features::FLOAT32_FILTERABLE,
            ..Default::default()
        }))
        .unwrap();
        let info = adapter.get_info();
        println!("{}, {}", info.name, info.backend);
        let shown = device.create_texture(&TextureDescriptor {
            label: Some("shown"),
            size: Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        Self {
            view: shown.create_view(&Default::default()),
            shown,
            read: device.create_buffer(&BufferDescriptor {
                label: Some("read"),
                size: u64::from((size[0] * 4).next_multiple_of(256) * size[1]),
                usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            queries: device.create_query_set(&QuerySetDescriptor {
                label: None,
                ty: QueryType::Timestamp,
                count: 2 * TIMED,
            }),
            timed: None,
            device,
            queue,
            size,
        }
    }

    /// Compiles a shader. Stops with the line and the reason if there is a mistake in it.
    pub fn shader(&self, source: &str) -> ShaderModule {
        let scope = self.device.push_error_scope(ErrorFilter::Validation);
        let shader = self.device.create_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(source.into()),
        });
        if wait(scope.pop()).is_some() {
            for message in wait(shader.get_compilation_info()).messages {
                let line = message.location.map_or(0, |at| at.line_number);
                eprintln!("line {line}: {}", message.message);
            }
            std::process::exit(1);
        }
        shader
    }

    pub fn begin(&self, enc: &mut CommandEncoder) {
        self.note(enc, 0);
    }

    pub fn end(&self, enc: &mut CommandEncoder) {
        self.note(enc, 1);
    }

    fn note(&self, enc: &mut CommandEncoder, which: u32) {
        if let Some(n) = self.timed {
            enc.write_timestamp(&self.queries, 2 * n + which);
        }
    }

    fn done(&self) {
        self.device.poll(PollType::wait_indefinitely()).unwrap();
    }

    fn bytes(&self, buffer: &Buffer) -> Vec<u8> {
        buffer.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        self.done();
        let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        buffer.unmap();
        bytes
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
        self.bytes(&self.read)
            .chunks(row as usize)
            .flat_map(|line| &line[..self.size[0] as usize * 4])
            .copied()
            .collect()
    }

    fn image(&self) -> RgbaImage {
        RgbaImage::from_raw(self.size[0], self.size[1], self.picture()).unwrap()
    }

    /// Milliseconds on the graphics card for every timed frame.
    fn times(&self) -> Vec<f64> {
        let size = u64::from(2 * TIMED) * 8;
        let buffer = |usage| {
            self.device.create_buffer(&BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let solved = buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
        let read = buffer(BufferUsages::COPY_DST | BufferUsages::MAP_READ);
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.queries, 0..2 * TIMED, &solved, 0);
        enc.copy_buffer_to_buffer(&solved, 0, &read, 0, size);
        self.queue.submit([enc.finish()]);
        let ticks: Vec<[u64; 2]> = bytemuck::pod_collect_to_vec(&self.bytes(&read));
        let ms = f64::from(self.queue.get_timestamp_period()) / 1e6;
        ticks.iter().map(|t| (t[1] - t[0]) as f64 * ms).collect()
    }
}

/// Runs one of `stills`, `clip`, `time`, `long` and `rates`, and saves what it makes in `folder`.
pub fn run<P: Pattern>(folder: &str, mode: &str, make: impl Fn(&Gpu) -> P) {
    std::fs::create_dir_all(folder).unwrap();
    let height = setting("HEIGHT", 1080.0) as u32;
    let size = [setting("WIDTH", (height * 16 / 9) as f32) as u32, height];
    let mut gpu = Gpu::new(size);
    let mut pattern = make(&gpu);
    let steady = setting("ENERGY", 1.0);
    let energy = |_: f64| steady;
    match mode {
        "stills" => stills(&gpu, &mut pattern, folder, &energy),
        "clip" => clip(&gpu, &mut pattern, folder),
        "time" => time(&mut gpu, &mut pattern, &energy),
        "long" => long(&gpu, &mut pattern, folder, &energy),
        "rates" => rates(&gpu, make, &energy),
        other => panic!("no mode {other}, only stills, clip, time, long and rates"),
    }
}

pub fn save(picture: &RgbaImage, path: &str) {
    picture.save(path).unwrap();
    println!("{path}");
}

/// Every four seconds at one energy. The last one also goes beside the photo in `PHOTO`.
fn stills(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str, energy: &dyn Fn(f64) -> f32) {
    let last = (60.0 * setting("UNTIL", 16.0)) as u32;
    for n in 1..=last {
        pattern.frame(gpu, f64::from(n) / 60.0, energy);
        if (n % 240 == 0 && n >= 480) || n == last {
            save(&gpu.image(), &format!("{folder}/still-{:02}.png", n / 60));
        }
    }
    if let Ok(photo) = std::env::var("PHOTO") {
        let photo = image::open(&photo).expect("a photo").to_rgba8();
        save(
            &beside(&photo, &gpu.image()),
            &format!("{folder}/beside.png"),
        );
    }
}

/// The photo on the left and the still on the right, as high as each other. Below them the three busiest
/// places of each, a quarter of that height and enlarged by the same amount.
fn beside(photo: &RgbaImage, still: &RgbaImage) -> RgbaImage {
    const HIGH: u32 = 1080;
    const PART: u32 = HIGH / 4;
    const LARGE: u32 = PART * 2;
    const GAP: u32 = 20;
    let [photo, still] = [photo, still].map(|picture| {
        let width = (picture.width() * HIGH / picture.height()).max(PART);
        imageops::resize(picture, width, HIGH, FilterType::Lanczos3)
    });
    let parts = 3 * LARGE + 2 * GAP;
    let left = photo.width().max(parts);
    let size = [left + GAP + still.width().max(parts), HIGH + GAP + LARGE];
    let mut sheet = RgbaImage::from_pixel(size[0], size[1], image::Rgba([90, 90, 90, 255]));
    for (picture, x) in [(&photo, 0), (&still, left + GAP)] {
        imageops::replace(&mut sheet, picture, x.into(), 0);
        for (i, [px, py]) in busiest(picture, PART).into_iter().enumerate() {
            let part = imageops::crop_imm(picture, px, py, PART, PART).to_image();
            let part = imageops::resize(&part, LARGE, LARGE, FilterType::CatmullRom);
            let x = x + i as u32 * (LARGE + GAP);
            imageops::replace(&mut sheet, &part, x.into(), (HIGH + GAP).into());
        }
    }
    sheet
}

/// Up to three squares with the most detail that don't overlap.
pub fn busiest(picture: &RgbaImage, side: u32) -> Vec<[u32; 2]> {
    let gray = imageops::grayscale(picture);
    let mut squares = Vec::new();
    for y in (0..=picture.height() - side).step_by(side as usize / 3) {
        for x in (0..=picture.width() - side).step_by(side as usize / 3) {
            let mut detail = 0u64;
            for py in (y..y + side - 3).step_by(3) {
                for px in (x..x + side - 3).step_by(3) {
                    let at = |x, y| gray.get_pixel(x, y)[0];
                    let here = at(px, py);
                    detail += u64::from(here.abs_diff(at(px + 3, py)));
                    detail += u64::from(here.abs_diff(at(px, py + 3)));
                }
            }
            squares.push((detail, [x, y]));
        }
    }
    squares.sort_by_key(|(detail, _)| std::cmp::Reverse(*detail));
    let mut chosen: Vec<[u32; 2]> = Vec::new();
    for (_, at) in squares {
        let apart = |other: &[u32; 2]| (0..2).any(|i| at[i].abs_diff(other[i]) >= side);
        if chosen.len() < 3 && chosen.iter().all(apart) {
            chosen.push(at);
        }
    }
    chosen
}

/// Ten seconds from quiet to full energy, a sheet with a frame of every second, and how much flashes.
fn clip(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str) {
    // Six seconds first, so that it starts in the middle of the quiet state.
    let energy = |t: f64| ease((t as f32 - 7.5) / 6.5);
    let [width, height] = gpu.size;
    let args = format!(
        "-v error -y -f rawvideo -pix_fmt rgba -s {width}x{height} -r 60 -i - -c:v libx264 -crf 15 -pix_fmt yuv420p -movflags +faststart"
    );
    let path = format!("{folder}/clip.mp4");
    let mut film = Command::new("ffmpeg")
        .args(args.split(' '))
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let small = [480, 480 * height / width];
    let mut sheet = RgbaImage::new(small[0] * 5, small[1] * 2);
    let mut bright = Vec::new();
    let last = (60.0 * setting("UNTIL", 16.0)) as u32;
    let every = (last.saturating_sub(360) / 10).max(1);
    for n in 1..=last {
        pattern.frame(gpu, f64::from(n) / 60.0, &energy);
        if n <= 360 {
            continue;
        }
        let picture = gpu.picture();
        film.stdin.as_mut().unwrap().write_all(&picture).unwrap();
        bright.push(brightness(&picture, gpu.size));
        if (n - 360).is_multiple_of(every) && n < 360 + 11 * every {
            let i = (n - 360) / every - 1;
            let picture = RgbaImage::from_raw(width, height, picture).unwrap();
            let picture = imageops::thumbnail(&picture, small[0], small[1]);
            let (x, y) = (i % 5 * small[0], i / 5 * small[1]);
            imageops::replace(&mut sheet, &picture, x.into(), y.into());
        }
    }
    drop(film.stdin.take());
    assert!(film.wait().unwrap().success(), "ffmpeg failed");
    println!("{path}");
    save(&sheet, &format!("{folder}/sheet.png"));
    report_flashes(&bright);
}

/// Without reading pictures back. Every frame waits for the graphics card.
fn time(gpu: &mut Gpu, pattern: &mut impl Pattern, energy: &dyn Fn(f64) -> f32) {
    let mut n = 0;
    let mut next = |gpu: &Gpu| {
        n += 1;
        pattern.frame(gpu, f64::from(n) / 60.0, energy);
    };
    for _ in 0..600 {
        next(gpu);
    }
    gpu.done();
    // Once as fast as it can, and once at 60 frames a second, as in the app.
    for paced in [false, true] {
        let (mut whole, mut work) = (Vec::new(), Vec::new());
        let begin = Instant::now();
        for i in 0..TIMED {
            while paced && begin.elapsed().as_secs_f64() * 60.0 < f64::from(i) {
                std::thread::sleep(Duration::from_micros(300));
            }
            gpu.timed = Some(i);
            let start = Instant::now();
            next(gpu);
            work.push(start.elapsed().as_secs_f64() * 1000.0);
            gpu.done();
            whole.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        gpu.timed = None;
        let how = if paced { "60 a second" } else { "flat out" };
        println!("{} x {}, {how}:", gpu.size[0], gpu.size[1]);
        let card = gpu.times();
        for (name, mut times) in [
            ("whole frame", whole),
            ("processor", work),
            ("graphics card", card),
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

/// 45 minutes of the pattern clock, as fast as it can. Then it puts the light out, if the pattern can.
fn long(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str, energy: &dyn Fn(f64) -> f32) {
    let report = |name: &str| {
        let picture = gpu.picture();
        let (pixels, _) = picture.as_chunks::<4>();
        let share = |test: &dyn Fn(&[u8; 4]) -> bool| {
            pixels.iter().filter(|p| test(p)).count() as f64 * 100.0 / pixels.len() as f64
        };
        println!(
            "{name}: {:.2}% of full white on average, {:.1}% of the picture is black (0, 0, 0), {:.2}% is near white",
            average(&brightness(&picture, gpu.size)) * 100.0,
            share(&|p| p[..3] == [0, 0, 0]),
            share(&|p| p[..3].iter().all(|v| *v > 235)),
        );
    };
    let last = (setting("MINUTES", 45.0) * 3600.0) as u32;
    for n in 1..=last {
        pattern.frame(gpu, f64::from(n) / 60.0, energy);
        if n % 600 == 0 {
            gpu.done();
        }
        if n == 900 || n % (last / 10).max(1) == 0 {
            report(&format!("{:5.1} min", f64::from(n) / 3600.0));
        }
    }
    save(&gpu.image(), &format!("{folder}/long-end.png"));
    if pattern.put_out() {
        for n in 1..=1200 {
            pattern.frame(gpu, f64::from(last + n) / 60.0, energy);
            if n % 300 == 0 {
                report(&format!("{} s after the light went out", n / 60));
            }
        }
    }
}

/// The same twelve seconds at other frame rates. A pattern that counts frames looks different here.
fn rates<P: Pattern>(gpu: &Gpu, make: impl Fn(&Gpu) -> P, energy: &dyn Fn(f64) -> f32) {
    let mut first = Vec::new();
    for rate in [60, 30, 24, 120, 12] {
        let mut pattern = make(gpu);
        for n in 1..=12 * rate {
            pattern.frame(gpu, f64::from(n) / f64::from(rate), energy);
        }
        let picture = gpu.picture();
        if first.is_empty() {
            first.clone_from(&picture);
        }
        let (mut most, mut sum) = (0, 0u64);
        for (a, b) in first.iter().zip(&picture) {
            let apart = a.abs_diff(*b);
            most = most.max(apart);
            sum += u64::from(apart);
        }
        println!(
            "{rate} frames a second: at most {most} of 255 away from 60, on average {:.4}",
            sum as f64 / picture.len() as f64
        );
    }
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
