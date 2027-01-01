//! Motion clocks of the generators, and the glides of their looks. Each look runs at its own
//! speed, or stands still, whatever the main visual does.

use std::collections::HashMap;

use crate::glide::Glide;
use crate::movement::Movement;
use lumenlab_core::{
    AppState, GeneratorState, GeneratorType, HitLevels, SceneStateSnapshot, SurfacePulse,
    SurfaceSourceMode, collect_projection_source_definitions,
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

/// How fast a squeezed trigger is followed: 95% of the way in 0.1 seconds.
const SQUEEZE_RATE: f32 = 30.0;
/// How fast the picture springs back: 95% of the way in 0.25 seconds.
const RELEASE_RATE: f32 = 12.0;
/// How much closer the picture comes with the trigger all the way in.
const PUNCH: f32 = 0.5;

/// What the triggers of a game controller do to the picture while they are held, 0 to 1. As with the
/// movers, the chosen values stay as they are.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Squeeze {
    wobble: f32,
    punch: f32,
}

impl Squeeze {
    fn advance(&mut self, wobble: f32, punch: f32, dt_secs: f32) {
        for (now, held) in [(&mut self.wobble, wobble), (&mut self.punch, punch)] {
            let rate = if held > *now {
                SQUEEZE_RATE
            } else {
                RELEASE_RATE
            };
            *now += (held - *now) * (1.0 - (-rate * dt_secs).exp());
            if held == 0.0 && *now < 1e-3 {
                *now = 0.0;
            }
        }
    }

    fn apply(self, scene: &mut SceneStateSnapshot) {
        let amp = &mut scene.displacement.amp;
        *amp += (100.0 - *amp).max(0.0) * f64::from(self.wobble);
        scene.transforms.scale *= f64::from(1.0 + PUNCH * self.punch);
    }
}

/// All that moves in one look.
#[derive(Debug, Default, Clone)]
pub struct Motion {
    pub clock: PatternClock,
    /// What the pattern itself hears.
    pub music: HitLevels,
    /// Seconds of the pattern in each second of the room.
    pub pace: f32,
    glide: Glide,
    movement: Movement,
    squeeze: Squeeze,
}

impl Motion {
    fn advance(
        &mut self,
        scene: &SceneStateSnapshot,
        levels: HitLevels,
        music: HitLevels,
        in_sequence: bool,
        pattern_secs: f32,
        dt_secs: f32,
    ) {
        if pattern_secs > 0.0 {
            self.music = music;
        }
        self.movement.advance(scene, levels, pattern_secs, dt_secs);
        self.glide.advance(scene, in_sequence, dt_secs);
        // The pattern goes at the speed that the movers set.
        let mut moved = scene.clone();
        self.movement.apply(&mut moved);
        let secs = self.clock.step(&moved.generator, pattern_secs);
        if secs > 0.0 && dt_secs > 0.0 {
            self.pace = secs / dt_secs;
        }
    }

    /// Eases the chosen values of `scene` to where they are now. `move_settings` comes after it.
    pub fn glide(&self, scene: &mut SceneStateSnapshot) {
        self.glide.apply(scene);
    }

    /// Adds what the movers and the triggers do to the values of `scene`.
    pub fn move_settings(&self, scene: &mut SceneStateSnapshot) {
        self.movement.apply(scene);
        self.squeeze.apply(scene);
    }

    /// The same moment with every glide finished, for a still picture.
    pub fn settled(&self) -> Self {
        Self {
            glide: Glide::default(),
            ..self.clone()
        }
    }

    /// A fixed moment, some way in, for the still picture of a look that is not on screen.
    pub fn for_still(scene: &SceneStateSnapshot) -> Self {
        let mut motion = Self::default();
        motion.clock.step(&scene.generator, 20.0);
        motion
    }

    pub fn movement(&self) -> &Movement {
        &self.movement
    }
}

#[derive(Debug, Default, Clone)]
pub struct GeneratorClocks {
    /// The main visual.
    pub live: Motion,
    /// The looks on mapped shapes, by source key.
    by_source: HashMap<String, Motion>,
}

