//! Snapshot transition animator (ported from
//! `src/hooks/useAnimator.js` and `src/components/CanvasGL.jsx`).

use std::f64::consts::PI;

use crate::state::{AnimationMode, AppState, EasingKind, SceneStateSnapshot};

/// Linear interpolation `start * (1 - t) + end * t`.
pub fn lerp(start: f64, end: f64, t: f64) -> f64 {
    start * (1.0 - t) + end * t
}

/// Shortest-path angular interpolation in radians.
pub fn lerp_angle(start: f64, end: f64, t: f64) -> f64 {
    let delta = (end - start + PI * 3.0).rem_euclid(PI * 2.0) - PI;
    start + delta * t
}

/// Evaluates one of the 6 easing functions verbatim from `src/hooks/useAnimator.js`.
pub fn apply_easing(kind: EasingKind, t: f64) -> f64 {
    match kind {
        EasingKind::Linear => t,
        EasingKind::EaseIn => t * t,
        EasingKind::EaseOut => t * (2.0 - t),
        EasingKind::EaseInOut => {
            if t < 0.5 {
                2.0 * t * t
            } else {
                -1.0 + (4.0 - 2.0 * t) * t
            }
        }
        EasingKind::Bounce => {
            let n1 = 7.5625;
            let d1 = 2.75;
            if t < 1.0 / d1 {
                n1 * t * t
            } else if t < 2.0 / d1 {
                let u = t - 1.5 / d1;
                n1 * u * u + 0.75
            } else if t < 2.5 / d1 {
                let u = t - 2.25 / d1;
                n1 * u * u + 0.9375
            } else {
                let u = t - 2.625 / d1;
                n1 * u * u + 0.984375
            }
        }
        EasingKind::Elastic => {
            if t == 0.0 {
                0.0
            } else if t == 1.0 {
                1.0
            } else {
                let c4 = (2.0 * PI) / 3.0;
                2.0_f64.powf(-10.0 * t) * ((t * 10.0 - 0.75) * c4).sin() + 1.0
            }
        }
    }
}

/// Interpolates between two `SceneStateSnapshot` states at normalized progress `t`.
///
/// Mirrors `interpolateState` in `src/hooks/useAnimator.js`:
/// - Continuous `lerp` for transforms/displacement/tiling.scale/color/effects/generator params
/// - Shortest-angle `lerp_angle` for `transforms.rotation`
/// - Rounded `lerp` for `symmetry.slices`
/// - Midpoint (`t < 0.5`) step-switch for discrete booleans & enums
/// - Pass-through `s1.generator.is_animated` (matching JS `gen1.isAnimated ?? gen2.isAnimated`)
pub fn interpolate_state(
    s1: &SceneStateSnapshot,
    s2: &SceneStateSnapshot,
    t: f64,
) -> SceneStateSnapshot {
    let mut out = SceneStateSnapshot::default();

    out.transforms.x = lerp(s1.transforms.x, s2.transforms.x, t);
    out.transforms.y = lerp(s1.transforms.y, s2.transforms.y, t);
    out.transforms.scale = lerp(s1.transforms.scale, s2.transforms.scale, t);
    out.transforms.rotation = lerp_angle(s1.transforms.rotation, s2.transforms.rotation, t);

    out.symmetry.enabled = if t < 0.5 {
        s1.symmetry.enabled
    } else {
        s2.symmetry.enabled
    };
    out.symmetry.symmetry_type = if t < 0.5 {
        s1.symmetry.symmetry_type
    } else {
        s2.symmetry.symmetry_type
    };
    out.symmetry.offset = lerp(s1.symmetry.offset, s2.symmetry.offset, t);
    out.symmetry.slices =
        lerp(s1.symmetry.slices as f64, s2.symmetry.slices as f64, t).round() as u32;

    out.warp.warp_type = if t < 0.5 {
        s1.warp.warp_type
    } else {
        s2.warp.warp_type
    };

    out.displacement.amp = lerp(s1.displacement.amp, s2.displacement.amp, t);
    out.displacement.freq = lerp(s1.displacement.freq, s2.displacement.freq, t);

    out.tiling.tiling_type = if t < 0.5 {
        s1.tiling.tiling_type
    } else {
        s2.tiling.tiling_type
    };
    out.tiling.scale = lerp(s1.tiling.scale, s2.tiling.scale, t);

    out.color.posterize = lerp(s1.color.posterize, s2.color.posterize, t);
    out.color.hue = lerp(s1.color.hue, s2.color.hue, t);
    out.color.sat = lerp(s1.color.sat, s2.color.sat, t);
    out.color.light = lerp(s1.color.light, s2.color.light, t);

    out.effects.edge_detect = lerp(s1.effects.edge_detect, s2.effects.edge_detect, t);
    out.effects.invert = lerp(s1.effects.invert, s2.effects.invert, t);
    out.effects.solarize = lerp(s1.effects.solarize, s2.effects.solarize, t);
    out.effects.bloom = lerp(s1.effects.bloom, s2.effects.bloom, t);
    out.effects.chromatic_aberration = lerp(
        s1.effects.chromatic_aberration,
        s2.effects.chromatic_aberration,
        t,
    );
    out.effects.noise = lerp(s1.effects.noise, s2.effects.noise, t);

    out.generator.generator_type = if t < 0.5 {
        s1.generator.generator_type
    } else {
        s2.generator.generator_type
    };
    out.generator.param1 = lerp(s1.generator.param1, s2.generator.param1, t);
    out.generator.param2 = lerp(s1.generator.param2, s2.generator.param2, t);
    out.generator.param3 = lerp(s1.generator.param3, s2.generator.param3, t);
    out.generator.texture = lerp(s1.generator.texture, s2.generator.texture, t);
    out.generator.spikes = lerp(s1.generator.spikes, s2.generator.spikes, t);
    out.generator.center = lerp(s1.generator.center, s2.generator.center, t);
    out.generator.shine = lerp(s1.generator.shine, s2.generator.shine, t);
    out.generator.palette = lerp(s1.generator.palette, s2.generator.palette, t);
    out.generator.orbit = lerp(s1.generator.orbit, s2.generator.orbit, t);
    out.generator.light = if t < 0.5 {
        s1.generator.light
    } else {
        s2.generator.light
    };
    out.generator.walls = if t < 0.5 {
        s1.generator.walls
    } else {
        s2.generator.walls
    };
    out.generator.room = lerp(s1.generator.room, s2.generator.room, t);
    out.generator.own = std::array::from_fn(|i| lerp(s1.generator.own[i], s2.generator.own[i], t));
    out.generator.is_animated = s1.generator.is_animated;

    out.movers = if t < 0.5 {
        s1.movers.clone()
    } else {
        s2.movers.clone()
    };

    out
}

