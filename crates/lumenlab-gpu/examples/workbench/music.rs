//! What a prototype hears, and the sound that goes with it in a clip: pretend instruments, or a song.
use std::{
    f64::consts::TAU,
    path::{Path, PathBuf, absolute},
    process::{Command, Stdio},
};

use super::setting;

/// How loud the kick, bass, mids and highs are, 0 to 1. The bass has the kick in it, as in the app.
pub type Heard = [f32; 4];

/// The music starts at this second of the pattern clock, and so does a clip.
pub const BEGIN: f64 = 6.0;
/// Of the sound.
const RATE: u32 = 48_000;
const BEATS_PER_BAR: f64 = 4.0;

#[derive(Clone)]
enum Kind {
    /// The same all the time, for pictures that are compared.
    Steady,
    /// From quiet to full energy, to judge movement.
    Rise,
    Drum,
    Chord,
    Hat,
    /// The three above together.
    Mix,
    /// One bass note and one chord that don't stop.
    Hold,
    /// All on and off ten times a second, the worst that can happen. Never shown to anybody.
    Strobe,
    Silence,
    Song {
        file: PathBuf,
        levels: Vec<Heard>,
    },
}

#[derive(Clone)]
pub struct Music {
    kind: Kind,
    /// How much of each part the pattern gets. Pretend instruments sound the same, a song plays whole.
    gain: Heard,
    beats_per_sec: f64,
}

impl Music {
    /// What `MUSIC` says: the name of an instrument or a file with a song. `otherwise` if it is not set.
    pub fn chosen(folder: &str, otherwise: &str) -> Self {
        let name = std::env::var("MUSIC").unwrap_or_else(|_| otherwise.into());
        Self::named(&name, folder)
    }

    pub fn named(name: &str, folder: &str) -> Self {
        let energy = setting("ENERGY", 1.0);
        Self {
            kind: match name {
                "steady" => Kind::Steady,
                "rise" => Kind::Rise,
                "drum" => Kind::Drum,
                "chord" => Kind::Chord,
                "hat" => Kind::Hat,
                "mix" => Kind::Mix,
                "hold" => Kind::Hold,
                "strobe" => Kind::Strobe,
                "silence" => Kind::Silence,
                file if Path::new(file).is_file() => Kind::Song {
                    file: file.into(),
                    levels: listen(file, folder),
                },
                other => panic!(
                    "MUSIC is {other}, but it has to be drum, chord, hat, mix, hold, silence or a file with a song"
                ),
            },
            gain: ["KICK", "BASS", "MIDS", "HIGHS"].map(|band| energy * setting(band, 1.0)),
            beats_per_sec: f64::from(setting("BPM", 120.0)) / 60.0,
        }
    }

    /// How many seconds of it a clip needs to show what it does.
    pub fn seconds(&self) -> f64 {
        let wanted = f64::from(setting("LENGTH", 0.0));
        let usual = match &self.kind {
            Kind::Hold => 30.0,
            Kind::Song { levels, .. } => (levels.len() as f64 / 60.0).min(20.0),
            _ => 10.0,
        };
        match &self.kind {
            Kind::Song { levels, .. } if wanted > 0.0 => wanted.min(levels.len() as f64 / 60.0),
            _ if wanted > 0.0 => wanted,
            _ => usual,
        }
    }

    /// At this second of the pattern clock.
    pub fn at(&self, t: f64) -> Heard {
        let since = t - BEGIN;
        // A little more, as 1/60 is not exact.
        let frame = (since * 60.0 + 1e-6).floor();
        let heard = match &self.kind {
            Kind::Steady => [1.0; 4],
            Kind::Rise => [super::ease((since as f32 - 1.5) / 6.5); 4],
            _ if since < 0.0 => [0.0; 4],
            Kind::Silence => [0.0; 4],
            Kind::Strobe => [f32::from((frame as i64 + 1) % 6 < 3); 4],
            Kind::Song { levels, .. } => levels[frame as usize % levels.len()],
            Kind::Hold => {
                let note = (since / 0.15).min(1.0) as f32;
                [self.drum_once(since), note, note, 0.0]
            }
            Kind::Drum => [self.drum(since), self.drum(since), 0.0, 0.0],
            Kind::Chord => [0.0, 0.0, self.chord(since), 0.0],
            Kind::Hat => [0.0, 0.0, 0.0, self.hat(since)],
            Kind::Mix => {
                let drum = self.drum(since);
                [drum, drum, self.chord(since), self.hat(since)]
            }
        };
        [0, 1, 2, 3].map(|i| heard[i] * self.gain[i])
    }

    /// On every beat.
    fn drum(&self, since: f64) -> f32 {
        self.drum_once((since * self.beats_per_sec).fract() / self.beats_per_sec)
    }

