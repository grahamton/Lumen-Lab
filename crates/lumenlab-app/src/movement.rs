//! Runs the movers of one look: how far each spin has come and what the music does now. Like the
//! glides, this only moves the drawn picture, and never the chosen values.

use std::collections::BTreeMap;

use lumenlab_core::{
    ControlSpec, HitLevels, MAX_SPIN, Mover, SceneStateSnapshot, movable_control, on_slider,
};

use crate::glide::{CONTROL_RATE, Lag, shortest_turn};

/// How quickly a music Hit rises on a beat (seconds).
const HIT_ATTACK_SECS: f64 = 0.04;
/// How smoothly a music Hit breathes back down between beats (seconds).
const HIT_RELEASE_SECS: f64 = 0.22;

fn smooth_hit_level(current: f64, target: f64, dt_secs: f64) -> f64 {
    if dt_secs <= 0.0 {
        return current;
    }
    let tau = if target > current {
        HIT_ATTACK_SECS
    } else {
        HIT_RELEASE_SECS
    };
    let alpha = 1.0 - (-dt_secs / tau).exp();
    let next = current + (target - current) * alpha;
    if (target - next).abs() < 1e-4 {
        target
    } else {
        next
    }
}

#[derive(Debug, Default, Clone)]
pub struct Movement {
    /// By setting, such as `transforms.scale`.
    tracks: BTreeMap<String, Track>,
    levels: HitLevels,
}

#[derive(Debug, Clone)]
struct Track {
    spec: &'static ControlSpec,
    /// `None` while the setting glides back after its mover was taken away.
    mover: Option<Mover>,
    goes_up: bool,
    /// Rounds that a spin has made, `0.0..1.0`.
    phase: f64,
    /// What the mover adds to the chosen value.
    offset: f64,
    /// What is left of the last mover, so that a change of movers does not make a jump.
    rest: Lag,
}

impl Track {
    fn new(spec: &'static ControlSpec) -> Self {
        Self {
            spec,
            mover: None,
            goes_up: false,
            phase: 0.0,
            offset: 0.0,
            rest: Lag::default(),
        }
    }

    fn offset(&self, value: f64, levels: &HitLevels) -> f64 {
        self.mover.map_or(0.0, |mover| {
            mover.moved(self.spec, value, self.phase, levels) - value
        })
    }

    fn advance(
        &mut self,
        mover: Option<Mover>,
        value: f64,
        levels: &HitLevels,
        pattern_secs: f32,
        dt_secs: f32,
    ) {
        let kind = |mover: Option<Mover>| mover.map(|mover| mover.is_spin());
        let goes_up = mover.is_some_and(|mover| mover.goes_up(self.spec, value));
        let new_kind = kind(mover) != kind(self.mover);
        let new_way = new_kind || goes_up != self.goes_up;
        self.mover = mover;
        self.goes_up = goes_up;
        if new_kind {
            self.phase = 0.0;
        }
        if new_way {
            let mut left = self.offset - self.offset(value, levels);
            if self.spec.param == "rotation" {
                left = shortest_turn(left);
            }
            self.rest.push(left, CONTROL_RATE);
        }
        if let Some(Mover::Spin { speed }) = mover {
            let rounds = speed.clamp(-MAX_SPIN, MAX_SPIN) / 360.0 * f64::from(pattern_secs);
            self.phase = (self.phase + rounds).rem_euclid(1.0);
        }
        self.offset = self.offset(value, levels);
        self.rest.step(f64::from(dt_secs));
    }
}

impl Movement {
    /// Spins move by `pattern_secs`. While that is 0 all is frozen, also the hits of the music.
    pub fn advance(
        &mut self,
        scene: &SceneStateSnapshot,
        levels: HitLevels,
        pattern_secs: f32,
        dt_secs: f32,
    ) {
        if pattern_secs > 0.0 {
            let dt = f64::from(dt_secs);
            for (current, target) in self.levels.iter_mut().zip(levels) {
                *current = smooth_hit_level(*current, target, dt);
            }
        }
        for path in scene.movers.0.keys() {
            if !self.tracks.contains_key(path)
                && scene.can_move(path)
                && let Some(spec) = movable_control(path)
            {
                self.tracks.insert(path.clone(), Track::new(spec));
            }
        }
        let levels = self.levels;
        self.tracks.retain(|path, track| {
            let value = chosen(scene, track.spec);
            let mover = scene.mover(path);
            track.advance(mover, value, &levels, pattern_secs, dt_secs);
            mover.is_some() || !track.rest.is_done()
        });
    }

    /// Moves the values of `scene`.
    pub fn apply(&self, scene: &mut SceneStateSnapshot) {
        for track in self.tracks.values() {
            let ControlSpec { section, param, .. } = *track.spec;
            let value = self.now(track, scene);
            scene.set_numeric_param(section, param, value);
        }
    }

    /// Where each moving setting is on its slider.
    pub fn on_sliders(&self, scene: &SceneStateSnapshot) -> BTreeMap<String, f64> {
        self.tracks
            .iter()
            .map(|(path, track)| (path.clone(), on_slider(track.spec, self.now(track, scene))))
            .collect()
    }

