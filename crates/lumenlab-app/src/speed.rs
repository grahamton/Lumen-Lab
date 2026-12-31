//! Times how long the graphics card takes to draw one 4K picture. Close Lumen Lab and plug the
//! computer in first, then run:
//!
//! cargo test --release -p lumenlab-app time_at_4k -- --ignored --nocapture

use std::time::Instant;

use lumenlab_core::{AppState, GeneratorType, SceneStateSnapshot, builtin_presets};
use lumenlab_gpu::{
    GpuBackendPreference, GpuEngine, GpuGeneratorType, GpuSourceFrame, GpuStageConfig,
    GpuSurfaceQuad,
};

use crate::bridge::build_export_frame;
use crate::clocks::GeneratorClocks;

const SIZE: [u32; 2] = [3840, 2160];
/// The longest a look may take, in ms. A frame lasts 16.7 ms at 60 a second, and has to leave room
/// for a second look and for the window.
const LIMIT_MS: f64 = 6.0;
/// How long to draw for one measurement, and how many of them to take the middle one of.
const RUN_MS: f64 = 120.0;
const RUNS: usize = 5;

const PATTERNS: [GeneratorType; 15] = [
    GeneratorType::Fibonacci,
    GeneratorType::Voronoi,
    GeneratorType::Grid,
    GeneratorType::Liquid,
    GeneratorType::Plasma,
    GeneratorType::Fractal,
    GeneratorType::Gates,
    GeneratorType::LightShow,
    GeneratorType::Ferrofluid,
    GeneratorType::FerroInk,
    GeneratorType::Filament,
    GeneratorType::IceDye,
    GeneratorType::Bark,
    GeneratorType::Poi,
    GeneratorType::Whip,
];

struct Bench {
    gpu: GpuEngine,
    /// Pictures drawn so far.
    drawn: u32,
}

impl Bench {
    /// Draws `frames` and gives the ms for each.
    fn run(&mut self, frames: &[Vec<GpuSourceFrame>], count: usize) -> f64 {
        let stage = GpuStageConfig::full_viewport(SIZE[0], SIZE[1]);
        let start = Instant::now();
        for i in 0..count {
            let mut sources = frames[i % frames.len()].clone();
            self.drawn += 1;
            for source in &mut sources {
                // Patterns that remember their last frame take the steps of one frame at 60 a second.
                if matches!(
                    source.visualizer.gen_type,
                    GpuGeneratorType::Ferrofluid
                        | GpuGeneratorType::FerroInk
                        | GpuGeneratorType::LightShow
                        | GpuGeneratorType::Filament
                        | GpuGeneratorType::IceDye
                        | GpuGeneratorType::Bark
                        | GpuGeneratorType::Poi
                        | GpuGeneratorType::Whip
                ) {
                    let secs = self.drawn as f32 / 60.0;
                    source.visualizer.gen_time = secs;
                    // And a hand pulls at them.
                    let turn = secs * 2.0;
                    source.visualizer.pointer =
                        Some([0.5 + 0.3 * turn.cos(), 0.5 + 0.3 * turn.sin()]);
                }
            }
            let surfaces: Vec<_> = sources
                .iter()
                .map(|source| GpuSurfaceQuad::full_stage(&source.source_key))
                .collect();
            self.gpu.render_sources(&sources, SIZE);
            self.gpu.composite_offscreen(&surfaces, &stage);
        }
        self.gpu.wait_idle();
        start.elapsed().as_secs_f64() * 1000.0 / count as f64
    }

    /// Ms for one picture of all `looks` together, while the music is loud.
    fn time(&mut self, looks: &[SceneStateSnapshot]) -> f64 {
        // A second of motion, as some moments are heavier than others.
        let frames: Vec<Vec<GpuSourceFrame>> = (0..12)
            .map(|i| {
                looks
                    .iter()
                    .enumerate()
                    .map(|(n, look)| {
                        let mut state = AppState::default();
                        state.audio.enabled = true;
                        state.load_snapshot(look, false);
                        let mut clocks = GeneratorClocks::default();
                        let secs = 20.0 + i as f32 / 12.0;
                        clocks.advance(&state, [i as f64 / 12.0; 4], secs, secs);
                        let (mut sources, ..) =
                            build_export_frame(&state, secs, &clocks.live.settled());
                        let mut source = sources.remove(0);
                        source.source_key = format!("look-{n}");
                        source
                    })
                    .collect()
            })
            .collect();
        // Builds the pipelines, wakes the graphics card up and lets a new picture finish growing.
        self.run(&frames, 48);
        let guess = self.run(&frames, 12);
        let count = ((RUN_MS / guess) as usize).clamp(12, 600);
        let mut times: Vec<f64> = (0..RUNS).map(|_| self.run(&frames, count)).collect();
        times.sort_by(f64::total_cmp);
        times[RUNS / 2]
    }
}

