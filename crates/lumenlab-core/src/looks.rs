//! Names of looks, which look is showing, and the key of its picture.

use std::collections::HashSet;

use crate::pattern_files::content_key;
use crate::presets::builtin_presets;
use crate::state::{
    AppState, GeneratorType, SceneStateSnapshot, SnapshotRecord, SymmetryType, TilingType, WarpType,
};

/// Longest name that a look can have.
pub const LOOK_NAME_LENGTH: usize = 60;

/// Raise this when a shader change makes the pictures of looks out of date.
const STILL_VERSION: u8 = 1;

impl GeneratorType {
    /// The name of the pattern in the interface.
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "Picture",
            Self::Fibonacci => "Spiral",
            Self::Voronoi => "Cells",
            Self::Grid => "Grid",
            Self::Liquid => "Lava",
            Self::Plasma => "Plasma",
            Self::Fractal => "Fractal",
            Self::Gates => "Gates",
            Self::LightShow => "Liquid Light",
            Self::Ferrofluid => "Ferrofluid",
            Self::FerroInk => "Ink Channels",
            Self::Filament => "Filament",
            Self::IceDye => "Ice Dye",
            Self::Bark => "Under the Bark",
            Self::Poi => "Poi Flowers",
            Self::Whip => "Whip Dance",
            Self::File(_) => self.file().map_or("Unknown pattern", |file| file.name),
        }
    }
}

/// A name for a look from its settings, like "Lava tunnel, 6 slices". It has at most one detail,
/// the one that changes the picture most.
pub fn look_name(look: &SceneStateSnapshot) -> String {
    let pattern = look.generator.generator_type;
    let media = look.media.as_ref().filter(|m| !m.name.is_empty());
    let mut name = match media {
        Some(media) if pattern == GeneratorType::None => {
            let name = media.name.as_str();
            // Without the ending of the file.
            let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            let stem = if stem.is_empty() { name } else { stem };
            stem.chars().take(30).collect()
        }
        _ => pattern.name().to_string(),
    };
    name += match look.warp.warp_type {
        WarpType::None => "",
        WarpType::Polar => " tunnel",
        WarpType::LogPolar => " vortex",
    };
    let detail = if look.symmetry.enabled {
        match look.symmetry.symmetry_type {
            SymmetryType::Radial => format!("{:.0} slices", look.symmetry.slices),
            SymmetryType::MirrorX | SymmetryType::MirrorY => "mirrored".into(),
        }
    } else if look.tiling.tiling_type != TilingType::None {
        "repeated".into()
    } else if look.displacement.amp >= 10.0 {
        "wobbling".into()
    } else if look.effects.edge_detect >= 10.0 {
        "outlined".into()
    } else if look.effects.invert > 0.0 {
        "flipped colors".into()
    } else {
        return name;
    };
    format!("{name}, {detail}")
}

/// `name`, or with a number behind it if one of `taken` is called that. Capitals make no
/// difference, as looks are also found by name in any case.
fn free_name(name: String, taken: &HashSet<String>) -> String {
    let taken: HashSet<String> = taken.iter().map(|name| name.to_ascii_lowercase()).collect();
    let is_free = |name: &str| !taken.contains(&name.to_ascii_lowercase());
    if is_free(&name) {
        return name;
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|name| is_free(name))
        .unwrap_or(name)
}

/// Names the looks that have no name yet, such as those of older projects.
pub(crate) fn name_looks(looks: &mut [SnapshotRecord]) {
    let mut taken: HashSet<String> = looks.iter().map(|look| look.name.clone()).collect();
    for look in looks {
        if look.name.trim().is_empty() {
            look.name = free_name(look_name(&look.to_scene_snapshot()), &taken);
            taken.insert(look.name.clone());
        }
    }
}

/// The key of the picture of a look. The same settings always have the same key, whatever the look
/// is called.
pub fn still_key(look: &SceneStateSnapshot) -> u64 {
    let mut look = look.clone();
    // A picture may be in there as text, and only its id counts.
    let media = look.media.take().map(|media| media.id);
    let file = look.generator.generator_type.file();
    let mut settings = serde_json::to_string(&(STILL_VERSION, media, look)).unwrap_or_default();
    if let Some(file) = file {
        settings += &file.content_key().to_string();
    }
    content_key(&settings)
}

impl AppState {
    /// Names a look that was just saved, without a step of undo of its own. A name that is taken
    /// gets a number. Returns the name it got, or `None` if the name is empty or the look is gone.
    pub fn name_new_look(&mut self, id: &str, name: &str) -> Option<String> {
        let name: String = name.trim().chars().take(LOOK_NAME_LENGTH).collect();
        if name.is_empty() {
            return None;
        }
        let others = (self.snapshots.iter())
            .filter(|look| look.id != id)
            .map(|look| look.name.clone());
        // Not the name of a ready-made look either, so that a name means one look.
        let ready_made = builtin_presets().into_iter().map(|p| p.name.to_string());
        let name = free_name(name, &others.chain(ready_made).collect());
        let look = self.snapshots.iter_mut().find(|look| look.id == id)?;
        look.name.clone_from(&name);
        Some(name)
    }

    /// Gives a saved look another name, as one step of undo. An empty name is not used.
    pub fn rename_snapshot(&mut self, id: &str, name: &str) -> bool {
        let name: String = name.trim().chars().take(LOOK_NAME_LENGTH).collect();
        let is_new = (self.snapshots.iter()).any(|look| look.id == id && look.name != name);
        if name.is_empty() || !is_new {
            return false;
        }
        let step = self.take_step(crate::UndoStep::RenameSavedLook {
            id: id.to_string(),
            name,
        });
        self.history
            .push_explicit(step, crate::UndoHistory::now_ms());
        true
    }

    /// Whether the picture has all the settings of `look`, so that loading it would do nothing.
    pub fn is_showing(&self, look: &SceneStateSnapshot) -> bool {
        // First what is cheap and nearly always different.
        let now = match &self.scene_editor.draft_state {
            Some(draft) => (draft.generator, draft.color, draft.effects),
            None => (self.generator, self.color, self.effects),
        };
        if now != (look.generator, look.color, look.effects) {
            return false;
        }
        let now = self.effective_authored_scene_state();
        let mut loaded = now.clone();
        look.put_on(&mut loaded, look.has_media(), self.ui.lock_geometry);
        loaded == now
    }

    pub(crate) fn free_look_name(&self, look: &SceneStateSnapshot) -> String {
        let taken = self.snapshots.iter().map(|l| l.name.clone()).collect();
        free_name(look_name(look), &taken)
    }
}

impl SceneStateSnapshot {
    /// Whether the look brings its own picture or video along when it is loaded.
    pub fn has_media(&self) -> bool {
        self.media.is_some() || self.active_media_id.is_some()
    }

    /// Puts these settings on `target`, without where and how it is folded if `lock_geometry`.
    pub fn put_on(&self, target: &mut Self, apply_media: bool, lock_geometry: bool) {
        if !lock_geometry {
            target.transforms = self.transforms;
            target.symmetry = self.symmetry;
            target.warp = self.warp;
            target.tiling = self.tiling;
        }
        target.movers = if lock_geometry {
            target.movers.with_locked_geometry(&self.movers)
        } else {
            self.movers.clone()
        };
        target.displacement = self.displacement;
        target.color = self.color;
        target.effects = self.effects;
        target.generator = self.generator;
        if apply_media {
            target.media = self.media.clone();
            target.active_media_id = self
                .active_media_id
                .clone()
                .or_else(|| self.media.as_ref().map(|m| m.id.clone()));
        }
    }
}
