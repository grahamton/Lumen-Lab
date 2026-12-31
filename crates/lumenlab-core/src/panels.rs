//! The panels around the picture: which exist, which are open, and what each one controls.

use serde::{Deserialize, Deserializer, Serialize};

use crate::movers::{Mover, Movers};
use crate::state::{
    AppState, CanvasShape, GeneratorType, SymmetryState, SymmetryType, TilingState, TilingType,
    WarpState, WarpType,
};

/// The buttons above the faders of a panel, as (button id, name, help id, value). The panels and
/// the AI tools both read them from here.
type Choice<T> = (&'static str, &'static str, &'static str, T);

/// `None` is Mirror off.
pub const MIRROR_CHOICES: [Choice<Option<SymmetryType>>; 4] = [
    ("mirror-off", "Off", "symmetry.enabled", None),
    (
        "mirror-on",
        "Slices",
        "symmetry.radial",
        Some(SymmetryType::Radial),
    ),
    (
        "mirror-side",
        "Side",
        "symmetry.side",
        Some(SymmetryType::MirrorX),
    ),
    (
        "mirror-top",
        "Top",
        "symmetry.top",
        Some(SymmetryType::MirrorY),
    ),
];

pub const BEND_CHOICES: [Choice<WarpType>; 3] = [
    ("warp-none", "Off", "warp.none", WarpType::None),
    ("warp-polar", "Tunnel", "warp.polar", WarpType::Polar),
    ("warp-log", "Vortex", "warp.log-polar", WarpType::LogPolar),
];

pub const REPEAT_CHOICES: [Choice<TilingType>; 4] = [
    ("tile-none", "Off", "tiling.type", TilingType::None),
    ("tile-p1", "Grid", "tiling.grid", TilingType::P1),
    ("tile-p2", "Flip", "tiling.flip", TilingType::P2),
    ("tile-p4m", "Mirrored", "tiling.mirrored", TilingType::P4m),
];

pub const DRIFT_CHOICES: [Choice<bool>; 2] = [
    ("motion-still", "Off", "motion.still", false),
    ("motion-drift-btn", "Drift", "motion.drift", true),
];

/// A panel that can be closed and brought back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelId {
    Source,
    Music,
    Looks,
    Output,
    PatternFiles,
    Pattern,
    Mirror,
    Bend,
    Repeat,
    Place,
    Color,
    Finish,
    Motion,
}

impl PanelId {
    /// Beside the picture.
    pub const SIDES: [Self; 5] = [
        Self::Source,
        Self::Music,
        Self::Looks,
        Self::Output,
        Self::PatternFiles,
    ];

    /// The row below the picture.
    pub const CONSOLE: [Self; 8] = [
        Self::Pattern,
        Self::Mirror,
        Self::Bend,
        Self::Repeat,
        Self::Place,
        Self::Color,
        Self::Finish,
        Self::Motion,
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::SIDES.into_iter().chain(Self::CONSOLE)
    }