impl GeneratorClocks {
    /// Follows the triggers, 0 to 1. They move the main visual, as the sticks do.
    pub fn squeeze(&mut self, wobble: f32, punch: f32, dt_secs: f32) {
        self.live.squeeze.advance(wobble, punch, dt_secs);
    }

    /// Motion of the source `key`.
    pub fn get(&self, key: &str) -> &Motion {
        self.by_source.get(key).unwrap_or(&self.live)
    }

    /// The same moment with every glide finished and nothing moved, for a still picture of the
    /// chosen values.
    pub fn settled(&self) -> Self {
        let still = |motion: &Motion| Motion {
            clock: motion.clock,
            ..Motion::default()
        };
        Self {
            live: still(&self.live),
            by_source: (self.by_source.iter())
                .map(|(key, motion)| (key.clone(), still(motion)))
                .collect(),
        }
    }

    /// Patterns and spins move by `pattern_secs`, which is 0 while frozen. Controls still glide
    /// then. `levels` is what the music does now.
    #[cfg(test)]
    pub fn advance(
        &mut self,
        state: &AppState,
        levels: HitLevels,
        pattern_secs: f32,
        dt_secs: f32,
    ) {
        self.advance_with_look_transition(state, levels, pattern_secs, dt_secs, false);
    }

    /// Advances motion while treating the live look interpolation as a sequence, not a new
    /// control or look change on every frame.
    pub fn advance_with_look_transition(
        &mut self,
        state: &AppState,
        levels: HitLevels,
        pattern_secs: f32,
        dt_secs: f32,
        look_transition_active: bool,
    ) {
        let in_sequence =
            state.animation.is_playing && !state.ui.global_pause && state.snapshots.len() > 1;
        let before = Motion {
            glide: Glide::default(),
            squeeze: Squeeze::default(),
            ..self.live.clone()
        };
        let scene = state.effective_authored_scene_state();
        self.live.advance(
            &scene,
            levels,
            levels,
            in_sequence || look_transition_active,
            pattern_secs,
            dt_secs,
        );

        let surfaces = &state.projection.surfaces;
        let has_looks = surfaces
            .iter()
            .any(|s| s.source_mode != SurfaceSourceMode::Live);
        if !state.projection.is_on() || !has_looks {
            self.by_source.clear();
            return;
        }
        // Once shapes pulse with the music, their looks hold still so they stay on their objects.
        // Patterns still hear it, as that lights them and does not move them away.
        let pulsing = surfaces.iter().any(|s| s.pulse != SurfacePulse::Off);
        let moving = if pulsing { [0.0; 4] } else { levels };
        let mut motions = HashMap::new();
        for def in collect_projection_source_definitions(surfaces, &state.source_context()) {
            if let Some(look) = def.state_override {
                // A new look starts where the main visual is, as it may be a copy of it.
                let mut motion = self
                    .by_source
                    .remove(&def.key)
                    .unwrap_or_else(|| before.clone());
                motion.advance(&look, moving, levels, in_sequence, pattern_secs, dt_secs);
                motions.insert(def.key, motion);
            }
        }
        self.by_source = motions;
    }
}

