//! Movers make a setting of a look move by itself. They add to the chosen value and never change
//! it, so undo and saved looks keep what was chosen.

use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, TAU};

use serde::{Deserialize, Serialize};

use crate::help_text::get_help_for;
use crate::pattern_files::own_fader;
use crate::state::SceneStateSnapshot;
use crate::ui_config::{ALL_CONTROLS, ControlSpec, get_control_spec_by_path};

/// Fastest spin, in degrees a second. Settings with two ends take a full turn to go there and back.
pub const MAX_SPIN: f64 = 50.0;

/// What part of the music a [`Mover::Hit`] follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HitPart {
    Kick,
    Bass,
    Mids,
    Highs,
}

/// How strongly each [`HitPart`] plays now, `0.0..=1.0`, in the order of the enum.
pub type HitLevels = [f64; 4];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Mover {
    /// Jumps with the music and rests between. `amount` goes from 0 to 100.
    Hit { part: HitPart, amount: f64 },
    /// Goes round forever, or up and back where the setting has two ends.
    Spin { speed: f64 },
}

impl Mover {
    pub const HIT: Self = Self::Hit {
        part: HitPart::Kick,
        amount: 20.0,
    };
    pub const SPIN: Self = Self::Spin { speed: 10.0 };

    pub fn is_spin(&self) -> bool {
        matches!(self, Self::Spin { .. })
    }

    /// Whether this moves a setting at `value` up. At an end there is only one way to go.
    pub fn goes_up(&self, spec: &ControlSpec, value: f64) -> bool {
        let up = match self {
            Self::Hit { .. } => true,
            Self::Spin { speed } => *speed >= 0.0,
        };
        // Up on the slider is down for the value where the slider is turned around.
        let up = up != spec.is_reversed();
        if loops(spec) {
            up
        } else if up {
            value < spec.max
        } else {
            value <= spec.min
        }
    }

    /// The value this moves to when it is furthest from the chosen `value`.
    pub fn far_end(&self, spec: &ControlSpec, value: f64) -> f64 {
        let up = self.goes_up(spec, value);
        match *self {
            Self::Hit { amount, .. } => {
                let part = amount.clamp(0.0, 100.0) / 100.0;
                match (spec.section, spec.param) {
                    ("transforms", "rotation") => value + part * FRAC_PI_2,
                    ("color", "hue") => value + part * 0.5,
                    // Feels the same at any zoom.
                    ("transforms", "scale") => value * (1.0 + part),
                    _ => {
                        let value = value.clamp(spec.min, spec.max);
                        let by = part * (spec.max - spec.min);
                        (value + if up { by } else { -by }).clamp(spec.min, spec.max)
                    }
                }
            }
            Self::Spin { .. } if loops(spec) => value + round(spec),
            Self::Spin { .. } if up => spec.max,
            Self::Spin { .. } => spec.min,
        }
    }

    /// Where the setting is now. `phase` is how far a spin has come, 1 for each round.
    pub fn moved(&self, spec: &ControlSpec, value: f64, phase: f64, levels: &HitLevels) -> f64 {
        let end = self.far_end(spec, value);
        let part = match *self {
            Self::Hit { part, .. } => levels[part as usize],
            Self::Spin { .. } if loops(spec) => phase,
            // Slows down softly at both ends.
            Self::Spin { .. } => (1.0 - (phase * TAU).cos()) / 2.0,
        };
        if part == 0.0 {
            return value;
        }
        let value = if loops(spec) || is_zoom(spec) {
            value
        } else {
            value.clamp(spec.min, spec.max)
        };
        if self.is_spin() && is_zoom(spec) {
            // Even steps of zoom look even when each is as much closer than the last.
            let from = value.max(spec.min);
            return from * (end / from).powf(part);
        }
        value + (end - value) * part
    }
}

fn is_zoom(spec: &ControlSpec) -> bool {
    spec.section == "transforms" && spec.param == "scale"
}

/// Whether the two ends of the setting look the same, so that it can go round.
pub fn loops(spec: &ControlSpec) -> bool {
    matches!(
        (spec.section, spec.param),
        ("transforms", "rotation") | ("color", "hue")
    )
}

/// How far a looping setting goes to be back where it was. The range of the rotation is rounded.
fn round(spec: &ControlSpec) -> f64 {
    if spec.section == "transforms" {
        TAU
    } else {
        spec.max - spec.min
    }
}

