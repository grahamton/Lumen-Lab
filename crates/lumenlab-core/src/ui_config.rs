//! Parameter range specifications and value formatters matching `src/config/uiConfig.js`
//! and `src/config/helpText.js`.

/// Specification for a single numeric slider / knob parameter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlSpec {
    pub section: &'static str,
    pub param: &'static str,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub label: &'static str,
}

impl ControlSpec {
    /// Returns `"{section}.{param}"`.
    pub fn path(&self) -> String {
        format!("{}.{}", self.section, self.param)
    }

    /// Whether the slider goes from `max` to `min`. "Fewer colors" does more the lower it is, so that
    /// its left end is off like that of every other slider.
    pub fn is_reversed(&self) -> bool {
        self.section == "color" && self.param == "posterize"
    }

    /// From a value to its place on the slider, and back.
    pub fn flip(&self, value: f64) -> f64 {
        if self.is_reversed() {
            self.min + self.max - value
        } else {
            value
        }
    }

    /// Quantizes a normalized `0.0..=1.0` value (e.g. from MIDI) into this control's range.
    /// Integer steps snap to whole steps; fractional steps stay smooth (matching `useStore.js`).
    pub fn denormalize(&self, normal_value: f64) -> f64 {
        let mut val = self.min + (self.max - self.min) * normal_value;
        if self.step.fract() == 0.0 && self.step != 0.0 {
            val = self
                .max
                .min(self.min + ((val - self.min) / self.step).round() * self.step);
        }
        self.flip(val)
    }

    /// Normalizes a control value into `0.0..=1.0`, clamped.
    pub fn normalize(&self, value: f64) -> f64 {
        let span = self.max - self.min;
        if span.abs() < f64::EPSILON {
            return 0.0;
        }
        ((self.flip(value) - self.min) / span).clamp(0.0, 1.0)
    }
}

/// The sets of inks in Ink Channels. Their colors are in `PALETTES` (`ink.rs` in `lumenlab-gpu`).
pub const INK_PALETTES: [&str; 6] = ["Candy", "Lava", "Reef", "Neon", "Bone", "Paintbox"];

/// How the lights in Poi Flowers can shine, in the order of `Light` (`poi.rs` in `lumenlab-gpu`).
pub const POI_LIGHTS: [&str; 4] = ["Dashes", "Steady", "Blink", "Stutter"];

/// What the box in Whip Dance can be, in the order of `BoxKind` (`whip.rs` in `lumenlab-gpu`).
pub const WHIP_BOXES: [&str; 3] = ["Edges", "Moving", "None"];

