//! Motion clocks of the generators, and the glides of their looks. Each look runs at its own
//! speed, or stands still, whatever the main visual does.

use std::collections::HashMap;

use crate::glide::Glide;
use lumenlab_core::{
    AppState, GeneratorState, GeneratorType, SurfaceSourceMode,
    collect_projection_source_definitions,
};

/// Where the motion of a pattern is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PatternClock {
    /// Seconds, faster or slower by Pattern Speed.
    pub time: f32,
    /// How far the pattern moved where a setting sets the pace. It is added up, so that changing
    /// the setting changes the pace from now on and does not move the picture.
    pub travel: f32,
}

#[derive(Debug, Default, Clone)]
pub struct GeneratorClocks {
    /// Clock of the main visual.
    pub live: PatternClock,
    live_glide: Glide,
    /// Clocks and glides of the looks on mapped shapes, by source key.
    by_source: HashMap<String, (PatternClock, Glide)>,
}

impl GeneratorClocks {
    /// Clock to draw the source `key` at.
    pub fn get(&self, key: &str) -> PatternClock {
        self.by_source
            .get(key)
            .map_or(self.live, |(clock, _)| *clock)
    }

    /// Glide of the main visual.
    pub fn live_glide(&self) -> &Glide {
        &self.live_glide
    }

    /// Glide of the source `key` on a mapped shape.
    pub fn glide(&self, key: &str) -> Option<&Glide> {
        self.by_source.get(key).map(|(_, glide)| glide)
    }

    /// The same moment with every glide finished, for a still picture of the chosen values.
    pub fn settled(&self) -> Self {
        let mut settled = self.clone();
        settled.live_glide = Glide::default();
        for (_, glide) in settled.by_source.values_mut() {
            *glide = Glide::default();
        }
        settled
    }

    /// Patterns move by `pattern_secs`, which is 0 while frozen. Controls still glide then.
    pub fn advance(&mut self, state: &AppState, pattern_secs: f32, dt_secs: f32) {
        let in_sequence =
            state.animation.is_playing && !state.ui.global_pause && state.snapshots.len() > 1;
        let before = self.live;
        let scene = state.effective_authored_scene_state();
        self.live.step(&scene.generator, pattern_secs);
        self.live_glide.advance(&scene, in_sequence, dt_secs);

        let surfaces = &state.projection.surfaces;
        let has_looks = surfaces
            .iter()
            .any(|s| s.source_mode != SurfaceSourceMode::Live);
        if !state.projection.enabled || !has_looks {
            self.by_source.clear();
            return;
        }
        let mut clocks = HashMap::new();
        for def in collect_projection_source_definitions(surfaces, &state.source_context()) {
            if let Some(look) = def.state_override {
                // A new look starts where the main visual is, as it may be a copy of it.
                let (mut clock, mut glide) = self
                    .by_source
                    .remove(&def.key)
                    .unwrap_or((before, Glide::default()));
                clock.step(&look.generator, pattern_secs);
                glide.advance(&look, in_sequence, dt_secs);
                clocks.insert(def.key, (clock, glide));
            }
        }
        self.by_source = clocks;
    }
}