    fn drum_once(&self, since: f64) -> f32 {
        (-4.5 * since * self.beats_per_sec).exp() as f32
    }

    /// Once in four beats. It swells and dies away.
    fn chord(&self, since: f64) -> f32 {
        let bar = (since * self.beats_per_sec / BEATS_PER_BAR).fract() as f32;
        (bar / 0.12).min(1.0) * (1.0 - ((bar - 0.45) / 0.25).clamp(0.0, 1.0))
    }

    /// Twice in a beat.
    fn hat(&self, since: f64) -> f32 {
        (-6.0 * (since * self.beats_per_sec * 2.0).fract()).exp() as f32
    }

    /// What to give ffmpeg for the sound of a clip. Made from the same levels as the picture.
    pub fn sound(&self, folder: &str, secs: f64) -> Vec<String> {
        let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        let path = match &self.kind {
            Kind::Steady | Kind::Rise | Kind::Strobe | Kind::Silence => return Vec::new(),
            Kind::Song { file, .. } => {
                if self.gain.iter().any(|gain| *gain != self.gain[0]) {
                    println!(
                        "The clip plays the whole song, but the pattern hears only a part of it."
                    );
                }
                let mut args = words(&format!("-ss {} -t {secs} -i", setting("START", 0.0)));
                args.push(file.to_string_lossy().into());
                return args;
            }
            _ => format!("{folder}/sound.pcm"),
        };
        let mut noise = 1u32;
        let samples: Vec<u8> = (0..(secs * f64::from(RATE)) as u64)
            .map(|n| {
                let since = n as f64 / f64::from(RATE);
                let [kick, bass, mids, highs] = self.at(BEGIN + since).map(f64::from);
                let tone = |pitch: f64| (TAU * pitch * since).sin();
                let hit = match self.kind {
                    Kind::Hold => since,
                    _ => (since * self.beats_per_sec).fract() / self.beats_per_sec,
                };
                // A kick begins high and falls to 50 a second.
                let drum = kick * (TAU * (50.0 * hit + 3.0 * (1.0 - (-35.0 * hit).exp()))).sin();
                let low = match self.kind {
                    Kind::Hold => bass * (tone(55.0) + 0.4 * tone(110.0)),
                    _ => 0.0,
                };
                let chord = mids * (tone(220.0) + tone(277.18) + tone(329.63) + 0.5 * tone(440.0));
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = highs * (f64::from(noise) / f64::from(u32::MAX) * 2.0 - 1.0);
                let sum = 0.55 * drum + 0.25 * low + 0.08 * chord + 0.12 * hiss;
                // No click where a hit begins.
                let soft = (since * 400.0).min(1.0);
                ((sum * soft).clamp(-1.0, 1.0) * 32_000.0) as i16
            })
            .flat_map(i16::to_le_bytes)
            .collect();
        std::fs::write(&path, samples).unwrap();
        let mut args = words(&format!("-f s16le -ar {RATE} -ac 1 -i"));
        args.push(path);
        args
    }

    /// Removes what `sound` has written.
    pub fn clean_up(&self, folder: &str) {
        let _ = std::fs::remove_file(format!("{folder}/sound.pcm"));
    }
}

/// How loud the parts of a song are, 60 times a second from `START` on. The app itself listens to it,
/// so this is what the pattern will get there.
fn listen(song: &str, folder: &str) -> Vec<Heard> {
    let whole = |name: &str| absolute(format!("{folder}/{name}")).unwrap();
    let (raw, levels) = (whole("song.f32"), whole("levels.txt"));
    std::fs::create_dir_all(folder).unwrap();
    let start = setting("START", 0.0).to_string();
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-ss", &start, "-i", song])
        .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "f32le"])
        .arg(&raw)
        .stdin(Stdio::null())
        .status()
        .expect("ffmpeg");
    assert!(status.success(), "ffmpeg can't read {song}");
    println!("The app listens to the song. If it has to be built first, that takes minutes.");
    let cargo = std::env::var_os("CARGO").unwrap_or("cargo".into());
    let status = Command::new(cargo)
        .args(["run", "-q", "--release", "-p", "lumenlab-app", "--"])
        .arg("--song-levels")
        .args([&raw, &levels])
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
        .stdin(Stdio::null())
        .status()
        .expect("cargo");
    let _ = std::fs::remove_file(&raw);
    assert!(status.success(), "the app could not listen to {song}");
    let lines = std::fs::read_to_string(&levels).expect("the levels");
    let levels: Vec<Heard> = lines
        .lines()
        .map(|line| {
            let mut all = line.split(' ').map(|v| v.parse().expect("a number"));
            [0; 4].map(|_| all.next().expect("four numbers"))
        })
        .collect();
    assert!(!levels.is_empty(), "nothing of {song} is left after START");
    levels
}
