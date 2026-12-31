//! Persistence, media deduplication, schema migration, and 100%-compatible JSON
//! project import/export (ported from `src/store/useStore.js`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::homography::{Point2D, get_output_rect, point_in_rect};
use crate::looks::name_looks;
use crate::movers::{HitPart, Mover, Movers};
use crate::presets::{STARTER_PRESET_NAME, find_builtin_preset};
use crate::state::{
    AnimationState, AppState, AudioMeters, AudioState, CanvasState, ColorState, DisplacementState,
    EffectsState, GeneratorState, GeneratorType, MediaAsset, PatternMode, PatternType,
    ProjectionProfile, ProjectionState, ProjectionSurface, RecordingState, SceneEditorState,
    SceneRecord, SceneStateSnapshot, SnapshotRecord, SurfaceSourceMode, SymmetryState, TilingState,
    TransformsState, UiState, UserPreset, WarpState, default_nudge_step, default_schema_version,
    default_true, deserialize_opt_string_or_number,
};

/// Current persisted storage schema version (matches `SCHEMA_VERSION` in `useStore.js`).
pub const SCHEMA_VERSION: u32 = 6;

/// Current exported project file format version (matches `PROJECT_DOCUMENT_VERSION`).
pub const PROJECT_DOCUMENT_VERSION: u32 = 1;

/// Filename for persisted autosave state on disk.
pub const STORAGE_FILENAME: &str = "lumen-storage.json";

#[derive(Debug, Error)]
pub enum PersistenceError {
    /// The saved state could not be read. `is_kept`: whether there is a copy of its file.
    #[error("{why}")]
    NotOpened {
        why: Box<PersistenceError>,
        is_kept: bool,
    },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Invalid or unrecognized Lumen Lab project document")]
    InvalidProjectDocument,
}

/// Returns the default OS app-data path for `lumen-storage.json`.
pub fn default_storage_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata)
                .join("LumenLab")
                .join(STORAGE_FILENAME);
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("LumenLab")
                .join(STORAGE_FILENAME);
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("LumenLab").join(STORAGE_FILENAME);
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("LumenLab")
                .join(STORAGE_FILENAME);
        }
    }
    PathBuf::from(STORAGE_FILENAME)
}

/// Zustand `persist` envelope (`{ "state": ..., "version": 0 }`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageEnvelope {
    pub state: PersistedState,
    #[serde(default)]
    pub version: u32,
}

/// Subset of `MidiState` persisted to `lumen-storage.json` (mappings only).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersistedMidiState {
    pub mappings: BTreeMap<String, String>,
}

/// Persisted state slice written by Zustand `partialize` into `lumen-storage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersistedState {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub media: Option<MediaAsset>,
    pub media_library: Vec<MediaAsset>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub active_media_id: Option<String>,
    pub transforms: TransformsState,
    pub symmetry: SymmetryState,
    pub warp: WarpState,
    pub displacement: DisplacementState,
    pub tiling: TilingState,
    pub generator: GeneratorState,
    pub color: ColorState,
    pub effects: EffectsState,
    pub movers: Movers,
    pub canvas: CanvasState,
    pub projection: ProjectionState,
    pub snapshots: Vec<SnapshotRecord>,
    pub scenes: Vec<SceneRecord>,
    pub user_presets: Vec<UserPreset>,
    pub audio: AudioState,
    pub animation: AnimationState,
    pub ui: UiState,
    pub midi: PersistedMidiState,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            media: None,
            media_library: Vec::new(),
            active_media_id: None,
            transforms: TransformsState::default(),
            symmetry: SymmetryState::default(),
            warp: WarpState::default(),
            displacement: DisplacementState::default(),
            tiling: TilingState::default(),
            generator: GeneratorState::default(),
            color: ColorState::default(),
            effects: EffectsState::default(),
            movers: Movers::default(),
            canvas: CanvasState::default(),
            projection: ProjectionState::default(),
            snapshots: Vec::new(),
            scenes: Vec::new(),
            user_presets: Vec::new(),
            audio: AudioState::default(),
            animation: AnimationState::default(),
            ui: UiState::default(),
            midi: PersistedMidiState::default(),
        }
    }
}