impl PatternClock {
    /// Returns the seconds that the pattern went on.
    fn step(&mut self, generator: &GeneratorState, dt_secs: f32) -> f32 {
        if !generator.is_animated {
            return 0.0;
        }
        let secs = dt_secs * generator.param3 as f32 / 50.0;
        // The setting that sets the pace in `visualizer.wgsl`.
        let pace = match generator.generator_type {
            GeneratorType::Fibonacci => generator.param1,
            GeneratorType::Liquid => 50.0,
            _ => 0.0,
        };
        self.time += secs;
        self.travel += secs * pace as f32;
        secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{build_export_frame, build_frame};
    use crate::pulse::PulseTracker;
    use lumenlab_gpu::{GpuBackendPreference, GpuEngine, GpuStageConfig};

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
    fn triggers_spring_back_to_the_chosen_values() {
        let mut state = AppState::default();
        state.displacement.amp = 20.0;
        state.transforms.scale = 2.0;
        let chosen = state.effective_authored_scene_state();
        let mut clocks = GeneratorClocks::default();
        let mut hold = |squeeze: f32, frames: u32| {
            for _ in 0..frames {
                clocks.squeeze(squeeze, squeeze, 1.0 / 60.0);
            }
            let mut drawn = chosen.clone();
            clocks.live.move_settings(&mut drawn);
            drawn
        };
        assert_eq!(hold(0.0, 1), chosen);
        let held = hold(1.0, 30);
        assert!((held.displacement.amp - 100.0).abs() < 0.1);
        assert!((held.transforms.scale - 3.0).abs() < 0.01);
        assert_eq!(hold(0.0, 60), chosen);
    }

    #[test]
    fn look_transition_is_not_double_glided() {
        let mut state = AppState::default();
        let mut clocks = GeneratorClocks::default();
        clocks.advance_with_look_transition(&state, [0.0; 4], 0.0, 1.0 / 60.0, true);

        state.transforms.x = 35.0;
        state.color.hue = 0.7;
        state.color.sat = 0.4;
        state.displacement.amp = 25.0;
        state.effects.bloom = 20.0;
        state.effects.noise = 5.0;
        clocks.advance_with_look_transition(&state, [0.0; 4], 0.0, 1.0 / 60.0, true);

        let expected = state.effective_authored_scene_state();
        let mut drawn = expected.clone();
        clocks.live.glide.apply(&mut drawn);
        assert_eq!(drawn, expected);
    }

    #[test]
    fn music_moves_the_pattern_under_a_still_mirror_line() {
        use lumenlab_core::{HitPart, Mover, SymmetryType};
        const SIZE: usize = 128;
        const FRAME: f32 = 1.0 / 60.0;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        for side in [SymmetryType::MirrorX, SymmetryType::MirrorY] {
            // In the middle, and a quarter of the picture away from it.
            for chosen in [0.0, 0.25] {
                let mut state = AppState::default();
                state.generator.generator_type = GeneratorType::Plasma;
                state.generator.is_animated = false;
                state.symmetry.enabled = true;
                state.symmetry.symmetry_type = side;
                state.symmetry.offset = chosen;
                let bass = Mover::Hit {
                    part: HitPart::Bass,
                    amount: 20.0,
                };
                state.movers.set("symmetry.offset", Some(bass));
                let mut clocks = GeneratorClocks::default();
                let mut draw = |level: f64| {
                    for _ in 0..60 {
                        clocks.advance(&state, [0.0, level, 0.0, 0.0], FRAME, FRAME);
                    }
                    let (sources, surfaces, _) =
                        build_export_frame(&state, 0.0, &clocks.live.settled());
                    let size = SIZE as u32;
                    let stage = GpuStageConfig::full_viewport(size, size);
                    gpu.render_headless_rgba8(&sources, [size, size], &surfaces, &stage)
                        .unwrap()
                };
                let quiet = draw(0.0);
                let loud = draw(1.0);
                // Each pixel near the line, and the one across it.
                let line = SIZE / 2 + (chosen * SIZE as f64) as usize;
                let halves = |picture: &[u8]| {
                    let half = |across: bool| -> Vec<u8> {
                        (0..SIZE - line)
                            .flat_map(|away| (0..SIZE).map(move |along| (away, along)))
                            .flat_map(|(away, along)| {
                                let at = if across { line - 1 - away } else { line + away };
                                // The rows of the picture go down and the offset goes up.
                                let (x, y) = match side {
                                    SymmetryType::MirrorX => (at, along),
                                    _ => (along, SIZE - 1 - at),
                                };
                                let pixel = (y * SIZE + x) * 4;
                                picture[pixel..pixel + 4].to_vec()
                            })
                            .collect()
                    };
                    [half(false), half(true)]
                };
                for picture in [&quiet, &loud] {
                    let [here, across] = halves(picture);
                    let change = difference(&here, &across);
                    assert!(change < 1.0, "{side:?} {chosen}: line moved, {change:.2}");
                }
                for (before, after) in halves(&quiet).iter().zip(halves(&loud)) {
                    let change = difference(before, &after);
                    assert!(change > 2.0, "{side:?} {chosen}: a half stood still");
                }
            }
        }
    }

    #[test]
    fn patterns_do_not_leap_when_a_setting_changes() {
        const SIZE: u32 = 128;
        const FRAME: f32 = 1.0 / 60.0;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let is_slow = !gpu.has_graphics_card();
        let mut draw = |state: &AppState, clocks: &GeneratorClocks| {
            let (sources, surfaces, _) = build_export_frame(state, 0.0, &clocks.live.settled());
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
            GeneratorType::Gates,
            GeneratorType::LightShow,
            GeneratorType::Ferrofluid,
            GeneratorType::FerroInk,
            GeneratorType::Filament,
            GeneratorType::IceDye,
            GeneratorType::Bark,
            GeneratorType::Poi,
            GeneratorType::Whip,
        ] {
            // Their first picture takes hundreds of steps, which are minutes without a graphics card.
            if is_slow
                && matches!(
                    pattern,
                    GeneratorType::FerroInk
                        | GeneratorType::LightShow
                        | GeneratorType::Filament
                        | GeneratorType::Bark
                        | GeneratorType::Poi
                        | GeneratorType::Whip
                )
            {
                println!("{pattern:?} skipped, as there is no graphics card");
                continue;
            }
            for setting in ["Complexity", "Detail", "Pattern Speed"] {
                // The same small change, right at the start and after an hour.
                let [early, late] = [0.0, 3600.0].map(|secs| {
                    let mut state = AppState::default();
                    state.generator.generator_type = pattern;
                    state.generator.is_animated = true;
                    let mut clocks = GeneratorClocks::default();
                    clocks.advance(&state, [0.0; 4], secs, FRAME);
                    let before = draw(&state, &clocks);
                    let value = match setting {
                        "Complexity" => &mut state.generator.param1,
                        "Detail" => &mut state.generator.param2,
                        _ => &mut state.generator.param3,
                    };
                    *value += 1.0;
                    clocks.advance(&state, [0.0; 4], FRAME, FRAME);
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
    fn gates_light_up_apart_for_bass_mids_and_highs() {
        const SIZE: u32 = 256;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        let mut state = AppState::default();
        state.generator.generator_type = GeneratorType::Gates;
        state.symmetry.enabled = false;
        state.transforms.scale = 1.0;
        let mut draw = |levels: HitLevels| {
            let mut clocks = GeneratorClocks::default();
            // No movers, so that only the pattern reacts.
            state.movers.0.clear();
            clocks.advance(&state, levels, 1.0, 1.0);
            let (sources, surfaces, _) = build_export_frame(&state, 0.0, &clocks.live.settled());
            let stage = GpuStageConfig::full_viewport(SIZE, SIZE);
            gpu.render_headless_rgba8(&sources, [SIZE, SIZE], &surfaces, &stage)
                .unwrap()
        };
        let quiet = draw([0.0; 4]);
        // How far from the middle the light is that each part adds.
        let [bass, mids, highs] = [1, 2, 3].map(|part| {
            let mut levels = [0.0; 4];
            levels[part] = 1.0;
            let (mut sum, mut light) = (0.0, 0.0);
            for (i, (a, b)) in quiet.chunks(4).zip(draw(levels).chunks(4)).enumerate() {
                let (x, y) = (i as u32 % SIZE, i as u32 / SIZE);
                let [x, y] = [x, y].map(|v| f64::from(v) - f64::from(SIZE) / 2.0);
                let change = difference(a, b);
                sum += change * x.hypot(y);
                light += change;
            }
            assert!(light > 0.0, "nothing reacts to {part}");
            sum / light
        });
        println!("bass {bass:.0}, mids {mids:.0}, highs {highs:.0} pixels from the middle");
        assert!(bass > mids * 1.3 && mids > highs * 1.3);
    }

    #[test]
    fn patterns_know_how_fast_the_room_goes_by() {
        let mut state = AppState::default();
        let mut clocks = GeneratorClocks::default();
        state.generator.param3 = 100.0;
        // Overall speed at three times the usual.
        clocks.advance(&state, [0.0; 4], 0.3, 0.1);
        assert!(
            (clocks.live.pace - 6.0).abs() < 1e-3,
            "{}",
            clocks.live.pace
        );
        let (sources, ..) = build_export_frame(&state, 0.0, &clocks.live);
        assert!((sources[0].visualizer.gen_pace - 6.0).abs() < 1e-3);
        // Frozen, it stays.
        clocks.advance(&state, [0.0; 4], 0.0, 0.1);
        assert!((clocks.live.pace - 6.0).abs() < 1e-3);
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
            let (sources, surfaces, _) = build_export_frame(&state, 0.0, &Motion::default());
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
            let (sources, surfaces, _) = build_export_frame(&state, 0.0, &Motion::default());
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
        clocks.advance(&state, [0.0; 4], 0.0, 0.016);
        state.transforms.x = 80.0;
        clocks.advance(&state, [0.0; 4], 0.0, 0.016);

        let live_x = |clocks: &GeneratorClocks| {
            let pulse = PulseTracker::default();
            let frame = build_frame(&state, &pulse, 0.0, clocks, [64, 64], None);
            frame.sources[0].visualizer.translate_x
        };
        let x = live_x(&clocks);
        assert!(x > 0.0 && x < 15.0, "it is at {x}");
        assert_eq!(live_x(&clocks.settled()), 80.0);

        let (sources, ..) = build_export_frame(&state, 0.0, &clocks.live.settled());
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
        clocks.advance(&state, [0.0; 4], 1.0, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).clock.time).collect();
        assert_eq!((clocks.live.clock.time, times), (0.0, vec![1.0, 0.0]));

        // The main visual moves, and the still look stays still.
        state.generator.is_animated = true;
        state.generator.param3 = 100.0;
        clocks.advance(&state, [0.0; 4], 1.0, 1.0);
        let times: Vec<f32> = keys.iter().map(|key| clocks.get(key).clock.time).collect();
        assert_eq!((clocks.live.clock.time, times), (2.0, vec![2.0, 0.0]));
    }

    #[test]
    fn detail_speed_and_color_shift_do_something_on_every_pattern() {
        const SIZE: u32 = 128;
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        // Growing takes many minutes without a graphics card, as on GitHub.
        let is_slow = !gpu.has_graphics_card();
        let grows = |pattern| {
            matches!(
                pattern,
                GeneratorType::Ferrofluid
                    | GeneratorType::FerroInk
                    | GeneratorType::LightShow
                    | GeneratorType::Filament
                    | GeneratorType::IceDye
                    | GeneratorType::Bark
                    | GeneratorType::Poi
                    | GeneratorType::Whip
            )
        };
        let mut grown_with = None;
        let mut draw = |pattern, detail: f64, hue: f64, secs: f32| {
            let mut state = AppState::default();
            state.generator.generator_type = pattern;
            state.generator.param2 = detail;
            // Some patterns grow from frame to frame. Another detail starts a new one, and another color is
            // looked at while it stands still.
            let grows = grows(pattern);
            state.generator.is_animated = !(grows && hue != 0.0);
            state.color.hue = hue;
            let mut clocks = GeneratorClocks::default();
            if grows && grown_with.replace(detail) != Some(detail) {
                gpu.forget_growth();
            }
            let frames = match state.generator.is_animated && grows {
                true => (secs * 30.0) as u32,
                false => 1,
            };
            let mut last = Vec::new();
            for _ in 0..frames {
                let step = secs / frames as f32;
                clocks.advance(&state, [0.0; 4], step, step);
                let live = clocks.live.settled();
                let (sources, surfaces, _) = build_export_frame(&state, 0.0, &live);
                let stage = GpuStageConfig::full_viewport(SIZE, SIZE);
                last = gpu
                    .render_headless_rgba8(&sources, [SIZE, SIZE], &surfaces, &stage)
                    .unwrap();
            }
            last
        };
        for pattern in [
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
        ] {
            if is_slow && grows(pattern) {
                println!("{pattern:?} skipped, as there is no graphics card");
                continue;
            }
            let normal = draw(pattern, 50.0, 0.0, 1.0);
            for (what, other) in [
                ("a color shift", draw(pattern, 50.0, 0.3, 1.0)),
                ("time", draw(pattern, 50.0, 0.0, 3.0)),
                ("less detail", draw(pattern, 5.0, 0.0, 1.0)),
                ("more detail", draw(pattern, 95.0, 0.0, 1.0)),
            ] {
                let change = difference(&normal, &other);
                println!("{pattern:?} {what}: {change:.1}");
                assert!(
                    change > 3.0,
                    "{what} hardly changes {pattern:?}: {change:.1}"
                );
            }
        }
    }
}