fn plain(pattern: GeneratorType) -> SceneStateSnapshot {
    let mut look = SceneStateSnapshot::default();
    look.symmetry.enabled = false;
    look.transforms.scale = 1.0;
    look.generator.generator_type = pattern;
    look.generator.param1 = 50.0;
    look.generator.param2 = 50.0;
    look
}

fn with(
    look: &SceneStateSnapshot,
    change: impl FnOnce(&mut SceneStateSnapshot),
) -> SceneStateSnapshot {
    let mut look = look.clone();
    change(&mut look);
    look
}

#[test]
#[ignore = "takes about a minute and needs the graphics card to itself"]
fn time_at_4k() {
    let mut bench = Bench {
        gpu: GpuEngine::new(GpuBackendPreference::Dx12).unwrap(),
        drawn: 0,
    };
    println!(
        "{}, {} x {}",
        bench.gpu.adapter_info().name,
        SIZE[0],
        SIZE[1]
    );
    let mut over = Vec::new();
    let mut check = |name: String, ms: f64| {
        if ms > LIMIT_MS {
            over.push(format!("{name}: {ms:.1} ms"));
        }
    };

    // `ONLY=Bark` times one pattern and its looks.
    let only = std::env::var("ONLY").ok();
    let wanted = |pattern: &GeneratorType| {
        only.as_ref()
            .is_none_or(|name| *name == format!("{pattern:?}"))
    };
    assert!(PATTERNS.iter().any(wanted), "no pattern {only:?}");

    println!("\nms for one picture of a pattern");
    println!("| Pattern | Plain | All at 100 | Color split | Edges | Glow |");
    println!("|---|---|---|---|---|---|");
    for pattern in PATTERNS.into_iter().filter(wanted) {
        let look = plain(pattern);
        let full = with(&look, |l| {
            (l.generator.param1, l.generator.param2) = (100.0, 100.0);
            l.generator.texture = 100.0;
            l.generator.spikes = 100.0;
            l.generator.center = 100.0;
            l.generator.shine = 100.0;
            l.generator.orbit = 100.0;
        });
        let times = [
            look.clone(),
            full,
            with(&look, |l| l.effects.chromatic_aberration = 1.0),
            // Mirrors have folds, where Edges draws the pattern again.
            with(&look, |l| {
                l.effects.edge_detect = 100.0;
                l.symmetry.enabled = true;
                l.symmetry.slices = 12;
            }),
            with(&look, |l| l.effects.bloom = 1.0),
        ]
        .map(|look| bench.time(&[look]));
        let cells = times.map(|ms| format!("{ms:.2}")).join(" | ");
        println!("| {pattern:?} | {cells} |");
        check(
            format!("{pattern:?}"),
            times.into_iter().fold(0.0, f64::max),
        );
    }

    println!("\nms for one picture of a ready-made look");
    println!("| Look | Pattern | Time |");
    println!("|---|---|---|");
    let mut looks: Vec<(f64, SceneStateSnapshot)> = Vec::new();
    for preset in builtin_presets() {
        if !wanted(&preset.state.generator.generator_type) {
            continue;
        }
        let ms = bench.time(std::slice::from_ref(&preset.state));
        let pattern = preset.state.generator.generator_type;
        println!("| {} | {pattern:?} | {ms:.2} |", preset.name);
        check(preset.name.to_string(), ms);
        looks.push((ms, preset.state));
    }

    looks.sort_by(|a, b| b.0.total_cmp(&a.0));
    let heaviest: Vec<_> = looks.into_iter().take(2).map(|(_, look)| look).collect();
    println!(
        "\nThe two heaviest looks at once: {:.2} ms",
        bench.time(&heaviest)
    );
    println!("Over the limit of {LIMIT_MS} ms: {over:?}");
}
