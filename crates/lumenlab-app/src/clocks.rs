//! Motion clocks of the generators. Each look runs at its own speed, or stands still, whatever
//! the main visual does.

use std::collections::HashMap;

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

#[derive(Debug, Default)]
pub struct GeneratorClocks {
    /// Clock of the main visual.
    pub live: PatternClock,
    /// Clocks of the looks on mapped shapes, by source key.
    by_source: HashMap<String, PatternClock>,
}

impl GeneratorClocks {
    /// Clock to draw the source `key` at.
    pub fn get(&self, key: &str) -> PatternClock {
        self.by_source.get(key).copied().unwrap_or(self.live)
    }

    pub fn advance(&mut self, state: &AppState, dt_secs: f32) {
        let before = self.live;
        self.live
            .step(&state.effective_authored_scene_state().generator, dt_secs);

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
                let mut clock = self.by_source.get(&def.key).copied().unwrap_or(before);
                clock.step(&look.generator, dt_secs);
                clocks.insert(def.key, clock);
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
    use crate::bridge::build_export_frame;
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
                    clocks.advance(&state, secs);
                    let before = draw(&state, &clocks);
                    let value = match setting {
                        "Complexity" => &mut state.generator.param1,
                        "Detail" => &mut state.generator.param2,
                        _ => &mut state.generator.param3,
                    };
                    *value += 1.0;
                    clocks.advance(&state, FRAME);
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
        clocks.advance(&state, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).time).collect();
        assert_eq!((clocks.live.time, times), (0.0, vec![1.0, 0.0]));

        // The main visual moves, and the still look stays still.
        state.generator.is_animated = true;
        state.generator.param3 = 100.0;
        clocks.advance(&state, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).time).collect();
        assert_eq!((clocks.live.time, times), (2.0, vec![2.0, 0.0]));
    }
}