    /// Output and Pattern files are only opened when somebody asks for them.
    fn is_in_layouts(self) -> bool {
        !matches!(self, Self::Output | Self::PatternFiles)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Source => "Source",
            Self::Music => "Music",
            Self::Looks => "Looks",
            Self::Output => "Output",
            Self::PatternFiles => "Pattern files",
            Self::Pattern => "Pattern",
            Self::Mirror => "Mirror",
            Self::Bend => "Bend",
            Self::Repeat => "Repeat",
            Self::Place => "Place",
            Self::Color => "Color",
            Self::Finish => "Finish",
            Self::Motion => "Motion",
        }
    }

    /// Its faders, as `(section, setting)`.
    pub fn params(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Pattern => &[
                ("generator", "param1"),
                ("generator", "param2"),
                ("generator", "param3"),
                ("generator", "texture"),
                ("generator", "spikes"),
                ("generator", "center"),
                ("generator", "shine"),
                ("generator", "palette"),
                ("generator", "orbit"),
                ("generator", "light"),
                ("generator", "walls"),
                ("generator", "room"),
                ("generator", "own1"),
                ("generator", "own2"),
                ("generator", "own3"),
                ("generator", "own4"),
                ("generator", "own5"),
                ("generator", "own6"),
                ("generator", "own7"),
                ("generator", "own8"),
                ("generator", "own9"),
                ("generator", "own10"),
                ("generator", "own11"),
                ("generator", "own12"),
                ("generator", "own13"),
                ("generator", "own14"),
                ("generator", "own15"),
                ("generator", "own16"),
            ],
            Self::Mirror => &[("symmetry", "slices"), ("symmetry", "offset")],
            Self::Bend => &[("displacement", "amp"), ("displacement", "freq")],
            Self::Repeat => &[("tiling", "scale")],
            Self::Place => &[
                ("transforms", "scale"),
                ("transforms", "rotation"),
                ("transforms", "x"),
                ("transforms", "y"),
            ],
            Self::Color => &[
                ("color", "hue"),
                ("color", "sat"),
                ("color", "light"),
                ("color", "posterize"),
                ("effects", "solarize"),
            ],
            Self::Finish => &[
                ("effects", "bloom"),
                ("effects", "chromaticAberration"),
                ("effects", "noise"),
                ("effects", "edgeDetect"),
            ],
            Self::Motion => &[("animation", "bpm")],
            Self::Source | Self::Music | Self::Looks | Self::Output | Self::PatternFiles => &[],
        }
    }

    /// The faders that do something with `pattern`. A picture or clip has no pattern to change.
    pub fn params_for(
        self,
        pattern: GeneratorType,
    ) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.params()
            .iter()
            .copied()
            .filter(move |setting| match setting {
                ("generator", param) => pattern.uses(param),
                _ => true,
            })
    }

    /// Faders shown for the current look. Hidden settings and movers are retained.
    pub fn params_for_scene<'a>(
        self,
        scene: &'a crate::state::SceneStateSnapshot,
    ) -> impl Iterator<Item = (&'static str, &'static str)> + 'a {
        self.params_for(scene.generator.generator_type)
            .filter(move |&(section, param)| {
                if section != "symmetry" {
                    return true;
                }
                let side_or_top = scene.symmetry.enabled
                    && scene.symmetry.symmetry_type != crate::state::SymmetryType::Radial;
                match param {
                    "slices" => !side_or_top,
                    "offset" => side_or_top,
                    _ => true,
                }
            })
    }

    /// Why a visible control currently has no effect.
    pub fn idle_reason(
        scene: &crate::state::SceneStateSnapshot,
        section: &str,
        param: &str,
    ) -> Option<&'static str> {
        match (section, param) {
            ("symmetry", "slices")
                if !scene.symmetry.enabled
                    || scene.symmetry.symmetry_type != crate::state::SymmetryType::Radial =>
            {
                Some("Mirror is not set to Slices")
            }
            ("displacement", "freq") if scene.displacement.amp <= 0.0 => Some("Wobble is zero"),
            ("tiling", "scale") if scene.tiling.tiling_type == TilingType::None => {
                Some("Repeat is off")
            }
            _ => None,
        }
    }

    /// Puts everything in this panel back to how "Start over" leaves it, in one step of Undo.
    pub fn reset(self, state: &mut AppState) {
        state.push_undo();
        for &(section, param) in self.params() {
            if let Some(value) = state.default_param_now(section, param) {
                state.set_numeric_param(section, param, value, false);
            }
        }
        state.with_active_scene_snapshot(|scene| {
            let movers = Movers::default();
            for (section, param) in self.params() {
                let path = format!("{section}.{param}");
                scene.movers.set(&path, movers.get(&path));
            }
            match self {
                Self::Mirror => scene.symmetry = SymmetryState::default(),
                Self::Bend => scene.warp = WarpState::default(),
                Self::Repeat => scene.tiling = TilingState::default(),
                Self::Color => scene.effects.invert = 0.0,
                Self::Motion => scene.movers.set_drift(false),
                _ => {}
            }
        });
        if self == Self::Finish {
            state.canvas.shape = CanvasShape::default();
        }
    }

    /// Whether it changes something now, also while it is closed.
    pub fn in_use(self, state: &AppState) -> bool {
        let scene = state.effective_authored_scene_state();
        let value =
            |section: &str, param: &str| state.get_numeric_param(section, param).unwrap_or(0.0);
        let changed = |section: &str, param: &str| {
            Some(value(section, param)) != state.default_param_now(section, param)
        };
        let any_changed = || {
            let mut params = self.params_for(scene.generator.generator_type);
            params.any(|(section, param)| {
                let mover = scene.mover(&format!("{section}.{param}"));
                // Without music, a hit moves nothing.
                let moves = mover.is_some_and(|mover| match mover {
                    Mover::Hit { .. } => state.audio.enabled,
                    Mover::Spin { .. } => true,
                });
                changed(section, param) || moves
            })
        };
        match self {
            Self::Source | Self::Looks | Self::PatternFiles => false,
            Self::Music => state.audio.enabled,
            Self::Output => state.projection.output_window_open,
            Self::Pattern | Self::Place => any_changed(),
            Self::Mirror => scene.symmetry.enabled,
            Self::Bend => scene.warp.warp_type != WarpType::None || scene.displacement.amp > 0.0,
            Self::Repeat => scene.tiling.tiling_type != TilingType::None,
            Self::Color => scene.effects.invert >= 50.0 || any_changed(),
            Self::Finish => {
                state.canvas.shape == CanvasShape::Circle
                    || (self.params().iter()).any(|&(section, param)| value(section, param) > 0.0)
            }
            Self::Motion => scene.movers.drifts() || changed("animation", "bpm"),
        }
    }
}