/// All parameter control definitions, mostly from `src/config/uiConfig.js`
/// (rotation range `±3.14` intentionally matches the JS value rather than `PI`).
#[allow(clippy::approx_constant)]
pub const ALL_CONTROLS: &[ControlSpec] = &[
    // transforms
    ControlSpec {
        section: "transforms",
        param: "scale",
        min: 0.1,
        max: 5.0,
        step: 0.01,
        label: "Zoom",
    },
    ControlSpec {
        section: "transforms",
        param: "rotation",
        min: -3.14,
        max: 3.14,
        step: 0.01,
        label: "Angle",
    },
    ControlSpec {
        section: "transforms",
        param: "x",
        min: -100.0,
        max: 100.0,
        step: 1.0,
        label: "Position X",
    },
    ControlSpec {
        section: "transforms",
        param: "y",
        min: -100.0,
        max: 100.0,
        step: 1.0,
        label: "Position Y",
    },
    // generator
    ControlSpec {
        section: "generator",
        param: "param1",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Complexity",
    },
    ControlSpec {
        section: "generator",
        param: "param2",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Detail",
    },
    ControlSpec {
        section: "generator",
        param: "param3",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Pattern Speed",
    },
    ControlSpec {
        section: "generator",
        param: "texture",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Texture",
    },
    ControlSpec {
        section: "generator",
        param: "spikes",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Spikes",
    },
    ControlSpec {
        section: "generator",
        param: "center",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Center",
    },
    ControlSpec {
        section: "generator",
        param: "shine",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Shine",
    },
    ControlSpec {
        section: "generator",
        param: "palette",
        min: 0.0,
        max: (INK_PALETTES.len() - 1) as f64,
        step: 1.0,
        label: "Palette",
    },
    ControlSpec {
        section: "generator",
        param: "orbit",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Orbit",
    },
    ControlSpec {
        section: "generator",
        param: "light",
        min: 0.0,
        max: (POI_LIGHTS.len() - 1) as f64,
        step: 1.0,
        label: "Light",
    },
    ControlSpec {
        section: "generator",
        param: "walls",
        min: 0.0,
        max: (WHIP_BOXES.len() - 1) as f64,
        step: 1.0,
        label: "Box",
    },
    ControlSpec {
        section: "generator",
        param: "room",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Box Size",
    },
    // The faders of a pattern from a file
    ControlSpec {
        section: "generator",
        param: "own1",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 1",
    },
    ControlSpec {
        section: "generator",
        param: "own2",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 2",
    },
    ControlSpec {
        section: "generator",
        param: "own3",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 3",
    },
    ControlSpec {
        section: "generator",
        param: "own4",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 4",
    },
    ControlSpec {
        section: "generator",
        param: "own5",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 5",
    },
    ControlSpec {
        section: "generator",
        param: "own6",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 6",
    },
    ControlSpec {
        section: "generator",
        param: "own7",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 7",
    },
    ControlSpec {
        section: "generator",
        param: "own8",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 8",
    },
    ControlSpec {
        section: "generator",
        param: "own9",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 9",
    },
    ControlSpec {
        section: "generator",
        param: "own10",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 10",
    },
    ControlSpec {
        section: "generator",
        param: "own11",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 11",
    },
    ControlSpec {
        section: "generator",
        param: "own12",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 12",
    },
    ControlSpec {
        section: "generator",
        param: "own13",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 13",
    },
    ControlSpec {
        section: "generator",
        param: "own14",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 14",
    },
    ControlSpec {
        section: "generator",
        param: "own15",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 15",
    },
    ControlSpec {
        section: "generator",
        param: "own16",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Fader 16",
    },
    // displacement
    ControlSpec {
        section: "displacement",
        param: "amp",
        min: 0.0,
        max: 200.0,
        step: 1.0,
        label: "Wobble",
    },
    ControlSpec {
        section: "displacement",
        param: "freq",
        min: 1.0,
        max: 50.0,
        step: 0.5,
        label: "Ripples",
    },
    // tiling
    ControlSpec {
        section: "tiling",
        param: "scale",
        min: 1.0,
        max: 8.0,
        step: 0.5,
        label: "How Many",
    },
    // effects
    ControlSpec {
        section: "effects",
        param: "bloom",
        min: 0.0,
        max: 3.0,
        step: 0.1,
        label: "Glow",
    },
    ControlSpec {
        section: "effects",
        param: "chromaticAberration",
        min: 0.0,
        max: 1.0,
        step: 0.01,
        label: "Color Split",
    },
    ControlSpec {
        section: "effects",
        param: "noise",
        min: 0.0,
        max: 1.0,
        step: 0.01,
        label: "Film Grain",
    },
    ControlSpec {
        section: "effects",
        param: "solarize",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Solarize",
    },
    ControlSpec {
        section: "effects",
        param: "edgeDetect",
        min: 0.0,
        max: 100.0,
        step: 1.0,
        label: "Edges",
    },
    // color
    ControlSpec {
        section: "color",
        param: "hue",
        min: -1.0,
        max: 1.0,
        step: 0.01,
        label: "Color Shift",
    },
    ControlSpec {
        section: "color",
        param: "sat",
        min: 0.0,
        max: 2.0,
        step: 0.05,
        label: "Saturation",
    },
    ControlSpec {
        section: "color",
        param: "light",
        min: 0.0,
        max: 2.0,
        step: 0.05,
        label: "Brightness",
    },
    ControlSpec {
        section: "color",
        param: "posterize",
        min: 2.0,
        max: 33.0,
        step: 1.0,
        label: "Fewer Colors",
    },
    // symmetry
    ControlSpec {
        section: "symmetry",
        param: "slices",
        min: 2.0,
        max: 32.0,
        step: 1.0,
        label: "Mirror Slices",
    },
    ControlSpec {
        section: "symmetry",
        param: "offset",
        min: -1.0,
        max: 1.0,
        step: 0.01,
        label: "Center Offset",
    },
    // animation
    ControlSpec {
        section: "animation",
        param: "bpm",
        min: 20.0,
        max: 200.0,
        step: 1.0,
        label: "Overall Speed",
    },
    // audio
    ControlSpec {
        section: "audio",
        param: "sensitivity",
        min: 0.0,
        max: 3.0,
        step: 0.05,
        label: "Hit Strength",
    },
    ControlSpec {
        section: "audio",
        param: "bass",
        min: 0.0,
        max: 2.0,
        step: 0.05,
        label: "Bass",
    },
    ControlSpec {
        section: "audio",
        param: "mid",
        min: 0.0,
        max: 2.0,
        step: 0.05,
        label: "Mids",
    },
    ControlSpec {
        section: "audio",
        param: "high",
        min: 0.0,
        max: 2.0,
        step: 0.05,
        label: "Highs",
    },
];

