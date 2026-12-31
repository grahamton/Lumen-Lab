//! Eases the drawn picture toward the chosen values, so that a knob or a new look does not make it
//! jump. Only the picture glides: controls, undo, saved looks and exports use the chosen values.

use std::f64::consts::{PI, TAU};

use lumenlab_core::{OWN_FADERS, SceneStateSnapshot};

/// How fast a turned control is followed: 95% of the way in about 0.15 seconds.
pub const CONTROL_RATE: f64 = 32.0;
/// How fast a new look is followed: 95% of the way in about 0.35 seconds.
const LOOK_RATE: f64 = 14.0;
/// This many values changing at once is a new look. A gamepad moves up to 4.
const LOOK_CHANGES: usize = 5;
/// Too little to see.
const SETTLED: f64 = 1e-4;

const COUNT: usize = 28 + OWN_FADERS;
/// Index of the rotation in [`gliding_values`].
const ROTATION: usize = 0;

/// The values that can glide. The rest switches at once: patterns and mirror types have nothing in
/// between, and the picture tears at a fraction of a mirror slice.
fn gliding_values(scene: &mut SceneStateSnapshot) -> [&mut f64; COUNT] {
    let SceneStateSnapshot {
        transforms,
        symmetry,
        displacement,
        tiling,
        color,
        effects,
        generator,
        ..
    } = scene;
    let mut own = generator.own.iter_mut();
    let mut others = [
        &mut transforms.rotation,
        &mut transforms.x,
        &mut transforms.y,
        &mut transforms.scale,
        &mut symmetry.offset,
        &mut displacement.amp,
        &mut displacement.freq,
        &mut tiling.scale,
        &mut color.posterize,
        &mut color.hue,
        &mut color.sat,
        &mut color.light,
        &mut effects.edge_detect,
        &mut effects.invert,
        &mut effects.solarize,
        &mut effects.bloom,
        &mut effects.chromatic_aberration,
        &mut effects.noise,
        &mut generator.param1,
        &mut generator.param2,
        &mut generator.param3,
        &mut generator.texture,
        &mut generator.spikes,
        &mut generator.center,
        &mut generator.shine,
        &mut generator.palette,
        &mut generator.orbit,
        &mut generator.room,
    ]
    .into_iter()
    .chain(&mut own);
    std::array::from_fn(|_| others.next().expect("as many as COUNT"))
}

/// How far a drawn value still is from the chosen one.
#[derive(Debug, Default, Clone, Copy)]
pub struct Lag {
    pub offset: f64,
    velocity: f64,
    rate: f64,
}

impl Lag {
    /// Adds `offset` to what is left, to be gone at `rate`.
    pub fn push(&mut self, offset: f64, rate: f64) {
        self.offset += offset;
        self.rate = rate;
    }

    pub fn is_done(&self) -> bool {
        self.offset == 0.0
    }

    /// Closes the gap like a damped spring, which starts and stops softly.
    pub fn step(&mut self, dt_secs: f64) {
        let pull = (self.velocity + self.rate * self.offset) * dt_secs;
        let decay = (-self.rate * dt_secs).exp();
        let offset = (self.offset + pull) * decay;
        self.velocity = (self.velocity - self.rate * pull) * decay;
        // Going past the chosen value could turn the zoom inside out.
        let passed = offset * self.offset < 0.0;
        let settled = offset.abs() < SETTLED && self.velocity.abs() < SETTLED;
        if passed || settled {
            *self = Self::default();
        } else {
            self.offset = offset;
        }
    }
}

/// The same turn the shortest way round.
pub fn shortest_turn(turn: f64) -> f64 {
    (turn + PI).rem_euclid(TAU) - PI
}

/// Glide of one look.
#[derive(Debug, Clone)]
pub struct Glide {
    chosen: Option<[f64; COUNT]>,
    lags: [Lag; COUNT],
    in_sequence: bool,
}

impl Default for Glide {
    fn default() -> Self {
        Self {
            chosen: None,
            lags: std::array::from_fn(|_| Lag::default()),
            in_sequence: false,
        }
    }
}

