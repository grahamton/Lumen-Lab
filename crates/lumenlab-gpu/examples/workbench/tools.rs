//! What every prototype of a pattern needs: stills, a photo beside them, a clip with sound, its faders,
//! flashes, speed and a long run. It brings its own shader and drawing steps as a `Pattern`, and calls
//! `run`.
#[path = "music.rs"]
pub mod music;

use lumenlab_gpu::flashes::{FlashCounter, average, brightness, brightness_in_squares};
use music::{BEGIN, Heard, Music};
use std::{
    cell::RefCell,
    collections::HashMap,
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
    /// the first and `gpu.end` after the last drawing step of a frame. `music` is what it hears at any
    /// second of its clock: kick, bass, mids and highs, 0 to 1.
    fn frame(&mut self, gpu: &Gpu, until: f64, music: &dyn Fn(f64) -> Heard);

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

thread_local! {
    /// Settings that `faders` changes for a while.
    static CHANGED: RefCell<HashMap<String, f32>> = RefCell::default();
}

/// A number to try out, from the environment.
pub fn setting(name: &str, default: f32) -> f32 {
    if let Some(changed) = CHANGED.with_borrow(|changed| changed.get(name).copied()) {
        return changed;
    }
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
        let mut picture = Vec::with_capacity((self.size[0] * self.size[1] * 4) as usize);
        for line in self.bytes(&self.read).chunks(row as usize) {
            picture.extend_from_slice(&line[..self.size[0] as usize * 4]);
        }
        picture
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

/// A fader for the sheet that `faders` makes: its setting, and what it is called in the app.
pub type Fader = (String, String);

/// Runs one of the modes at the top of `main.rs`, and saves what it makes in `folder`.
pub fn run<P: Pattern>(folder: &str, mode: &str, own: &[Fader], make: impl Fn(&Gpu) -> P) {
    std::fs::create_dir_all(folder).unwrap();
    let height = setting("HEIGHT", 1080.0) as u32;
    let size = [setting("WIDTH", (height * 16 / 9) as f32) as u32, height];
    let chosen = match mode {
        "clip" => Music::chosen(folder, "rise"),
        "flashes" => Music::chosen(folder, "mix"),
        _ => Music::chosen(folder, "steady"),
    };
    let mut gpu = Gpu::new(size);
    let music = |t: f64| chosen.at(t);
    match mode {
        "stills" => stills(&gpu, &mut make(&gpu), folder, &music),
        "clip" => clip(&gpu, &mut make(&gpu), folder, &chosen),
        "faders" => faders(&gpu, make, folder, own, &music),
        "flashes" => flashes(&gpu, make, folder, chosen.clone()),
        "time" => {
            let mut pattern = make(&gpu);
            time(&mut gpu, &mut pattern, &music);
        }
        "long" => long(&gpu, &mut make(&gpu), folder, &music),
        "rates" => rates(&gpu, make, &music),
        other => panic!("no mode {other}, see the top of main.rs"),
    }
}

pub fn save(picture: &RgbaImage, path: &str) {
    picture.save(path).unwrap();
    println!("{path}");
}

/// Every four seconds. The last one also goes beside the photo in `PHOTO`.
fn stills(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str, music: &dyn Fn(f64) -> Heard) {
    let last = (60.0 * setting("UNTIL", 16.0)) as u32;
    for n in 1..=last {
        pattern.frame(gpu, f64::from(n) / 60.0, music);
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

/// A video with the sound that the pattern hears, a sheet of ten frames, and how much moves and flashes.
fn clip(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str, music: &Music) {
    let [width, height] = gpu.size;
    let frames = (music.seconds() * 60.0) as u32;
    let sound = music.sound(folder, f64::from(frames) / 60.0);
    let path = format!("{folder}/clip.mp4");
    let mut film = Command::new("ffmpeg")
        .args("-v error -y -f rawvideo -pix_fmt rgba".split(' '))
        .args(["-s", &format!("{width}x{height}"), "-r", "60", "-i", "-"])
        .args(sound)
        .args("-c:v libx264 -crf 15 -pix_fmt yuv420p -c:a aac -b:a 192k".split(' '))
        .args(["-movflags", "+faststart"])
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    let small = [480, 480 * height / width];
    let mut sheet = RgbaImage::new(small[0] * 5, small[1] * 2);
    let mut flashing = Flashing::default();
    let mut moving = Moving::default();
    let every = (frames / 10).max(1);
    // It is there already when the music begins.
    pattern.frame(gpu, BEGIN, &|t| music.at(t));
    for n in 1..=frames {
        let now = BEGIN + f64::from(n) / 60.0;
        pattern.frame(gpu, now, &|t| music.at(t));
        let picture = gpu.picture();
        film.stdin.as_mut().unwrap().write_all(&picture).unwrap();
        let squares = flashing.look(&picture, gpu.size);
        moving.look(squares, music.at(now)[0]);
        if n.is_multiple_of(every) && n <= 10 * every {
            let i = n / every - 1;
            let picture = RgbaImage::from_raw(width, height, picture).unwrap();
            let picture = imageops::thumbnail(&picture, small[0], small[1]);
            let (x, y) = (i % 5 * small[0], i / 5 * small[1]);
            imageops::replace(&mut sheet, &picture, x.into(), y.into());
        }
    }
    drop(film.stdin.take());
    assert!(film.wait().unwrap().success(), "ffmpeg failed");
    music.clean_up(folder);
    println!("{path}");
    save(&sheet, &format!("{folder}/sheet.png"));
    moving.report();
    flashing.report("this clip");
}

/// How much the picture changes from frame to frame, in parts of 1000 of full white.
#[derive(Default)]
struct Moving {
    before: Vec<f64>,
    changes: Vec<f64>,
    kicks: Vec<f32>,
}

impl Moving {
    fn look(&mut self, places: Vec<f64>, kick: f32) {
        let apart = (places.iter().zip(&self.before)).map(|(a, b)| (a - b).abs());
        if !self.before.is_empty() {
            let change = apart.sum::<f64>() * 1000.0 / places.len() as f64;
            self.changes.push(change);
            self.kicks.push(kick);
        }
        self.before = places;
    }

    fn report(&self) {
        // Frames in a tenth of a second.
        const SOON: usize = 6;
        let quarter = (self.changes.len() / 4).max(1);
        let last = self.changes.len() - quarter;
        println!(
            "movement: {:.2} in the first quarter, {:.2} in the last. Near 0 at the end means that it came to a stop",
            average(&self.changes[..quarter]),
            average(&self.changes[last..])
        );
        // A beat is a frame where the kick jumps up.
        let (mut after, mut before) = (Vec::new(), Vec::new());
        for n in SOON..self.changes.len().saturating_sub(SOON) {
            if self.kicks[n] - self.kicks[n - 1] > 0.3 {
                after.push(average(&self.changes[n..n + SOON]));
                before.push(average(&self.changes[n - SOON..n]));
            }
        }
        if !after.is_empty() {
            println!(
                "{} beats: {:.1} times as much movement in the tenth of a second after a beat as before it",
                after.len(),
                average(&after) / average(&before).max(1e-6)
            );
        }
    }
}

/// Counts flashes in whole pictures, in small and in larger squares.
#[derive(Default)]
struct Flashing {
    frames: u32,
    size: [u32; 2],
    counters: [FlashCounter; 2],
}

impl Flashing {
    const SIDES: [u32; 2] = [8, 20];
    const PART: u32 = 4;

    /// Returns how bright the larger squares are.
    fn look(&mut self, picture: &[u8], size: [u32; 2]) -> Vec<f64> {
        self.size = size;
        self.frames += 1;
        // Every pixel is only looked at once, in squares that both sizes are made of.
        let across = (size[0] / Self::PART) as usize;
        let parts = brightness_in_squares(picture, size, Self::PART);
        let squares =
            Self::SIDES.map(|side| together(&parts, across, (side / Self::PART) as usize));
        for (counter, squares) in self.counters.iter_mut().zip(&squares) {
            counter.look(squares);
        }
        let [_, large] = squares;
        large
    }

    fn report(&self, what: &str) {
        let [small, large] = self.counters.each_ref().map(FlashCounter::found);
        let verdict = if small.often.max(large.often) > 25.0 {
            "TOO MUCH, the limit is 25%"
        } else {
            "the limit is 25%"
        };
        println!(
            "flashes in {what}, {:.1} seconds at {} x {}: more than 3 in a second in at most {:.3}% of the picture in squares of {} pixels, {:.3}% in squares of {} ({verdict}). The whole picture changes by at most {:.2} points of full white in one frame",
            f64::from(self.frames) / 60.0,
            self.size[0],
            self.size[1],
            small.often,
            Self::SIDES[0],
            large.often,
            Self::SIDES[1],
            large.jump
        );
    }
}

/// The average of every `many` x `many` squares. What is left over at the right and below is left out.
fn together(parts: &[f64], across: usize, many: usize) -> Vec<f64> {
    (parts.chunks_exact(across * many))
        .flat_map(|rows| {
            (0..across / many).map(move |x| {
                let row = |y: usize| &rows[y * across + x * many..][..many];
                (0..many).flat_map(row).sum::<f64>() / (many * many) as f64
            })
        })
        .collect()
}

/// Counts flashes with the chosen music, or all pretend instruments, then with the worst that music can do
/// and with none. Saves no video, so that nobody has to look at it.
fn flashes<P: Pattern>(gpu: &Gpu, make: impl Fn(&Gpu) -> P, folder: &str, chosen: Music) {
    let secs = chosen.seconds();
    for (what, music, secs) in [
        ("the music", chosen, secs),
        ("a strobe", Music::named("strobe", folder), 10.0),
        ("silence", Music::named("silence", folder), 10.0),
    ] {
        let mut pattern = make(gpu);
        let mut flashing = Flashing::default();
        pattern.frame(gpu, BEGIN, &|t| music.at(t));
        for n in 1..=(secs * 60.0) as u32 {
            pattern.frame(gpu, BEGIN + f64::from(n) / 60.0, &|t| music.at(t));
            flashing.look(&gpu.picture(), gpu.size);
        }
        flashing.report(what);
    }
}

/// One row for each fader: at 0, 50 and 100, while all others stay where they are. `ONLY=FADER1` makes
/// one row.
fn faders<P: Pattern>(
    gpu: &Gpu,
    make: impl Fn(&Gpu) -> P,
    folder: &str,
    own: &[Fader],
    music: &dyn Fn(f64) -> Heard,
) {
    let shared = [
        ("COMPLEXITY", "Complexity"),
        ("DETAIL", "Detail"),
        ("SPEED", "Pattern speed"),
    ]
    .map(|(name, called)| (name.to_string(), called.to_string()));
    // A file can have its own name for Detail.
    let shared = shared
        .into_iter()
        .filter(|(name, _)| own.iter().all(|(other, _)| other != name));
    let only = std::env::var("ONLY").ok();
    let rows: Vec<Fader> = (shared.chain(own.iter().cloned()))
        .filter(|(name, _)| only.as_ref().is_none_or(|only| only == name))
        .collect();
    assert!(
        !rows.is_empty(),
        "ONLY has to be COMPLEXITY, DETAIL, SPEED or FADER1 and on"
    );
    let until = f64::from(setting("UNTIL", 16.0));
    let mut pictures = Vec::new();
    for (name, called) in &rows {
        for value in [0.0, 50.0, 100.0] {
            CHANGED.with_borrow_mut(|changed| changed.insert(name.clone(), value));
            // The pattern clock runs at this speed, and the music goes on at its own.
            let speed = f64::from(setting("SPEED", 50.0)) / 50.0;
            let heard = |t: f64| music(if speed > 0.0 { t / speed } else { until });
            make(gpu).frame(gpu, until * speed, &heard);
            pictures.push((format!("{called} {value}"), gpu.image()));
            CHANGED.with_borrow_mut(HashMap::clear);
        }
    }
    save_sheet(&pictures, 3, &format!("{folder}/faders.png"));
}

/// Pictures side by side, each with its name above it.
pub fn save_sheet(pictures: &[(String, RgbaImage)], across: u32, path: &str) {
    const WIDE: u32 = 640;
    const TITLE: u32 = 36;
    let high = WIDE * pictures[0].1.height() / pictures[0].1.width();
    let down = (pictures.len() as u32).div_ceil(across);
    let gray = image::Rgba([40, 40, 40, 255]);
    let mut sheet = RgbaImage::from_pixel(WIDE * across, (high + TITLE) * down, gray);
    let mut titles = Vec::new();
    for (i, (name, picture)) in pictures.iter().enumerate() {
        let (x, y) = (i as u32 % across * WIDE, i as u32 / across * (high + TITLE));
        let picture = imageops::resize(picture, WIDE, high, FilterType::Triangle);
        imageops::replace(&mut sheet, &picture, x.into(), (y + TITLE).into());
        // Nothing that ffmpeg would take for a part of the command.
        let name: String = name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ')
            .collect();
        titles.push(format!(
            "drawtext=fontfile='C\\:/Windows/Fonts/arial.ttf':text='{name}':x={}:y={}:fontsize=22:fontcolor=white",
            x + 10,
            y + 8
        ));
    }
    save(&sheet, path);
    // Without ffmpeg the names are only missing in the picture.
    let named = format!("{path}.named.png");
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i", path, "-vf", &titles.join(",")])
        .args(["-frames:v", "1", "-update", "1", &named])
        .stdin(Stdio::null())
        .status();
    if status.is_ok_and(|status| status.success()) {
        std::fs::rename(&named, path).unwrap();
    } else {
        let names: Vec<_> = pictures.iter().map(|(name, _)| name.as_str()).collect();
        println!("from left to right and down: {}", names.join(", "));
    }
}

/// Without reading pictures back. Every frame waits for the graphics card.
fn time(gpu: &mut Gpu, pattern: &mut impl Pattern, music: &dyn Fn(f64) -> Heard) {
    let mut n = 0;
    let mut next = |gpu: &Gpu| {
        n += 1;
        pattern.frame(gpu, f64::from(n) / 60.0, music);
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
fn long(gpu: &Gpu, pattern: &mut impl Pattern, folder: &str, music: &dyn Fn(f64) -> Heard) {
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
        pattern.frame(gpu, f64::from(n) / 60.0, music);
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
            pattern.frame(gpu, f64::from(last + n) / 60.0, music);
            if n % 300 == 0 {
                report(&format!("{} s after the light went out", n / 60));
            }
        }
    }
}

/// The same twelve seconds at other frame rates. A pattern that counts frames looks different here.
fn rates<P: Pattern>(gpu: &Gpu, make: impl Fn(&Gpu) -> P, music: &dyn Fn(f64) -> Heard) {
    let mut first = Vec::new();
    for rate in [60, 30, 24, 120, 12] {
        let mut pattern = make(gpu);
        for n in 1..=12 * rate {
            pattern.frame(gpu, f64::from(n) / f64::from(rate), music);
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