/// Creates the starter moving look shown on first launch and factory reset
/// (`"Paintbox Masks"` with a slow drift).
pub fn create_starter_state() -> AppState {
    let mut state = AppState::default();
    if let Some(preset) = find_builtin_preset(STARTER_PRESET_NAME) {
        state.apply_scene_state_snapshot(&preset.state, false, false);
    }
    state.movers.set_drift(true);
    state
}

/// Replaces inline `MediaAsset` entries that exist in `media_library` with
/// `{"id": "...", "libraryRef": true}` references so data URLs are stored only once.
pub fn dehydrate_stored_media(persisted: &mut PersistedState) {
    let library_ids: HashSet<String> = persisted
        .media_library
        .iter()
        .map(|entry| entry.id.clone())
        .collect();

    let to_ref = |media: &mut Option<MediaAsset>| {
        if let Some(asset) = media
            && library_ids.contains(&asset.id)
        {
            *asset = asset.as_library_ref();
        }
    };

    to_ref(&mut persisted.media);
    for snap in &mut persisted.snapshots {
        to_ref(&mut snap.media);
    }
    for scene in &mut persisted.scenes {
        to_ref(&mut scene.state.media);
    }
    for preset in &mut persisted.user_presets {
        to_ref(&mut preset.state.media);
    }
}

/// Resolves `libraryRef: true` media pointers back to full `MediaAsset` objects and strips
/// ephemeral `blob:` URLs that cannot survive reloads.
pub fn rehydrate_stored_media(persisted: &mut PersistedState) {
    persisted
        .media_library
        .retain(|entry| !entry.src.starts_with("blob:"));

    let library_by_id: HashMap<String, MediaAsset> = persisted
        .media_library
        .iter()
        .map(|entry| (entry.id.clone(), entry.clone()))
        .collect();

    let from_ref = |media: &mut Option<MediaAsset>| {
        let Some(current) = media.take() else {
            return;
        };
        let resolved = if current.library_ref {
            library_by_id.get(&current.id).cloned()
        } else {
            Some(current)
        };
        *media = resolved.filter(|asset| !asset.src.starts_with("blob:"));
    };

    from_ref(&mut persisted.media);
    for snap in &mut persisted.snapshots {
        from_ref(&mut snap.media);
    }
    for scene in &mut persisted.scenes {
        from_ref(&mut scene.state.media);
    }
    for preset in &mut persisted.user_presets {
        from_ref(&mut preset.state.media);
    }

    if persisted.media.is_none() {
        persisted.active_media_id = None;
    }
}

/// Migrates visible surfaces using legacy `media` / `builtin` / `user` source modes into
/// deduplicated reusable `SceneRecord` entries (`sourceMode: "scene"`).
pub fn normalize_projection_sources_in_state(state: &mut AppState) {
    let mut seen_scene_keys: HashMap<String, String> = HashMap::new();
    let surface_count = state.projection.surfaces.len();

    for idx in 0..surface_count {
        let (visible, mode, source_id) = {
            let s = &state.projection.surfaces[idx];
            (s.visible, s.source_mode, s.source_id.clone())
        };
        if !visible {
            continue;
        }
        if !matches!(
            mode,
            SurfaceSourceMode::Media | SurfaceSourceMode::Builtin | SurfaceSourceMode::User
        ) {
            continue;
        }

        let source_key = format!("{}:{}", mode.as_str(), source_id);
        let scene_id = if let Some(existing_id) = seen_scene_keys.get(&source_key) {
            existing_id.clone()
        } else {
            let Some(record) = state.create_scene_record_from_source(mode, &source_id, None, None)
            else {
                continue;
            };
            let new_id = record.id.clone();
            seen_scene_keys.insert(source_key, new_id.clone());
            state.scenes.push(record);
            new_id
        };

        let surface = &mut state.projection.surfaces[idx];
        surface.source_mode = SurfaceSourceMode::Scene;
        surface.source_id = scene_id;
    }
}