/// A set of panels for one kind of work. It never opens or closes Output and Pattern files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelLayout {
    Everything,
    Perform,
    Shape,
}

impl PanelLayout {
    pub const ALL: [Self; 3] = [Self::Everything, Self::Perform, Self::Shape];

    pub fn name(self) -> &'static str {
        match self {
            Self::Everything => "Everything",
            Self::Perform => "Perform",
            Self::Shape => "Shape",
        }
    }

    fn shows(self, id: PanelId) -> bool {
        use PanelId::*;
        match self {
            Self::Everything => id.is_in_layouts(),
            Self::Perform => matches!(id, Music | Looks | Place | Color | Motion),
            Self::Shape => matches!(id, Source | Pattern | Mirror | Bend | Repeat | Place),
        }
    }
}

/// The open panels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenPanels(Vec<PanelId>);

impl Default for OpenPanels {
    fn default() -> Self {
        let mut open = Self(Vec::new());
        open.pick(PanelLayout::Everything);
        open
    }
}

/// Skips panels this version does not know, so that a project from a newer one still opens.
impl<'de> Deserialize<'de> for OpenPanels {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let names = Vec::<serde_json::Value>::deserialize(deserializer)?;
        let known = names
            .into_iter()
            .filter_map(|n| serde_json::from_value(n).ok());
        Ok(Self(known.collect()))
    }
}

impl OpenPanels {
    pub fn has(&self, id: PanelId) -> bool {
        self.0.contains(&id)
    }

    pub fn set(&mut self, id: PanelId, open: bool) {
        self.0.retain(|other| *other != id);
        if open {
            self.0.push(id);
        }
    }

    pub fn pick(&mut self, layout: PanelLayout) {
        for id in PanelId::all() {
            if id.is_in_layouts() {
                self.set(id, layout.shows(id));
            }
        }
    }