/// Stateful snapshot transition sequencer matching `useAnimator` in `src/hooks/useAnimator.js`.
#[derive(Debug, Clone)]
pub struct SnapshotAnimator {
    start_time_ms: Option<f64>,
    direction: isize,
}

impl Default for SnapshotAnimator {
    fn default() -> Self {
        Self::new()
    }
}

impl SnapshotAnimator {
    pub fn new() -> Self {
        Self {
            start_time_ms: None,
            direction: 1,
        }
    }

    pub fn direction(&self) -> isize {
        self.direction
    }

    pub fn reset(&mut self) {
        self.start_time_ms = None;
        self.direction = 1;
    }

    /// Advances the snapshot transition sequencer at frame timestamp `now_ms`.
    /// Returns `true` if a new interpolated look was applied to `state`.
    pub fn tick(&mut self, state: &mut AppState, now_ms: f64) -> bool {
        if state.ui.global_pause {
            return false;
        }

        let snap_len = state.snapshots.len();
        if !state.animation.is_playing || snap_len < 2 {
            self.start_time_ms = None;
            return false;
        }

        // Safety clamp: prevent seizures (>= 500ms with strobeSafety, >= 50ms otherwise).
        let raw_duration = if state.animation.transition_time > 0.0 {
            state.animation.transition_time
        } else {
            2000.0
        };
        let min_duration = if state.animation.strobe_safety {
            500.0
        } else {
            50.0
        };
        let safe_duration = raw_duration.max(min_duration);

        let start = *self.start_time_ms.get_or_insert(now_ms);
        let elapsed = (now_ms - start).max(0.0);
        let raw_t = (elapsed / safe_duration).min(1.0);
        let progress = apply_easing(state.animation.easing, raw_t);

        let curr_idx = state.animation.active_step;
        if curr_idx >= snap_len {
            state.animation.active_step = 0;
            return false;
        }

        let mode = state.animation.mode;
        let mut next_idx = curr_idx as isize + self.direction;
        if next_idx >= snap_len as isize {
            if mode == AnimationMode::Loop {
                next_idx = 0;
            } else {
                next_idx = curr_idx as isize - 1;
                self.direction = -1;
            }
        } else if next_idx < 0 {
            if mode == AnimationMode::Loop {
                next_idx = (snap_len - 1) as isize;
            } else {
                next_idx = curr_idx as isize + 1;
                self.direction = 1;
            }
        }

        let next_idx = if next_idx < 0 || next_idx as usize >= snap_len {
            0
        } else {
            next_idx as usize
        };

        let s1 = state.snapshots[curr_idx].to_scene_snapshot();
        let s2 = state.snapshots[next_idx].to_scene_snapshot();
        let interpolated = interpolate_state(&s1, &s2, progress);

        // Apply without pushing an undo step or overwriting media.
        state.apply_scene_state_snapshot(&interpolated, false, false);

        if elapsed >= safe_duration {
            self.start_time_ms = Some(now_ms);
            state.animation.active_step = next_idx;

            if mode == AnimationMode::PingPong {
                if next_idx >= snap_len - 1 {
                    self.direction = -1;
                }
                if next_idx == 0 {
                    self.direction = 1;
                }
            }

            if mode == AnimationMode::Once && next_idx == snap_len - 1 {
                state.animation.is_playing = false;
            }
        }

        true
    }
}