/// Converts a live `AppState` into its partialized, media-dehydrated `PersistedState`.
pub fn to_persisted_state(state: &AppState) -> PersistedState {
    let mut projection = state.projection.clone();
    projection.output_window_open = false;
    projection.calibrating = false;
    projection.editing_surfaces = false;

    let mut audio = state.audio.clone();
    audio.meters = AudioMeters::default();

    let mut ui = state.ui.clone();
    ui.export_request = None;
    ui.midi_learn_active = false;
    ui.midi_learn_id = None;
    ui.storage_notice = None;
    ui.reset_notice = None;

    let mut persisted = PersistedState {
        schema_version: state.schema_version,
        media: state.media.clone(),
        media_library: state.media_library.clone(),
        active_media_id: state.active_media_id.clone(),
        transforms: state.transforms,
        symmetry: state.symmetry,
        warp: state.warp,
        displacement: state.displacement,
        tiling: state.tiling,
        generator: state.generator,
        color: state.color,
        effects: state.effects,
        movers: state.movers.clone(),
        canvas: state.canvas.clone(),
        projection,
        snapshots: state.snapshots.clone(),
        scenes: state.scenes.clone(),
        user_presets: state.user_presets.clone(),
        audio,
        animation: state.animation,
        ui,
        midi: PersistedMidiState {
            mappings: state.midi.mappings.clone(),
        },
    };
    dehydrate_stored_media(&mut persisted);
    persisted
}

/// Merges a loaded `PersistedState` into `current` (matching `mergePersistedState` in `useStore.js`).
///
/// - `stored == None`: starts first launch on `"Paintbox Masks"` with a slow drift, preserving `current`'s libraries.
/// - `schema_version != SCHEMA_VERSION`: resets live look while preserving `user_presets`, `snapshots`,
///   `scenes`, `media_library`, `midi.mappings`, and `projection.profiles`.
pub fn merge_persisted_state(stored: Option<PersistedState>, mut current: AppState) -> AppState {
    let Some(mut persisted) = stored else {
        let mut starter = create_starter_state();
        starter.user_presets = current.user_presets;
        starter.snapshots = current.snapshots;
        starter.scenes = current.scenes;
        starter.media_library = current.media_library;
        starter.midi = current.midi;
        return starter;
    };

    rehydrate_stored_media(&mut persisted);

    if persisted.schema_version != SCHEMA_VERSION {
        current.schema_version = SCHEMA_VERSION;
        current.user_presets = persisted.user_presets;
        current.snapshots = persisted.snapshots;
        current.scenes = persisted.scenes;
        current.media_library = persisted.media_library;
        current.midi.mappings = persisted.midi.mappings;
        current.projection.profiles = persisted.projection.profiles;
        current.ui.reset_notice =
            Some("Look reset after update; presets and library kept".to_string());
        normalize_projection_sources_in_state(&mut current);
        name_looks(&mut current.snapshots);
        return current;
    }

    current.schema_version = SCHEMA_VERSION;
    current.media = persisted.media.or(current.media);
    current.media_library = persisted.media_library;
    current.active_media_id = persisted.active_media_id.or(current.active_media_id);
    current.transforms = persisted.transforms;
    current.symmetry = persisted.symmetry;
    current.warp = persisted.warp;
    current.displacement = persisted.displacement;
    current.tiling = persisted.tiling;
    current.generator = persisted.generator;
    current.color = persisted.color;
    current.effects = persisted.effects;
    current.movers = persisted.movers;
    current.canvas = persisted.canvas;
    current.projection = ProjectionState {
        output_window_open: false,
        calibrating: false,
        editing_surfaces: false,
        ..persisted.projection
    };
    current.snapshots = persisted.snapshots;
    current.scenes = persisted.scenes;
    current.user_presets = persisted.user_presets;
    current.audio = persisted.audio;
    current.animation = persisted.animation;
    current.ui = persisted.ui;
    current.midi.mappings = persisted.midi.mappings;

    normalize_projection_sources_in_state(&mut current);
    name_looks(&mut current.snapshots);
    current
}

/// Atomically writes `state` in Zustand `{ state, version: 0 }` JSON format to `path`.
pub fn save_storage_to_path(state: &AppState, path: &Path) -> Result<(), PersistenceError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let envelope = StorageEnvelope {
        state: to_persisted_state(state),
        version: 0,
    };
    let json = serde_json::to_string_pretty(&envelope)?;

    let tmp_path = path.with_extension("json.tmp");
    fs::write(&tmp_path, json)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}