impl Glide {
    /// Follows the chosen values of `scene`. `in_sequence` is on while the snapshot animation sets
    /// them, as that moves smoothly by itself.
    pub fn advance(&mut self, scene: &SceneStateSnapshot, in_sequence: bool, dt_secs: f32) {
        let chosen = gliding_values(&mut scene.clone()).map(|v| *v);
        let before = self.chosen.replace(chosen).unwrap_or(chosen);
        let was_in_sequence = std::mem::replace(&mut self.in_sequence, in_sequence);
        if !(in_sequence && was_in_sequence) {
            let changes = (0..COUNT).filter(|&i| before[i] != chosen[i]).count();
            let rate = if changes >= LOOK_CHANGES {
                LOOK_RATE
            } else {
                CONTROL_RATE
            };
            for (i, lag) in self.lags.iter_mut().enumerate() {
                if before[i] == chosen[i] {
                    continue;
                }
                lag.offset += before[i] - chosen[i];
                lag.rate = rate;
                if i == ROTATION {
                    lag.offset = shortest_turn(lag.offset);
                }
            }
        }
        for lag in &mut self.lags {
            lag.step(f64::from(dt_secs));
        }
    }

    /// Turns the chosen values of `scene` into the ones to draw.
    pub fn apply(&self, scene: &mut SceneStateSnapshot) {
        for (value, lag) in gliding_values(scene).into_iter().zip(&self.lags) {
            *value += lag.offset;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;

    fn drawn(glide: &Glide, scene: &SceneStateSnapshot) -> SceneStateSnapshot {
        let mut scene = scene.clone();
        glide.apply(&mut scene);
        scene
    }

    #[test]
    fn a_slow_knob_turn_shows_no_steps() {
        let mut scene = SceneStateSnapshot::default();
        let mut glide = Glide::default();
        glide.advance(&scene, false, FRAME);
        // A knob has 127 steps. This one passes 15 of them a second.
        let notch = 100.0 / 127.0;
        let mut last = scene.displacement.amp;
        let mut moves = Vec::new();
        for frame in 0..120 {
            if frame % 4 == 0 {
                scene.displacement.amp += notch;
            }
            glide.advance(&scene, false, FRAME);
            let now = drawn(&glide, &scene).displacement.amp;
            moves.push(now - last);
            last = now;
        }
        // Once under way, every frame moves about as far as the others.
        let even = notch / 4.0;
        for step in &moves[40..] {
            assert!((step - even).abs() < even * 0.3, "{step:.3}, not {even:.3}");
        }
    }

    #[test]
    fn a_control_arrives_sooner_than_a_look() {
        let start = SceneStateSnapshot::default();
        let mut knob = start.clone();
        knob.transforms.x = 100.0;
        let mut look = knob.clone();
        look.color.hue = 0.5;
        look.color.sat = 0.2;
        look.effects.bloom = 40.0;
        look.effects.noise = 10.0;

        for (scene, secs) in [(knob, 0.15), (look, 0.35)] {
            let mut glide = Glide::default();
            glide.advance(&start, false, FRAME);
            glide.advance(&scene, false, FRAME);
            let first = drawn(&glide, &scene).transforms.x;
            assert!(first > 0.0 && first < 15.0, "it snapped to {first}");
            let mut last = first;
            for _ in 0..(secs / FRAME) as usize {
                glide.advance(&scene, false, FRAME);
                let now = drawn(&glide, &scene).transforms.x;
                assert!(now >= last && now <= 100.0);
                last = now;
            }
            assert!(last > 94.0, "still at {last} after {secs} s");
            for _ in 0..180 {
                glide.advance(&scene, false, FRAME);
            }
            assert_eq!(drawn(&glide, &scene), scene);
        }
    }

    #[test]
    fn rotation_takes_the_shortest_way_round() {
        let mut scene = SceneStateSnapshot::default();
        scene.transforms.rotation = 3.0;
        let mut glide = Glide::default();
        glide.advance(&scene, false, FRAME);
        scene.transforms.rotation = -3.0;
        for _ in 0..30 {
            glide.advance(&scene, false, FRAME);
            let now = drawn(&glide, &scene).transforms.rotation;
            assert!((-3.29..=-3.0).contains(&now), "it went by {now}");
        }
    }

    #[test]
    fn patterns_switch_at_once_and_animations_are_not_eased_twice() {
        let mut scene = SceneStateSnapshot::default();
        let mut glide = Glide::default();
        glide.advance(&scene, true, FRAME);
        scene.symmetry.slices = 9;
        scene.transforms.x = 50.0;
        glide.advance(&scene, true, FRAME);
        assert_eq!(drawn(&glide, &scene), scene);

        scene.symmetry.slices = 4;
        scene.transforms.x = 0.0;
        glide.advance(&scene, false, FRAME);
        let now = drawn(&glide, &scene);
        assert_eq!(now.symmetry.slices, 4);
        assert!(now.transforms.x > 40.0);
    }
}
