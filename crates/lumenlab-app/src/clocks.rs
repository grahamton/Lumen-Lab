//! Motion clocks of the generators. Each look runs at its own speed, or stands still, whatever
//! the main visual does.

use std::collections::HashMap;

use lumenlab_core::{
    AppState, GeneratorState, SurfaceSourceMode, collect_projection_source_definitions,
};

#[derive(Debug, Default)]
pub struct GeneratorClocks {
    /// Seconds of the main visual.
    pub live: f32,
    /// Seconds of the looks on mapped shapes, by source key.
    by_source: HashMap<String, f32>,
}

impl GeneratorClocks {
    /// Seconds to draw the source `key` at.
    pub fn get(&self, key: &str) -> f32 {
        self.by_source.get(key).copied().unwrap_or(self.live)
    }

    pub fn advance(&mut self, state: &AppState, dt_secs: f32) {
        let before = self.live;
        self.live += step(&state.effective_authored_scene_state().generator, dt_secs);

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
                let now = self.by_source.get(&def.key).copied().unwrap_or(before);
                clocks.insert(def.key, now + step(&look.generator, dt_secs));
            }
        }
        self.by_source = clocks;
    }
}

fn step(generator: &GeneratorState, dt_secs: f32) -> f32 {
    if generator.is_animated {
        dt_secs * generator.param3 as f32 / 50.0
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key)).collect();
        assert_eq!((clocks.live, times), (0.0, vec![1.0, 0.0]));

        // The main visual moves, and the still look stays still.
        state.generator.is_animated = true;
        state.generator.param3 = 100.0;
        clocks.advance(&state, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key)).collect();
        assert_eq!((clocks.live, times), (2.0, vec![2.0, 0.0]));
    }
}