/// Loads `AppState` from `path` (accepts either Zustand `{ state, version }` or bare `PersistedState`).
/// Returns `create_starter_state()` if the file does not exist yet.
///
/// The next save writes over the file. So if not all of it could be read, a copy is kept beside it.
pub fn load_storage_from_path(path: &Path) -> Result<AppState, PersistenceError> {
    if !path.exists() {
        return Ok(merge_persisted_state(None, AppState::default()));
    }
    let loaded = fs::read_to_string(path)
        .map_err(PersistenceError::from)
        .and_then(|raw| load_storage_from_str(&raw));
    match loaded {
        Ok(mut state) => {
            if let Some(notice) = &mut state.ui.storage_notice {
                notice.push_str(match keep_copy(path) {
                    Ok(()) => " A copy of the old file is kept for a newer version.",
                    Err(_) => " The old file could not be copied.",
                });
            }
            Ok(state)
        }
        Err(why) => Err(PersistenceError::NotOpened {
            is_kept: keep_copy(path).is_ok(),
            why: Box::new(why),
        }),
    }
}

/// Copies a file to `<name>.old-1.json`, or the next free number. Never writes over another copy, and
/// does nothing if there is the same one already.
fn keep_copy(path: &Path) -> std::io::Result<()> {
    let bytes = fs::read(path)?;
    let mut number = 1;
    loop {
        let copy = path.with_extension(format!("old-{number}.json"));
        if !copy.exists() {
            return fs::write(copy, bytes);
        }
        if fs::read(copy)? == bytes {
            return Ok(());
        }
        number += 1;
    }
}

/// Patterns that this version does not have become `none`, as one of them would stop the whole file from
/// opening. Returns their names.
fn take_unknown_patterns(value: &mut Value) -> BTreeSet<String> {
    let mut unknown = BTreeSet::new();
    if let Some(pattern) = value.pointer_mut("/generator/type")
        && GeneratorType::deserialize(&*pattern).is_err()
    {
        let name = pattern
            .as_str()
            .map_or_else(|| pattern.to_string(), str::to_string);
        unknown.insert(name);
        *pattern = json!(GeneratorType::None);
    }
    match value {
        Value::Array(items) => {
            unknown.extend(items.iter_mut().flat_map(take_unknown_patterns));
        }
        Value::Object(items) => {
            unknown.extend(items.values_mut().flat_map(take_unknown_patterns));
        }
        _ => {}
    }
    unknown
}

/// Tells about patterns that this version does not have.
fn unknown_notice(unknown: &BTreeSet<String>) -> Option<String> {
    if unknown.is_empty() {
        return None;
    }
    let names: Vec<_> = unknown.iter().map(String::as_str).collect();
    Some(format!(
        "Some looks use a pattern that this version does not have: {}. They show no pattern here.",
        names.join(", ")
    ))
}

/// Line up corners were saved as `points`, relative to the whole output with its black bars. Now
/// they are `corners`, relative to the picture. The size of the output was not saved, so this
/// takes 16:9, as most projectors have. A picture of that shape has no bars and keeps its numbers.
fn upgrade_corners(holder: &mut Value) {
    const OUTPUT: [f64; 2] = [1920.0, 1080.0];
    let canvas = holder.get("canvas").cloned().unwrap_or_default();
    let canvas: CanvasState = serde_json::from_value(canvas).unwrap_or_default();
    let rect = get_output_rect(
        OUTPUT[0],
        OUTPUT[1],
        f64::from(canvas.width),
        f64::from(canvas.height),
        &canvas.aspect,
    );
    let upgrade = |saved: &mut Value| {
        let Some(saved) = saved.as_object_mut() else {
            return;
        };
        let Some(points) = saved.remove("points") else {
            return;
        };
        saved.entry("corners").or_insert_with(|| {
            match serde_json::from_value::<[Point2D; 4]>(points.clone()) {
                Ok(points) => json!(points.map(|p| {
                    point_in_rect(Point2D::new(p.x * OUTPUT[0], p.y * OUTPUT[1]), rect)
                })),
                Err(_) => points,
            }
        });
    };
    let Some(projection) = holder.get_mut("projection") else {
        return;
    };
    upgrade(projection);
    if let Some(profiles) = projection.get_mut("profiles").and_then(Value::as_array_mut) {
        profiles.iter_mut().for_each(upgrade);
    }
}

