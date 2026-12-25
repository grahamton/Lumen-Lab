//! The built-in looks.

use crate::movers::{HitPart, Movers};
use crate::state::{
    ColorState, DisplacementState, EffectsState, GeneratorState, GeneratorType, SceneStateSnapshot,
    SymmetryState, TilingState, TilingType, TransformsState, WarpState, WarpType,
};

/// Built-in look loaded on first launch and factory reset (`resetAll`).
pub const STARTER_PRESET_NAME: &str = "Kaleido Bloom";

/// A built-in preset entry.
#[derive(Debug, Clone, PartialEq)]
pub struct BuiltinPreset {
    pub name: &'static str,
    pub state: SceneStateSnapshot,
}

/// Returns all built-in looks.
pub fn builtin_presets() -> Vec<BuiltinPreset> {
    vec![
        // 0: Neon Cortex
        BuiltinPreset {
            name: "Neon Cortex",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 0.8,
                    rotation: 0.78,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::Polar,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.0,
                    sat: 1.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.2,
                    chromatic_aberration: 0.8,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Fibonacci,
                    param1: 50.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 1: Cyber Void
        BuiltinPreset {
            name: "Cyber Void",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 8,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::LogPolar,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.5,
                    sat: 2.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.5,
                    chromatic_aberration: 0.6,
                    noise: 0.03,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Grid,
                    param1: 20.0,
                    param2: 20.0,
                    param3: 40.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 2: Liquid Gold
        BuiltinPreset {
            name: "Liquid Gold",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: false,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 120.0,
                    freq: 2.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::P2,
                    scale: 0.8,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.4,
                    sat: 1.2,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.0,
                    chromatic_aberration: 0.0,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Liquid,
                    param1: 30.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 3: Retro VHS
        BuiltinPreset {
            name: "Retro VHS",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.1,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: false,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 25.0,
                    freq: 3.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 12.0,
                    hue: 0.3,
                    sat: 1.2,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 0.8,
                    chromatic_aberration: 0.6,
                    noise: 0.15,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Plasma,
                    param1: 20.0,
                    param2: 80.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 4: Kaleido Bloom
        BuiltinPreset {
            name: "Kaleido Bloom",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 0.8,
                    rotation: 0.3,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 12,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::P4m,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.0,
                    sat: 1.2,
                    light: 1.6,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.6,
                    chromatic_aberration: 0.767,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Voronoi,
                    param1: 45.0,
                    param2: 100.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 5: Deep Sea
        BuiltinPreset {
            name: "Deep Sea",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: false,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 60.0,
                    freq: 1.5,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: -0.1,
                    sat: 1.4,
                    light: 0.9,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.5,
                    chromatic_aberration: 0.1,
                    noise: 0.05,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Liquid,
                    param1: 30.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 6: Rorschach Test
        BuiltinPreset {
            name: "Rorschach Test",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 0.6,
                    rotation: 1.57,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 2,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 150.0,
                    freq: 1.5,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 2.0,
                    hue: 0.0,
                    sat: 1.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 0.0,
                    chromatic_aberration: 0.0,
                    noise: 0.08,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Fibonacci,
                    param1: 10.0,
                    param2: 30.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 7: Dream Vapour
        BuiltinPreset {
            name: "Dream Vapour",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: false,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 60.0,
                    freq: 2.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::P1,
                    scale: 0.5,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.85,
                    sat: 0.55,
                    light: 1.25,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 0.5,
                    chromatic_aberration: 0.2,
                    noise: 0.03,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Plasma,
                    param1: 25.0,
                    param2: 30.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 8: Glitch Art
        BuiltinPreset {
            name: "Glitch Art",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: false,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 60.0,
                    freq: 3.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::P2,
                    scale: 0.5,
                },
                color: ColorState {
                    posterize: 4.0,
                    hue: 0.0,
                    sat: 1.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 80.0,
                    bloom: 0.0,
                    chromatic_aberration: 1.0,
                    noise: 0.2,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Grid,
                    param1: 15.0,
                    param2: 60.0,
                    param3: 20.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 9: Portal Tunnel
        BuiltinPreset {
            name: "Portal Tunnel",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 2.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::LogPolar,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.0,
                    sat: 1.2,
                    light: 1.2,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.5,
                    chromatic_aberration: 0.767,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Voronoi,
                    param1: 60.0,
                    param2: 100.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 10: Solar Flare
        BuiltinPreset {
            name: "Solar Flare",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 8,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 40.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.07,
                    sat: 2.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 2.0,
                    chromatic_aberration: 0.3,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Fibonacci,
                    param1: 40.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 11: Frost Spiral
        BuiltinPreset {
            name: "Frost Spiral",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.0,
                    rotation: 0.0,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 8,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 40.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.07,
                    sat: 2.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 100.0,
                    solarize: 0.0,
                    bloom: 2.0,
                    chromatic_aberration: 0.3,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Fibonacci,
                    param1: 40.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 12: Neon Orchid
        BuiltinPreset {
            name: "Neon Orchid",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 1.2,
                    rotation: 0.78,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 6,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::LogPolar,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.83,
                    sat: 2.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 2.0,
                    chromatic_aberration: 0.4,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Fibonacci,
                    param1: 50.0,
                    param2: 50.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 13: Prism Ripple
        BuiltinPreset {
            name: "Prism Ripple",
            state: SceneStateSnapshot {
                transforms: TransformsState {
                    x: 0.0,
                    y: 0.0,
                    scale: 0.7,
                    rotation: 0.2,
                },
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 8,
                    ..SymmetryState::default()
                },
                warp: WarpState {
                    warp_type: WarpType::None,
                },
                displacement: DisplacementState {
                    amp: 0.0,
                    freq: 1.0,
                },
                tiling: TilingState {
                    tiling_type: TilingType::None,
                    scale: 1.0,
                },
                color: ColorState {
                    posterize: 256.0,
                    hue: 0.0,
                    sat: 1.0,
                    light: 1.0,
                },
                effects: EffectsState {
                    edge_detect: 0.0,
                    invert: 0.0,
                    solarize: 0.0,
                    bloom: 1.2,
                    chromatic_aberration: 0.2,
                    noise: 0.0,
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Plasma,
                    param1: 60.0,
                    param2: 90.0,
                    param3: 50.0,
                    ..GeneratorState::default()
                },
                media: None,
                movers: Movers::default(),
                active_media_id: None,
            },
        },
        // 14: Black Crown
        BuiltinPreset {
            name: "Black Crown",
            state: SceneStateSnapshot {
                color: ColorState {
                    sat: 1.1,
                    light: 1.1,
                    ..ColorState::default()
                },
                effects: EffectsState {
                    bloom: 0.15,
                    ..EffectsState::default()
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Ferrofluid,
                    param1: 55.0,
                    param2: 60.0,
                    center: 70.0,
                    shine: 60.0,
                    ..GeneratorState::default()
                },
                movers: Movers::only([("transforms.scale", HitPart::Bass, 8.0)]),
                ..SceneStateSnapshot::default()
            },
        },
        // 15: Magnet Garden
        BuiltinPreset {
            name: "Magnet Garden",
            state: SceneStateSnapshot {
                symmetry: SymmetryState {
                    enabled: true,
                    slices: 8,
                    ..SymmetryState::default()
                },
                transforms: TransformsState {
                    x: 40.0,
                    y: 25.0,
                    scale: 1.2,
                    ..TransformsState::default()
                },
                color: ColorState {
                    hue: 0.42,
                    light: 1.05,
                    ..ColorState::default()
                },
                effects: EffectsState {
                    bloom: 0.3,
                    chromatic_aberration: 0.2,
                    ..EffectsState::default()
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Ferrofluid,
                    param1: 65.0,
                    param2: 80.0,
                    spikes: 65.0,
                    shine: 75.0,
                    ..GeneratorState::default()
                },
                movers: Movers::only([
                    ("transforms.scale", HitPart::Bass, 12.0),
                    ("transforms.rotation", HitPart::Mids, 10.0),
                ]),
                ..SceneStateSnapshot::default()
            },
        },
        // 16: Ink Wells
        BuiltinPreset {
            name: "Ink Wells",
            state: SceneStateSnapshot {
                effects: EffectsState {
                    bloom: 0.2,
                    ..EffectsState::default()
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::FerroInk,
                    param1: 35.0,
                    param2: 50.0,
                    ..GeneratorState::default()
                },
                // The ink moves with the music by itself, and the picture as a whole stands still.
                movers: Movers::only([]),
                ..SceneStateSnapshot::default()
            },
        },
        // 17: Long Exposure
        BuiltinPreset {
            name: "Long Exposure",
            state: SceneStateSnapshot {
                effects: EffectsState {
                    bloom: 0.2,
                    ..EffectsState::default()
                },
                generator: GeneratorState {
                    generator_type: GeneratorType::Filament,
                    param1: 40.0,
                    param2: 60.0,
                    ..GeneratorState::default()
                },
                // The threads move with the music by themselves.
                movers: Movers::only([]),
                ..SceneStateSnapshot::default()
            },
        },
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
pub const BUILTIN_PRESET_COUNT: usize = 18;