/// Looks up a control spec by section and parameter name.
pub fn get_control_spec(section: &str, param: &str) -> Option<&'static ControlSpec> {
    ALL_CONTROLS
        .iter()
        .find(|spec| spec.section == section && spec.param == param)
}

/// Looks up a control spec by dot-delimited path (e.g. `"transforms.scale"`).
pub fn get_control_spec_by_path(path: &str) -> Option<&'static ControlSpec> {
    let (section, param) = path.split_once('.')?;
    get_control_spec(section, param)
}

/// Formats a numeric control value for display next to sliders and knobs,
/// matching `formatControlValue` in `src/config/helpText.js`.
pub fn format_control_value(section: &str, param: &str, value: f64, step: f64) -> String {
    if section == "transforms" && param == "rotation" {
        let deg = (value * (180.0 / std::f64::consts::PI)).round() as i64;
        return format!("{deg}°");
    }
    if section == "color" && param == "posterize" {
        if value >= 33.0 {
            return "Off".to_string();
        }
        return format!("{}", value.round() as i64);
    }
    if section == "generator" && param == "palette" {
        let at = value.round().clamp(0.0, (INK_PALETTES.len() - 1) as f64);
        return INK_PALETTES[at as usize].to_string();
    }
    if section == "generator" && param == "light" {
        let at = value.round().clamp(0.0, (POI_LIGHTS.len() - 1) as f64);
        return POI_LIGHTS[at as usize].to_string();
    }
    if section == "generator" && param == "walls" {
        let at = value.round().clamp(0.0, (WHIP_BOXES.len() - 1) as f64);
        return WHIP_BOXES[at as usize].to_string();
    }
    if section == "animation" && param == "bpm" {
        // 120 is the normal speed.
        return format!("{}x", (value / 1.2).round() / 100.0);
    }
    if step >= 1.0 {
        return format!("{}", value.round() as i64);
    }
    format!("{value:.2}")
}

/// Convenience formatter that looks up the control's configured `step`.
pub fn format_control_value_for(section: &str, param: &str, value: f64) -> String {
    let step = get_control_spec(section, param)
        .map(|spec| spec.step)
        .unwrap_or(0.01);
    format_control_value(section, param, value, step)
}