    fn now(&self, track: &Track, scene: &SceneStateSnapshot) -> f64 {
        let value = chosen(scene, track.spec);
        value + track.offset(value, &self.levels) + track.rest.offset
    }
}

fn chosen(scene: &SceneStateSnapshot, spec: &ControlSpec) -> f64 {
    scene
        .numeric_param(spec.section, spec.param)
        .unwrap_or(spec.min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenlab_core::Movers;
    use std::collections::BTreeMap;

    const FRAME: f32 = 1.0 / 60.0;

    fn scene(path: &str, mover: Mover) -> SceneStateSnapshot {
        SceneStateSnapshot {
            movers: Movers(BTreeMap::from([(path.to_string(), mover)])),
            ..SceneStateSnapshot::default()
        }
    }

    fn drawn(movement: &Movement, scene: &SceneStateSnapshot) -> SceneStateSnapshot {
        let mut scene = scene.clone();
        movement.apply(&mut scene);
        scene
    }

    #[test]
    fn a_spin_goes_on_until_frozen_and_ends_without_a_jump() {
        let mut look = scene("transforms.rotation", Mover::Spin { speed: 45.0 });
        let mut movement = Movement::default();
        let turn = |movement: &Movement, look: &SceneStateSnapshot| {
            drawn(movement, look).transforms.rotation.to_degrees()
        };
        for _ in 0..120 {
            movement.advance(&look, [0.0; 4], FRAME, FRAME);
        }
        assert!((turn(&movement, &look) - 90.0).abs() < 0.1);
        assert_eq!(look.transforms.rotation, 0.0);

        // Another speed carries on from here, and frozen it stays.
        look.movers
            .set("transforms.rotation", Some(Mover::Spin { speed: 9.0 }));
        movement.advance(&look, [0.0; 4], 0.0, FRAME);
        assert!((turn(&movement, &look) - 90.0).abs() < 0.1);

        look.movers.set("transforms.rotation", None);
        movement.advance(&look, [0.0; 4], FRAME, FRAME);
        let first = turn(&movement, &look);
        assert!((70.0..=90.0).contains(&first), "jumps to {first}");
        for _ in 0..60 {
            movement.advance(&look, [0.0; 4], FRAME, FRAME);
        }
        assert_eq!(turn(&movement, &look), 0.0);
        assert!(movement.tracks.is_empty());
    }

    #[test]
    fn a_hit_follows_its_own_part_of_the_music() {
        let look = scene("transforms.scale", Mover::HIT);
        let mut movement = Movement::default();
        let mut zoom = |levels| {
            // Let the attack/release follower settle on a steady level.
            for _ in 0..180 {
                movement.advance(&look, levels, FRAME, FRAME);
            }
            drawn(&movement, &look).transforms.scale
        };
        assert_eq!(zoom([0.0, 1.0, 1.0, 1.0]), 1.0);
        assert!((zoom([1.0, 0.0, 0.0, 0.0]) - 1.2).abs() < 1e-3);
        assert!((zoom([0.5, 0.0, 0.0, 0.0]) - 1.1).abs() < 1e-3);
    }

    #[test]
    fn a_hit_rises_fast_and_releases_smoothly() {
        let look = scene("transforms.scale", Mover::HIT);
        let mut movement = Movement::default();
        // Prime the track at rest so we measure the attack/release follower directly.
        movement.advance(&look, [0.0; 4], FRAME, FRAME);

        // Fast attack: rises more than halfway within ~50ms (3 frames at 60fps).
        for _ in 0..3 {
            movement.advance(&look, [1.0, 0.0, 0.0, 0.0], FRAME, FRAME);
        }
        let after_attack = drawn(&movement, &look).transforms.scale;
        assert!(
            after_attack > 1.12 && after_attack < 1.2,
            "expected smooth fast rise, got {after_attack}"
        );

        // Smooth release: dropping input to 0 glides down gently instead of snapping to 1.0.
        movement.advance(&look, [0.0; 4], FRAME, FRAME);
        let one_frame_down = drawn(&movement, &look).transforms.scale;
        assert!(
            one_frame_down > 1.10 && one_frame_down < after_attack,
            "expected smooth release, got {one_frame_down} from {after_attack}"
        );

        // Settles back to resting value after ~2.5s of silence.
        for _ in 0..150 {
            movement.advance(&look, [0.0; 4], FRAME, FRAME);
        }
        assert!((drawn(&movement, &look).transforms.scale - 1.0).abs() < 1e-3);
    }

    #[test]
    fn turning_a_spin_around_at_the_end_does_not_jump() {
        let mut look = scene("effects.bloom", Mover::SPIN);
        look.effects.bloom = 2.9;
        let mut movement = Movement::default();
        for _ in 0..18 * 60 {
            movement.advance(&look, [0.0; 4], FRAME, FRAME);
        }
        let before = drawn(&movement, &look).effects.bloom;
        look.effects.bloom = 3.0;
        movement.advance(&look, [0.0; 4], FRAME, FRAME);
        let after = drawn(&movement, &look).effects.bloom;
        assert!((after - before).abs() < 0.5, "{before} to {after}");
    }
}