/// The place on the slider that shows `value`.
pub fn on_slider(spec: &ControlSpec, value: f64) -> f64 {
    if loops(spec) && !(spec.min..=spec.max).contains(&value) {
        let round = round(spec);
        (value + round / 2.0).rem_euclid(round) - round / 2.0
    } else {
        value.clamp(spec.min, spec.max)
    }
}

/// The movers of a look by setting, such as `transforms.scale`. One for each setting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Movers(pub BTreeMap<String, Mover>);

impl Movers {
    /// Just these hits, as setting, part of the music and amount.
    pub fn only<const N: usize>(hits: [(&str, HitPart, f64); N]) -> Self {
        let hit =
            |(path, part, amount): (&str, _, _)| (path.to_string(), Mover::Hit { part, amount });
        Self(hits.map(hit).into())
    }
}

impl Default for Movers {
    /// Gentle, musical default reactivity: subtle bass breath on zoom, organic mids swell on
    /// pattern complexity, and warm glow shimmer on highs. Looks saved before movers get these.
    fn default() -> Self {
        let hit = |part, amount| Mover::Hit { part, amount };
        Self(
            [
                ("transforms.scale", hit(HitPart::Bass, 12.0)),
                ("generator.param1", hit(HitPart::Mids, 12.0)),
                ("effects.bloom", hit(HitPart::Highs, 20.0)),
            ]
            .map(|(path, mover)| (path.to_string(), mover))
            .into(),
        )
    }
}

/// The settings that "Slow drift" spins, and how fast.
const DRIFT: [(&str, f64); 2] = [("transforms.rotation", 3.0), ("transforms.x", 4.0)];

impl Movers {
    /// Whether everything that "Slow drift" moves is spinning.
    pub fn drifts(&self) -> bool {
        (DRIFT.iter()).all(|(path, _)| self.get(path).is_some_and(|mover| mover.is_spin()))
    }

    pub fn set_drift(&mut self, on: bool) {
        for (path, speed) in DRIFT {
            let spins = self.get(path).is_some_and(|mover| mover.is_spin());
            if spins != on {
                self.set(path, on.then_some(Mover::Spin { speed }));
            }
        }
    }

    pub fn get(&self, path: &str) -> Option<Mover> {
        self.0.get(path).copied()
    }

    pub fn set(&mut self, path: &str, mover: Option<Mover>) {
        match mover {
            Some(mover) => self.0.insert(path.to_string(), mover),
            None => self.0.remove(path),
        };
    }

    /// The movers of `new`, keeping these on the settings that "lock geometry" protects.
    pub fn with_locked_geometry(&self, new: &Self) -> Self {
        let locked = |path: &str| {
            (path.split('.').next())
                .is_some_and(|s| matches!(s, "transforms" | "symmetry" | "warp" | "tiling"))
        };
        let kept = self.0.iter().filter(|(path, _)| locked(path));
        let taken = new.0.iter().filter(|(path, _)| !locked(path));
        Self(
            kept.chain(taken)
                .map(|(path, mover)| (path.clone(), *mover))
                .collect(),
        )
    }
}

/// The range of a setting that movers can move: those of a look, not of the whole app.
pub fn movable_control(path: &str) -> Option<&'static ControlSpec> {
    get_control_spec_by_path(path).filter(|spec| !matches!(spec.section, "animation" | "audio"))
}

impl SceneStateSnapshot {
    /// The numeric setting `section.param` of this look.
    /// Whether the setting `path` can have a mover. Patterns that hear the music get bright with
    /// it, and a moving Solarize would turn those parts dark. A setting of one pattern only moves there.
    pub fn can_move(&self, path: &str) -> bool {
        let pattern = self.generator.generator_type;
        movable_control(path).is_some()
            && !(path == "effects.solarize" && pattern.hears_music())
            && path
                .strip_prefix("generator.")
                .is_none_or(|param| param.starts_with("param") || pattern.uses(param))
    }

    /// The names of what each part of the music moves in this look.
    pub fn moved_by_music(&self) -> Vec<(HitPart, Vec<&'static str>)> {
        let pattern = self.generator.generator_type;
        [HitPart::Kick, HitPart::Bass, HitPart::Mids, HitPart::Highs]
            .into_iter()
            .map(|part| {
                let hits = |path: &str| {
                    matches!(self.mover(path), Some(Mover::Hit { part: p, .. }) if p == part)
                };
                let mut names: Vec<_> = (ALL_CONTROLS.iter())
                    .filter(|spec| hits(&spec.path()))
                    .map(|spec| get_help_for(&spec.path(), pattern).map_or(spec.label, |h| h.name))
                    .collect();
                // The kick counts as bass there (`bridge.rs`).
                if pattern.hears_music() {
                    names.push("the pattern");
                }
                (part, names)
            })
            .filter(|(_, names)| !names.is_empty())
            .collect()
    }