impl PatternClock {
    fn step(&mut self, generator: &GeneratorState, dt_secs: f32) {
        if !generator.is_animated {
            return;
        }
        let secs = dt_secs * generator.param3 as f32 / 50.0;
        // The setting that sets the pace in `visualizer.wgsl`.
        let pace = match generator.generator_type {
            GeneratorType::Fibonacci => generator.param1,
            GeneratorType::Liquid => generator.param2,
            _ => 0.0,
        };
        self.time += secs;
        self.travel += secs * pace as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{build_export_frame, build_frame};
    use crate::pulse::PulseTracker;
    use lumenlab_gpu::{GpuBackendPreference, GpuEngine, GpuStageConfig};
    use lumenlab_io::AudioMeters;

    /// Average change of a pixel, from 0 to 255.
    fn difference(a: &[u8], b: &[u8]) -> f64 {
        let sum: f64 = a
            .iter()
            .zip(b)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum();
        sum / a.len() as f64
    }

    #[test]
    fn patterns_do_not_leap_when_a_setting_changes() {
        const SIZE: u32 = 128;
        const FRAME: f32 = 1.0 / 60.0;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut draw = |state: &AppState, clocks: &GeneratorClocks| {
            let (sources, surfaces, _) =
                build_export_frame(state, AudioMeters::ZERO, 0.0, clocks.live);
            let stage = GpuStageConfig::full_viewport(SIZE, SIZE);
            gpu.render_headless_rgba8(&sources, [SIZE, SIZE], &surfaces, &stage)
                .unwrap()
        };

        for pattern in [
            GeneratorType::Fibonacci,
            GeneratorType::Voronoi,
            GeneratorType::Grid,
            GeneratorType::Liquid,
            GeneratorType::Plasma,
            GeneratorType::Fractal,
        ] {
            for setting in ["Complexity", "Detail", "Pattern Speed"] {
                // The same small change, right at the start and after an hour.
                let [early, late] = [0.0, 3600.0].map(|secs| {
                    let mut state = AppState::default();
                    state.generator.generator_type = pattern;
                    state.generator.is_animated = true;
                    let mut clocks = GeneratorClocks::default();
                    clocks.advance(&state, secs, FRAME);
                    let before = draw(&state, &clocks);
                    let value = match setting {
                        "Complexity" => &mut state.generator.param1,
                        "Detail" => &mut state.generator.param2,
                        _ => &mut state.generator.param3,
                    };
                    *value += 1.0;
                    clocks.advance(&state, FRAME, FRAME);
                    difference(&before, &draw(&state, &clocks))
                });
                println!("{pattern:?} {setting}: {early:.2} at the start, {late:.2} after an hour");
                assert!(
                    late < early * 2.0 + 2.0,
                    "{pattern:?} leaps with {setting}: {early:.2}, {late:.2} after an hour"
                );
            }
        }
    }

    #[test]
    fn a_positive_turn_is_clockwise_like_the_ring_on_the_picture() {
        const SIZE: usize = 128;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut state = AppState::default();
        state.generator.generator_type = GeneratorType::Fractal;
        state.symmetry.enabled = false;
        let [level, turned] = [0.0, std::f64::consts::FRAC_PI_2].map(|rotation| {
            state.transforms.rotation = rotation;
            let (sources, surfaces, _) =
                build_export_frame(&state, AudioMeters::ZERO, 0.0, PatternClock::default());
            let size = SIZE as u32;
            let stage = GpuStageConfig::full_viewport(size, size);
            gpu.render_headless_rgba8(&sources, [size, size], &surfaces, &stage)
                .unwrap()
        });
        // A quarter turn puts the pixel at column x, row y at column SIZE - 1 - y, row x.
        let rotate = |clockwise: bool| -> Vec<u8> {
            (0..SIZE * SIZE)
                .flat_map(|i| {
                    let (row, column) = (i / SIZE, i % SIZE);
                    let (x, y) = if clockwise {
                        (row, SIZE - 1 - column)
                    } else {
                        (SIZE - 1 - row, column)
                    };
                    let from = (y * SIZE + x) * 4;
                    level[from..from + 4].to_vec()
                })
                .collect()
        };
        let clockwise = difference(&turned, &rotate(true));
        let counter = difference(&turned, &rotate(false));
        assert!(
            clockwise < 3.0 && counter > clockwise * 3.0,
            "clockwise is off by {clockwise:.2}, the other way by {counter:.2}"
        );
    }

    #[test]
    fn position_moves_right_and_down_like_the_cross_on_the_picture() {
        const SIZE: usize = 160;
        // 100 is a tenth of the picture height.
        const MOVE: usize = SIZE / 10;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut state = AppState::default();
        state.generator.generator_type = GeneratorType::Fractal;
        state.symmetry.enabled = false;
        state.transforms.scale = 1.0;
        let mut draw = |x: f64, y: f64| {
            (state.transforms.x, state.transforms.y) = (x, y);
            let (sources, surfaces, _) =
                build_export_frame(&state, AudioMeters::ZERO, 0.0, PatternClock::default());
            let size = SIZE as u32;
            let stage = GpuStageConfig::full_viewport(size, size);
            gpu.render_headless_rgba8(&sources, [size, size], &surfaces, &stage)
                .unwrap()
        };
        let still = draw(0.0, 0.0);
        for (moved, right, down) in [(draw(100.0, 0.0), MOVE, 0), (draw(0.0, 100.0), 0, MOVE)] {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            for row in 0..SIZE - down {
                for column in 0..SIZE - right {
                    let from = (row * SIZE + column) * 4;
                    let to = ((row + down) * SIZE + column + right) * 4;
                    before.extend_from_slice(&still[from..from + 4]);
                    after.extend_from_slice(&moved[to..to + 4]);
                }
            }
            let off = difference(&before, &after);
            assert!(off < 3.0, "right {right}, down {down} is off by {off:.2}");
            assert!(difference(&still, &moved) > off * 3.0);
        }
    }

    #[test]
    fn only_the_live_picture_glides_also_while_frozen() {
        let mut state = AppState::default();
        let mut clocks = GeneratorClocks::default();
        clocks.advance(&state, 0.0, 0.016);
        state.transforms.x = 80.0;
        clocks.advance(&state, 0.0, 0.016);

        let live_x = |clocks: &GeneratorClocks| {
            let (meters, pulse) = (AudioMeters::ZERO, PulseTracker::default());
            let frame = build_frame(&state, meters, &pulse, 0.0, clocks, [64, 64], None);
            frame.sources[0].visualizer.translate_x
        };
        let x = live_x(&clocks);
        assert!(x > 0.0 && x < 15.0, "it is at {x}");
        assert_eq!(live_x(&clocks.settled()), 80.0);

        let (sources, ..) = build_export_frame(&state, AudioMeters::ZERO, 0.0, clocks.live);
        assert_eq!(sources[0].visualizer.translate_x, 80.0);
        assert_eq!(state.transforms.x, 80.0);
    }

    #[test]
    fn looks_on_shapes_keep_their_own_time() {
        let mut state = AppState::default();
        state.generator.is_animated = true;
        state.generator.param3 = 50.0;
        let moving = state.save_scene("Moving", false);
        state.generator.is_animated = false;
        let still = state.save_scene("Still", false);
        for scene in [&moving, &still] {
            let shape = state.add_projection_surface(None);
            assert!(state.assign_scene_to_surface(scene, Some(&shape)));
        }
        let keys: Vec<String> = collect_projection_source_definitions(
            &state.projection.surfaces,
            &state.source_context(),
        )
        .into_iter()
        .filter(|def| def.state_override.is_some())
        .map(|def| def.key)
        .collect();
        assert_eq!(keys.len(), 2);

        // The main visual stands still, and only one of the looks moves.
        let mut clocks = GeneratorClocks::default();
        clocks.advance(&state, 1.0, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).time).collect();
        assert_eq!((clocks.live.time, times), (0.0, vec![1.0, 0.0]));

        // The main visual moves, and the still look stays still.
        state.generator.is_animated = true;
        state.generator.param3 = 100.0;
        clocks.advance(&state, 1.0, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).time).collect();
        assert_eq!((clocks.live.time, times), (2.0, vec![2.0, 0.0]));
    }
}
