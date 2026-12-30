//! The built-in looks. They show the patterns that hear the music themselves.

use crate::movers::{HitPart, Movers};
use crate::state::{
    ColorState, EffectsState, GeneratorState, GeneratorType, SceneStateSnapshot, SymmetryState,
    SymmetryType, TransformsState,
};

/// Built-in look loaded on first launch and factory reset (`resetAll`).
pub const STARTER_PRESET_NAME: &str = "Paintbox Masks";

/// A built-in preset entry.
#[derive(Debug, Clone, PartialEq)]
pub struct BuiltinPreset {
    pub name: &'static str,
    pub state: SceneStateSnapshot,
}

/// A look of `pattern` with the picture itself standing still, as these patterns move with the
/// music by themselves.
fn look(
    name: &'static str,
    pattern: GeneratorType,
    glow: f64,
    change: impl FnOnce(&mut SceneStateSnapshot),
) -> BuiltinPreset {
    let mut state = SceneStateSnapshot {
        generator: GeneratorState {
            generator_type: pattern,
            ..GeneratorState::default()
        },
        effects: EffectsState {
            bloom: glow,
            ..EffectsState::default()
        },
        movers: Movers::only([]),
        ..SceneStateSnapshot::default()
    };
    change(&mut state);
    BuiltinPreset { name, state }
}

fn mirror(symmetry_type: SymmetryType, slices: u32) -> SymmetryState {
    SymmetryState {
        enabled: true,
        symmetry_type,
        slices,
        ..SymmetryState::default()
    }
}

/// Returns all built-in looks.
pub fn builtin_presets() -> Vec<BuiltinPreset> {
    use GeneratorType::{Bark, FerroInk, Ferrofluid, Filament, Gates, LightShow};
    use SymmetryType::{MirrorX, Radial};

    vec![
        look("Paintbox Masks", FerroInk, 0.2, |s| {
            s.generator.param1 = 35.0;
            s.generator.palette = 5.0;
            s.symmetry = mirror(MirrorX, 6);
        }),
        look("Black Crown", Ferrofluid, 0.15, |s| {
            s.generator.param1 = 55.0;
            s.generator.param2 = 60.0;
            s.generator.center = 70.0;
            s.generator.shine = 60.0;
            s.color = ColorState {
                sat: 1.1,
                light: 1.1,
                ..ColorState::default()
            };
            s.movers = Movers::only([("transforms.scale", HitPart::Bass, 8.0)]);
        }),
        look("Oil Lamp", LightShow, 0.0, |_| {}),
        look("Long Exposure", Filament, 0.2, |s| {
            s.generator.param1 = 40.0;
            s.generator.param2 = 60.0;
        }),
        look("Night Train", Gates, 0.4, |s| {
            s.generator.texture = 35.0;
        }),
        look("Ink Wells", FerroInk, 0.2, |s| {
            s.generator.param1 = 35.0;
        }),
        look("Magnet Garden", Ferrofluid, 0.3, |s| {
            s.generator.param1 = 65.0;
            s.generator.param2 = 80.0;
            s.generator.spikes = 65.0;
            s.generator.shine = 75.0;
            s.symmetry = mirror(Radial, 8);
            s.transforms = TransformsState {
                x: 40.0,
                y: 25.0,
                scale: 1.2,
                ..TransformsState::default()
            };
            s.color.hue = 0.42;
            s.color.light = 1.05;
            s.effects.chromatic_aberration = 0.2;
            s.movers = Movers::only([
                ("transforms.scale", HitPart::Bass, 12.0),
                ("transforms.rotation", HitPart::Mids, 10.0),
            ]);
        }),
        look("Rose Window", LightShow, 0.0, |s| {
            s.generator.param2 = 25.0;
            s.symmetry = mirror(Radial, 8);
            s.transforms.x = 30.0;
        }),
        look("Luna Moth", Filament, 0.3, |s| {
            s.generator.param1 = 60.0;
            s.generator.param2 = 85.0;
            s.symmetry = mirror(MirrorX, 6);
            s.color.hue = 0.45;
        }),
        look("Turquoise Hall", Gates, 0.3, |s| {
            s.generator.param1 = 30.0;
            s.generator.param2 = 80.0;
            s.color.hue = 0.5;
        }),
        look("Coral Reef", FerroInk, 0.2, |s| {
            s.generator.param1 = 45.0;
            s.generator.param2 = 80.0;
            s.generator.palette = 2.0;
            s.symmetry = mirror(Radial, 6);
            s.transforms.x = 25.0;
        }),
        look("Velvet Maze", Ferrofluid, 0.2, |s| {
            s.generator.param1 = 30.0;
            s.generator.param2 = 90.0;
            s.generator.spikes = 0.0;
            s.generator.center = 0.0;
            s.generator.shine = 100.0;
            s.color.hue = 0.8;
            s.color.sat = 0.85;
        }),
        look("Second Life", Bark, 0.0, |_| {}),
        look("Old Growth", Bark, 0.35, |s| {
            s.generator.param1 = 32.0;
            s.generator.param2 = 20.0;
            s.generator.param3 = 40.0;
            s.transforms.scale = 1.1;
            s.effects.noise = 0.24;
            // The fans breathe with the mids.
            s.movers = Movers::only([
                ("generator.param1", HitPart::Bass, 4.0),
                ("generator.param2", HitPart::Mids, 77.0),
                ("effects.noise", HitPart::Highs, 84.0),
            ]);
        }),
    ]
}

/// Finds a built-in preset by exact name.
pub fn find_builtin_preset(name: &str) -> Option<BuiltinPreset> {
    builtin_presets().into_iter().find(|p| p.name == name)
}

/// Returns the built-in preset at `index`.
pub fn builtin_preset_at(index: usize) -> Option<BuiltinPreset> {
    builtin_presets().into_iter().nth(index)
}

/// Number of built-in presets.
pub const BUILTIN_PRESET_COUNT: usize = 14;