    /// The mover that moves the setting `path` now.
    pub fn mover(&self, path: &str) -> Option<Mover> {
        self.movers.get(path).filter(|_| self.can_move(path))
    }

    pub fn numeric_param(&self, section: &str, param: &str) -> Option<f64> {
        Some(match (section, param) {
            ("transforms", "x") => self.transforms.x,
            ("transforms", "y") => self.transforms.y,
            ("transforms", "scale") => self.transforms.scale,
            ("transforms", "rotation") => self.transforms.rotation,
            ("symmetry", "slices") => self.symmetry.slices as f64,
            ("symmetry", "offset") => self.symmetry.offset,
            ("displacement", "amp") => self.displacement.amp,
            ("displacement", "freq") => self.displacement.freq,
            ("tiling", "scale") => self.tiling.scale,
            ("generator", "param1") => self.generator.param1,
            ("generator", "param2") => self.generator.param2,
            ("generator", "param3") => self.generator.param3,
            ("generator", "texture") => self.generator.texture,
            ("generator", "spikes") => self.generator.spikes,
            ("generator", "center") => self.generator.center,
            ("generator", "shine") => self.generator.shine,
            ("generator", "palette") => self.generator.palette,
            ("generator", "orbit") => self.generator.orbit,
            ("generator", "light") => self.generator.light,
            ("generator", "walls") => self.generator.walls,
            ("generator", "room") => self.generator.room,
            ("color", "hue") => self.color.hue,
            ("color", "sat") => self.color.sat,
            ("color", "light") => self.color.light,
            ("color", "posterize") => self.color.posterize,
            ("effects", "edgeDetect") => self.effects.edge_detect,
            ("effects", "invert") => self.effects.invert,
            ("effects", "solarize") => self.effects.solarize,
            ("effects", "bloom") => self.effects.bloom,
            ("effects", "chromaticAberration") => self.effects.chromatic_aberration,
            ("effects", "noise") => self.effects.noise,
            ("generator", param) => self.generator.own[own_fader(param)?],
            _ => return None,
        })
    }

    /// Returns whether there is such a setting.
    pub fn set_numeric_param(&mut self, section: &str, param: &str, val: f64) -> bool {
        match (section, param) {
            ("transforms", "x") => self.transforms.x = val,
            ("transforms", "y") => self.transforms.y = val,
            ("transforms", "scale") => self.transforms.scale = val,
            ("transforms", "rotation") => self.transforms.rotation = val,
            ("symmetry", "slices") => self.symmetry.slices = val.round().max(1.0) as u32,
            ("symmetry", "offset") => self.symmetry.offset = val,
            ("displacement", "amp") => self.displacement.amp = val,
            ("displacement", "freq") => self.displacement.freq = val,
            ("tiling", "scale") => self.tiling.scale = val,
            ("generator", "param1") => self.generator.param1 = val,
            ("generator", "param2") => self.generator.param2 = val,
            ("generator", "param3") => self.generator.param3 = val,
            ("generator", "texture") => self.generator.texture = val,
            ("generator", "spikes") => self.generator.spikes = val,
            ("generator", "center") => self.generator.center = val,
            ("generator", "shine") => self.generator.shine = val,
            ("generator", "palette") => self.generator.palette = val,
            ("generator", "orbit") => self.generator.orbit = val,
            ("generator", "light") => self.generator.light = val,
            ("generator", "walls") => self.generator.walls = val,
            ("generator", "room") => self.generator.room = val,
            ("color", "hue") => self.color.hue = val,
            ("color", "sat") => self.color.sat = val,
            ("color", "light") => self.color.light = val,
            ("color", "posterize") => self.color.posterize = val,
            ("effects", "edgeDetect") => self.effects.edge_detect = val,
            ("effects", "invert") => self.effects.invert = val,
            ("effects", "solarize") => self.effects.solarize = val,
            ("effects", "bloom") => self.effects.bloom = val,
            ("effects", "chromaticAberration") => self.effects.chromatic_aberration = val,
            ("effects", "noise") => self.effects.noise = val,
            ("generator", param) => match own_fader(param) {
                Some(at) => self.generator.own[at] = val,
                None => return false,
            },
            _ => return false,
        }
        true
    }
}