    pub fn is(&self, layout: PanelLayout) -> bool {
        PanelId::all().all(|id| !id.is_in_layouts() || self.has(id) == layout.shows(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_visibility_reset_undo_and_saved_settings() {
        use crate::state::SymmetryType;
        let mut state = AppState::default();
        state.symmetry.enabled = true;
        state.symmetry.symmetry_type = SymmetryType::MirrorX;
        state.symmetry.offset = 0.37;
        state.with_active_scene_snapshot(|scene| {
            scene.movers.set("symmetry.offset", Some(Mover::SPIN))
        });
        for kind in [
            SymmetryType::MirrorX,
            SymmetryType::MirrorY,
            SymmetryType::Radial,
        ] {
            state.symmetry.symmetry_type = kind;
            let scene = state.effective_authored_scene_state();
            let params: Vec<_> = PanelId::Mirror.params_for_scene(&scene).collect();
            assert_eq!(
                params,
                vec![(
                    "symmetry",
                    if kind == SymmetryType::Radial {
                        "slices"
                    } else {
                        "offset"
                    }
                )]
            );
            let saved = serde_json::to_string(&scene).unwrap();
            let reopened: crate::SceneStateSnapshot = serde_json::from_str(&saved).unwrap();
            assert_eq!(reopened.symmetry.offset, 0.37);
            assert_eq!(reopened.movers.get("symmetry.offset"), Some(Mover::SPIN));
        }
        PanelId::Mirror.reset(&mut state);
        let reset = state.effective_authored_scene_state();
        assert_eq!(reset.symmetry.offset, 0.0);
        assert!(reset.movers.get("symmetry.offset").is_none());
        assert!(state.undo());
        let restored = state.effective_authored_scene_state();
        assert_eq!(restored.symmetry.offset, 0.37);
        assert_eq!(restored.movers.get("symmetry.offset"), Some(Mover::SPIN));
    }

    #[test]
    fn layouts_leave_output_alone_except_for_picture_only() {
        let mut open = OpenPanels::default();
        assert!(open.is(PanelLayout::Everything) && !open.has(PanelId::Output));
        open.set(PanelId::Output, true);
        for layout in PanelLayout::ALL {
            open.pick(layout);
            for other in PanelLayout::ALL {
                assert_eq!(open.is(other), other == layout);
            }
            assert!(open.has(PanelId::Output));
        }
    }

    #[test]
    fn open_panels_are_saved_and_unknown_ones_are_skipped() {
        let mut state = AppState::default();
        state.ui.open_panels.pick(PanelLayout::Perform);
        let saved = serde_json::to_value(&state.ui).unwrap();
        let ui: crate::UiState = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(ui.open_panels, state.ui.open_panels);

        let mut newer = saved.clone();
        newer["openPanels"] = serde_json::json!(["color", "fromTheFuture"]);
        let ui: crate::UiState = serde_json::from_value(newer).unwrap();
        assert!(ui.open_panels.has(PanelId::Color));

        let mut older = saved;
        older.as_object_mut().unwrap().remove("openPanels");
        let ui: crate::UiState = serde_json::from_value(older).unwrap();
        assert!(ui.open_panels.is(PanelLayout::Everything));
    }

    #[test]
    fn texture_is_a_setting_like_the_others_where_it_does_something() {
        let mut state = AppState::default();
        let texture = |state: &AppState| state.get_numeric_param("generator", "texture").unwrap();
        let pattern = |state: &mut AppState, pattern| {
            state.with_active_scene_snapshot(|scene| scene.generator.generator_type = pattern);
        };
        pattern(&mut state, GeneratorType::Gates);
        PanelId::Pattern.reset(&mut state);
        assert!(!PanelId::Pattern.in_use(&state));

        state.set_numeric_param("generator", "texture", 60.0, true);
        assert!(PanelId::Pattern.in_use(&state));
        let look = state.effective_authored_scene_state();
        assert!(look.can_move("generator.texture"));
        let saved = serde_json::to_string(&look).unwrap();
        let opened: crate::SceneStateSnapshot = serde_json::from_str(&saved).unwrap();
        assert_eq!(opened.generator.texture, 60.0);
        assert!(state.undo());
        assert_eq!(texture(&state), 0.0);
        assert!(state.redo());
        PanelId::Pattern.reset(&mut state);
        assert_eq!(texture(&state), 0.0);

        state.set_numeric_param("generator", "texture", 60.0, true);
        for (other, faders) in [
            (GeneratorType::Gates, 4),
            (GeneratorType::IceDye, 5),
            (GeneratorType::Plasma, 3),
            (GeneratorType::Ferrofluid, 6),
            (GeneratorType::None, 0),
        ] {
            pattern(&mut state, other);
            assert_eq!(PanelId::Pattern.params_for(other).count(), faders);
            let has_texture = matches!(other, GeneratorType::Gates | GeneratorType::IceDye);
            assert_eq!(PanelId::Pattern.in_use(&state), has_texture, "{other:?}");
            let look = state.effective_authored_scene_state();
            assert_eq!(look.can_move("generator.texture"), has_texture);
        }
    }

    #[test]
    fn a_panel_is_in_use_while_it_changes_the_picture() {
        let mut state = AppState::default();
        state.symmetry.enabled = false;
        state.effects.bloom = 0.0;
        state.effects.chromatic_aberration = 0.0;
        state.effects.noise = 0.0;
        for id in [PanelId::Mirror, PanelId::Color, PanelId::Finish] {
            assert!(!id.in_use(&state), "{id:?}");
        }
        state.symmetry.enabled = true;
        state.color.hue = 0.4;
        state.effects.bloom = 1.0;
        for id in [PanelId::Mirror, PanelId::Color, PanelId::Finish] {
            assert!(id.in_use(&state), "{id:?}");
        }
        assert!(!PanelId::Place.in_use(&state));
        state.movers.set("transforms.scale", Some(Mover::HIT));
        assert!(!PanelId::Place.in_use(&state), "hits nothing without music");
        state.audio.enabled = true;
        assert!(PanelId::Place.in_use(&state));
    }
}
