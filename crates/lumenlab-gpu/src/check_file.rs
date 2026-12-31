//! Tries out a pattern from a file before the app shows it. Call it in a process of its own that can be
//! ended, as nothing in here can stop a shader that never finishes.
//!
//! The processor draws it first. When a shader does not finish on the graphics card, Windows restarts
//! the card after two seconds, and then every program that uses it loses its picture, also the app
//! that is on the wall. On the processor only this process hangs.

use std::time::Instant;

use crate::context::GpuEngine;
use crate::flashes;
use crate::types::{
    GpuBackendPreference, GpuGeneratorType, GpuPatternMemory, GpuSourceFrame, GpuStageConfig,
    GpuSurfaceQuad, GpuVisualizerParams,
};

/// The only pattern of that process.
const ID: u64 = 1;
/// What each part draws on the graphics card: its name, how high the pictures are, and how many
/// milliseconds one may take. A picture of the next part, and one in 4K after the last, then stays
/// below the two seconds after which Windows stops the card.
const PARTS: [(&str, u32, f64); 3] = [
    ("small", TINY, 100.0),
    ("middle", 270, 80.0),
    ("large", 1080, 200.0),
];
const TINY: u32 = 90;
/// The same for a tiny picture that the processor draws. A graphics card is far more than 20 times as
/// fast, so what passes is far below its two seconds.
const MOST_PROCESSOR_MILLIS: f64 = 4000.0;
/// How high the pictures are that are looked at for flashes, and for how many seconds.
const CLIP: (u32, u32) = (180, 5);

/// How a pattern did that works.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FileReport {
    /// Milliseconds of its slowest picture in 1080p.
    pub slowest: f64,
    /// How much of the picture flashes more than 3 times in a second, in parts of 100.
    pub flashes: f64,
    /// Whether nothing was ever to be seen.
    pub is_black: bool,
}

/// A loud song at 120 beats a minute: kick, lows, mids and highs.
fn song(secs: f32) -> [f32; 4] {
    let hit = |every: f32, fade: f32| (-(secs % every) * fade).exp();
    let kick = hit(0.5, 9.0);
    [
        kick,
        kick.max(0.7 * hit(1.0, 3.0)),
        0.5 + 0.5 * (secs * 1.3).sin(),
        hit(0.25, 16.0),
    ]
}

/// The pattern a number of frames after the start, with Complexity and all its other faders.
fn frame_of(frame: u32, [complexity, fader]: [f32; 2], music: [f32; 4]) -> GpuSourceFrame {
    let secs = frame as f32 / 60.0;
    GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::File,
            gen_file: ID,
            gen_time: secs,
            time: secs,
            gen_param1: complexity,
            gen_param2: fader,
            gen_faders: [fader; 16],
            music,
            ..Default::default()
        },
        post_fx: Default::default(),
        media_key: None,
    }
}

/// Draws the pattern with everything at its ends and in the middle, as a loop can go by a fader or by
/// the music. Returns the milliseconds of the slowest setting, and fails if one takes more than `most`.
/// Each setting counts with the fastest of its `tries`, as other programs can hold up the graphics card.
fn try_all_settings(
    engine: &mut GpuEngine,
    height: u32,
    most: f64,
    tries: u32,
) -> Result<f64, String> {
    engine.growth.files.heights = [height; 2];
    engine.forget_growth();
    let (mut slowest, mut frame) = (0.0_f64, 0);
    for complexity in [50.0, 0.0, 100.0] {
        for fader in [50.0, 0.0, 100.0] {
            for loud in [0.0, 1.0] {
                let mut millis = f64::INFINITY;
                for _ in 0..tries {
                    frame += 1;
                    // The first picture has all the steps of a new memory in it.
                    let is_first = !engine.growth.files.is_grown("live", ID);
                    let source = frame_of(frame, [complexity, fader], [loud; 4]);
                    let start = Instant::now();
                    engine.render_headless_frame(&source, [64, 36])?;
                    if !is_first {
                        millis = millis.min(start.elapsed().as_secs_f64() * 1000.0);
                    }
                }
                if millis.is_infinite() {
                    continue;
                }
                slowest = slowest.max(millis);
                if millis > most {
                    return Err(format!(
                        "The pattern is too slow. A picture {height} pixels high takes {millis:.0} \
                         milliseconds, and {most:.0} is the most"
                    ));
                }
            }
        }
    }
    Ok(slowest)
}

/// Draws tiny pictures without the graphics card. Where that is not possible, only the card can tell.
fn try_on_processor(
    source: &str,
    memory: Option<GpuPatternMemory>,
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let mut engine = match GpuEngine::on_processor() {
        Ok(engine) => engine,
        Err(err) => {
            log::warn!("A pattern can't be tried on the processor: {err}");
            return Ok(());
        }
    };
    // A smaller memory does the same work for each cell.
    let memory = memory.map(|memory| GpuPatternMemory {
        cells: memory.cells.min(TINY / 2),
        settle: memory.settle.min(4),
        ..memory
    });
    engine.set_file_pattern(ID, source, memory);
    if let Some(problem) = engine.growth.files.problem(&engine.device, ID) {
        return Err(problem);
    }
    log("processor");
    let slowest = try_all_settings(&mut engine, TINY, MOST_PROCESSOR_MILLIS, 1)?;
    log::info!("On the processor a tiny picture takes {slowest:.1} ms");
    Ok(())
}

/// Whether the pattern works at all settings, and how it does. What is wrong with it comes back in
/// plain words. `log` gets each part before it begins, for whoever has to end this process.
pub fn check_file_pattern(
    backend: GpuBackendPreference,
    source: &str,
    memory: Option<GpuPatternMemory>,
    log: &mut dyn FnMut(&str),
) -> Result<FileReport, String> {
    try_on_processor(source, memory, log)?;

    log("start");
    let mut engine = GpuEngine::new(backend).map_err(|err| err.to_string())?;
    engine.set_file_pattern(ID, source, memory);
    if let Some(problem) = engine.growth.files.problem(&engine.device, ID) {
        return Err(problem);
    }

    let mut slowest = 0.0;
    for (name, height, most) in PARTS {
        log(name);
        slowest = try_all_settings(&mut engine, height, most, 3)?;
    }

    log("clip");
    let (height, secs) = CLIP;
    let size = [height * 16 / 9, height];
    engine.growth.files.heights = [height; 2];
    engine.forget_growth();
    let mut bright = Vec::new();
    for frame in 1..=secs * 60 {
        let music = song(frame as f32 / 60.0);
        let picture = engine.render_headless_frame(&frame_of(frame, [50.0; 2], music), size)?;
        bright.push(flashes::brightness(&picture, size));
    }
    let brightest = bright.iter().flatten().copied().fold(0.0, f64::max);
    Ok(FileReport {
        slowest,
        flashes: flashes::measure(&bright).often,
        is_black: brightest < 0.002,
    })
}

impl GpuEngine {
    fn render_headless_frame(
        &mut self,
        source: &GpuSourceFrame,
        size: [u32; 2],
    ) -> Result<Vec<u8>, String> {
        self.render_headless_rgba8(
            std::slice::from_ref(source),
            size,
            &[GpuSurfaceQuad::full_stage(&source.source_key)],
            &GpuStageConfig::full_viewport(size[0], size[1]),
        )
        .map_err(|err| format!("The graphics card gave up: {err}"))
    }
}