/// Brings a file up to date that was saved while there was "Wander" (`flux`) and a second, hidden
/// color split (`shift`), and while the music only moved a look a little.
fn upgrade_saved(root: &mut Value) {
    upgrade_corners(root);
    if let Some(layout) = root.get_mut("layout") {
        upgrade_corners(layout);
    }
    let Some(flux) = root.as_object_mut().and_then(|root| root.remove("flux")) else {
        return;
    };
    upgrade_looks(root);
    if flux["enabled"] == true {
        let look = if root.get("liveState").is_some_and(Value::is_object) {
            &mut root["liveState"]
        } else {
            root
        };
        let mut movers = serde_json::from_value(look["movers"].clone()).unwrap_or_default();
        Movers::set_drift(&mut movers, true);
        look["movers"] = json!(movers);
    }
}

fn upgrade_looks(value: &mut Value) {
    if let Some(effects) = value.get_mut("effects").and_then(Value::as_object_mut) {
        let shift = effects.remove("shift").and_then(|shift| shift.as_f64());
        let split = match shift.filter(|shift| *shift > 0.0) {
            Some(shift) => EffectsState::split_for_shift(shift),
            // More than this now slides whole copies apart.
            None => (effects.get("chromaticAberration"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .min(EffectsState::split_for_shift(0.0)),
        };
        effects.insert("chromaticAberration".into(), json!(split));
    }
    if let Some(movers) = value.get_mut("movers").and_then(Value::as_object_mut) {
        let new = Movers::default();
        for (old_path, part, amount, new_path) in [
            ("transforms.scale", HitPart::Bass, 10.0, "transforms.scale"),
            (
                "transforms.rotation",
                HitPart::Mids,
                5.0,
                "generator.param1",
            ),
            ("effects.solarize", HitPart::Highs, 25.0, "effects.bloom"),
        ] {
            if movers.get(old_path) == Some(&json!(Mover::Hit { part, amount })) {
                movers.remove(old_path);
                if let Some(replacement) = new.get(new_path) {
                    movers
                        .entry(new_path.to_string())
                        .or_insert_with(|| json!(replacement));
                }
            }
        }
    }
    match value {
        Value::Array(items) => items.iter_mut().for_each(upgrade_looks),
        Value::Object(items) => items.values_mut().for_each(upgrade_looks),
        _ => {}
    }
}

/// Parses persisted JSON string into a merged `AppState`.
pub fn load_storage_from_str(raw: &str) -> Result<AppState, PersistenceError> {
    let mut value: Value = serde_json::from_str(raw)?;
    if let Some(inner) = value.get_mut("state") {
        value = inner.take();
    }
    upgrade_saved(&mut value);
    let unknown = take_unknown_patterns(&mut value);
    let persisted: PersistedState = serde_json::from_value(value)?;
    let mut state = merge_persisted_state(Some(persisted), AppState::default());
    state.ui.storage_notice = unknown_notice(&unknown);
    Ok(state)
}

// ============================================================================
// Project Document Import / Export (`lumenlab-project` v1)
// ============================================================================

/// Stable projection subset saved in `.json` project files (omits session-only flags like
/// `outputWindowOpen`, `calibrating`, `editingSurfaces`, `selectedCorner`, `selectedMaskPoint`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectProjectionState {
    pub corners: Option<[Point2D; 4]>,
    #[serde(default = "default_true")]
    pub show_test_pattern: bool,
    #[serde(default = "default_nudge_step")]
    pub nudge_step: u32,
    pub pattern_mode: PatternMode,
    pub pattern_type: PatternType,
    pub profiles: Vec<ProjectionProfile>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub display_id: Option<String>,
    #[serde(default, deserialize_with = "deserialize_opt_string_or_number")]
    pub selected_surface_id: Option<String>,
    pub surfaces: Vec<ProjectionSurface>,
}

impl Default for ProjectProjectionState {
    fn default() -> Self {
        Self {
            corners: None,
            show_test_pattern: true,
            nudge_step: 1,
            pattern_mode: PatternMode::Off,
            pattern_type: PatternType::Grid,
            profiles: Vec::new(),
            display_id: None,
            selected_surface_id: None,
            surfaces: Vec::new(),
        }
    }
}

impl From<&ProjectionState> for ProjectProjectionState {
    fn from(p: &ProjectionState) -> Self {
        Self {
            corners: p.corners,
            show_test_pattern: p.show_test_pattern,
            nudge_step: p.nudge_step,
            pattern_mode: p.pattern_mode,
            pattern_type: p.pattern_type,
            profiles: p.profiles.clone(),
            display_id: p.display_id.clone(),
            selected_surface_id: p.selected_surface_id.clone(),
            surfaces: p.surfaces.clone(),
        }
    }
}

impl ProjectProjectionState {
    fn into_projection_state(self) -> ProjectionState {
        ProjectionState {
            calibrating: false,
            editing_surfaces: false,
            surface_edit_mode: ProjectionState::default().surface_edit_mode,
            corners: self.corners,
            selected_corner: 0,
            selected_mask_point: 0,
            show_test_pattern: self.show_test_pattern,
            nudge_step: self.nudge_step,
            blackout: false,
            pattern_mode: self.pattern_mode,
            pattern_type: self.pattern_type,
            profiles: self.profiles,
            display_id: self.display_id,
            output_window_open: false,
            selected_surface_id: self.selected_surface_id,
            surfaces: self.surfaces,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectLayout {
    pub canvas: CanvasState,
    pub projection: ProjectProjectionState,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSources {
    pub media_library: Vec<MediaAsset>,
    pub scenes: Vec<SceneRecord>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectLookPresets {
    pub user_presets: Vec<UserPreset>,
    pub snapshots: Vec<SnapshotRecord>,
}

/// Payload inside `lumenlab-project` v1, carrying both structured (`layout`, `sources`, `lookPresets`)
/// and flat mirror fields for 100% forward/backward compatibility with JS exports.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectPayload {
    pub layout: Option<ProjectLayout>,
    pub sources: Option<ProjectSources>,
    pub look_presets: Option<ProjectLookPresets>,
    pub live_state: Option<SceneStateSnapshot>,
    pub canvas: Option<CanvasState>,
    pub media_library: Option<Vec<MediaAsset>>,
    pub projection: Option<ProjectProjectionState>,
    pub snapshots: Option<Vec<SnapshotRecord>>,
    pub scenes: Option<Vec<SceneRecord>>,
    pub user_presets: Option<Vec<UserPreset>>,
    pub audio: Option<AudioState>,
    pub animation: Option<AnimationState>,
}

/// Top-level `.json` project export envelope matching `createProjectDocument` in `useStore.js`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDocument {
    #[serde(rename = "type")]
    pub doc_type: String,
    #[serde(default = "default_project_doc_version")]
    pub version: u32,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub exported_at: String,
    pub project: ProjectPayload,
}

fn default_project_doc_version() -> u32 {
    PROJECT_DOCUMENT_VERSION
}

fn format_utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date from Unix days (Howard Hinnant algorithm) for dependency-free ISO-8601.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.000Z")
}

/// Exports `state` into a `ProjectDocument` (always capturing root `liveState`, not an open draft).
pub fn export_project_document(state: &AppState) -> ProjectDocument {
    let layout = ProjectLayout {
        canvas: state.canvas.clone(),
        projection: ProjectProjectionState::from(&state.projection),
    };
    let sources = ProjectSources {
        media_library: state.media_library.clone(),
        scenes: state.scenes.clone(),
    };
    let look_presets = ProjectLookPresets {
        user_presets: state.user_presets.clone(),
        snapshots: state.snapshots.clone(),
    };

    let payload = ProjectPayload {
        layout: Some(layout.clone()),
        sources: Some(sources.clone()),
        look_presets: Some(look_presets.clone()),
        live_state: Some(state.live_scene_snapshot()),
        canvas: Some(layout.canvas),
        media_library: Some(sources.media_library),
        projection: Some(layout.projection),
        snapshots: Some(look_presets.snapshots),
        scenes: Some(sources.scenes),
        user_presets: Some(look_presets.user_presets),
        audio: Some(state.audio.clone()),
        animation: Some(state.animation),
    };

    ProjectDocument {
        doc_type: "lumenlab-project".to_string(),
        version: PROJECT_DOCUMENT_VERSION,
        schema_version: SCHEMA_VERSION,
        exported_at: format_utc_timestamp(),
        project: payload,
    }
}

/// Serializes `state` to pretty-printed project JSON.
pub fn export_project_json(state: &AppState) -> Result<String, PersistenceError> {
    Ok(serde_json::to_string_pretty(&export_project_document(
        state,
    ))?)
}

/// Imports a `ProjectDocument` into `state`, preserving non-project `ui` flags
/// (like `help_open`), clearing session/undo state, and normalizing legacy surface sources.
pub fn import_project_document(
    state: &mut AppState,
    doc: ProjectDocument,
) -> Result<(), PersistenceError> {
    if doc.doc_type != "lumenlab-project" {
        return Err(PersistenceError::InvalidProjectDocument);
    }
    apply_project_payload(state, doc.project);
    Ok(())
}

/// Imports either a `lumenlab-project` envelope JSON or a bare legacy project payload JSON.
pub fn import_project_json(state: &mut AppState, raw: &str) -> Result<(), PersistenceError> {
    let mut value: Value = serde_json::from_str(raw)?;
    let is_envelope = value
        .get("type")
        .and_then(|v| v.as_str())
        .is_some_and(|t| t == "lumenlab-project")
        && value.get("project").is_some();

    let mut payload = if is_envelope {
        value["project"].take()
    } else if value.get("liveState").is_some()
        || value.get("projection").is_some()
        || value.get("scenes").is_some()
        || value.get("mediaLibrary").is_some()
        || value.get("layout").is_some()
    {
        value
    } else {
        return Err(PersistenceError::InvalidProjectDocument);
    };
    upgrade_saved(&mut payload);
    let unknown = take_unknown_patterns(&mut payload);
    apply_project_payload(state, serde_json::from_value(payload)?);
    if let Some(notice) = unknown_notice(&unknown) {
        state.ui.storage_notice = Some(notice);
    }
    Ok(())
}

fn apply_project_payload(state: &mut AppState, project: ProjectPayload) {
    let live = project.live_state.unwrap_or_default();

    let (canvas, projection) = if let Some(layout) = project.layout {
        (layout.canvas, layout.projection.into_projection_state())
    } else {
        (
            project.canvas.unwrap_or_default(),
            project
                .projection
                .unwrap_or_default()
                .into_projection_state(),
        )
    };

    let (media_library, scenes) = if let Some(sources) = project.sources {
        (sources.media_library, sources.scenes)
    } else {
        (
            project.media_library.unwrap_or_default(),
            project.scenes.unwrap_or_default(),
        )
    };

    let (user_presets, snapshots) = if let Some(lp) = project.look_presets {
        (lp.user_presets, lp.snapshots)
    } else {
        (
            project.user_presets.unwrap_or_default(),
            project.snapshots.unwrap_or_default(),
        )
    };

    state.schema_version = SCHEMA_VERSION;
    state.media = live.media.clone();
    state.active_media_id = live
        .active_media_id
        .or_else(|| live.media.as_ref().map(|m| m.id.clone()));
    state.media_library = media_library;
    state.transforms = live.transforms;
    state.symmetry = live.symmetry;
    state.warp = live.warp;
    state.displacement = live.displacement;
    state.tiling = live.tiling;
    state.generator = live.generator;
    state.color = live.color;
    state.effects = live.effects;
    state.movers = live.movers;
    state.canvas = canvas;
    // A black picture stays black until it is wanted again.
    let blackout = state.projection.blackout;
    state.projection = projection;
    state.projection.blackout = blackout;
    state.snapshots = snapshots;
    state.scenes = scenes;
    state.scene_editor = SceneEditorState::default();
    state.user_presets = user_presets;
    state.animation = project.animation.unwrap_or_default();
    state.audio = project.audio.unwrap_or_default();
    state.recording = RecordingState::default();
    state.history.clear();
    state.ui.export_request = None;
    state.ui.reset_notice = None;

    normalize_projection_sources_in_state(state);
    name_looks(&mut state.snapshots);
}
