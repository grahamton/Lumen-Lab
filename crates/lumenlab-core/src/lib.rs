//! Core state, presets, animation, persistence, and projection math for Lumen Lab.

pub mod animator;
pub mod depth;
pub mod help_text;
pub mod history;
pub mod homography;
pub mod looks;
pub mod mask;
pub mod movers;
pub mod panels;
pub mod pattern_files;
pub mod persistence;
pub mod presets;
pub mod projection_sources;
pub mod scan;
pub mod state;
pub mod tempo;
pub mod ui_config;

pub use animator::{SnapshotAnimator, apply_easing, interpolate_state, lerp, lerp_angle};
pub use depth::{NO_DEPTH, depth_picture};
pub use help_text::{
    HELP_ENTRIES, HELP_SHORTCUTS, HelpEntry, IDLE_HELP, MIDI_LEARN_HELP, MIDI_UNAVAILABLE_HELP,
    get_help, get_help_for,
};
pub use history::{
    ShapesSnapshot, UNDO_COALESCE_MS, UNDO_LIMIT, UndoHistory, UndoSnapshot, UndoStep,
};
pub use homography::{
    GuideAxis, IDENTITY_3X3, IDENTITY_4X4, OutputRect, Point2D, apply_homography,
    apply_projective_matrix_4x4, bilinear_point, build_warp_guide_lines, build_warp_guide_polyline,
    clamp01, compute_homography, compute_projective_matrix_4x4, denormalize_viewport_point,
    get_output_rect, get_projection_target_points, get_rect_points, homography_to_f32, invert_3x3,
    mul_3x3, normalize_viewport_point, point_in_polygon, point_in_rect,
};
pub use looks::{LOOK_NAME_LENGTH, look_name, still_key};
pub use mask::{
    MASK_HEIGHT, MASK_WIDTH, MaskOp, PickKind, PixelMask, pick_for_surface, stage_to_projector,
};
pub use movers::{HitLevels, HitPart, MAX_SPIN, Mover, Movers, loops, movable_control, on_slider};
pub use panels::{
    BEND_CHOICES, DRIFT_CHOICES, MIRROR_CHOICES, OpenPanels, PanelId, PanelLayout, REPEAT_CHOICES,
};
pub use pattern_files::{
    FilePattern, OWN_FADERS, OWN_PARAMS, PATTERN_FILE_ENDING, PATTERN_FILE_MOST_BYTES, PatternId,
    PatternLook, PatternMemory, add_file_pattern, content_key, file_pattern, file_patterns,
    file_patterns_version, own_fader, remove_file_pattern,
};
pub use persistence::{
    PROJECT_DOCUMENT_VERSION, PersistedMidiState, PersistedState, PersistenceError,
    ProjectDocument, ProjectLayout, ProjectLookPresets, ProjectPayload, ProjectProjectionState,
    ProjectSources, SCHEMA_VERSION, STORAGE_FILENAME, StorageEnvelope, create_starter_state,
    default_storage_path, dehydrate_stored_media, export_project_document, export_project_json,
    import_project_document, import_project_json, load_storage_from_path, load_storage_from_str,
    merge_persisted_state, normalize_projection_sources_in_state, rehydrate_stored_media,
    save_storage_to_path, to_persisted_state,
};
pub use presets::{
    BUILTIN_PRESET_COUNT, BuiltinPreset, STARTER_PRESET_NAME, builtin_preset_at, builtin_presets,
    find_builtin_preset,
};
pub use projection_sources::{
    ProjectionSourceContext, SurfaceSourceDefinition, SurfaceSourceMeta,
    collect_projection_source_definitions, get_draft_aware_scene_state, get_projection_source_key,
    get_projection_surface_scene_state, get_projection_surface_source_definition,
    get_projection_surface_source_meta, get_renderable_projection_surfaces,
    get_visible_projection_surfaces, has_renderable_live_projection_surface,
    has_renderable_projection_surface, has_valid_projection_surface_source,
};
pub use scan::{ProjectorView, ScanAxis, ScanDecoder, ScanPlan, ScanStep, SceneScan};
pub use state::{
    AnimationMode, AnimationState, AppState, AudioMeters, AudioReactivity, AudioSource, AudioState,
    BlendMode, CanvasShape, CanvasState, ColorState, DisplacementState, EasingKind, EffectsState,
    ExportRequest, GeneratorState, GeneratorType, LookTransitionLength, MediaAsset, MediaKind,
    MidiInputInfo, MidiMessage, MidiState, PatternMode, PatternType, ProjectionProfile,
    ProjectionState, ProjectionSurface, RecordingState, SceneEditorMode, SceneEditorState,
    SceneOrigin, SceneRecord, SceneStateSnapshot, SnapshotRecord, SurfaceEditMode, SurfacePulse,
    SurfaceSourceMode, SymmetryState, SymmetryType, TilingState, TilingType, ToastMessage,
    TransformsState, UiState, UserPreset, WarpState, WarpType, get_midi_mapping_label,
};
pub use tempo::{BEATS_PER_BAR, Beat, NUDGE_SECS, Tempo, TempoAction};
pub use ui_config::{
    ALL_CONTROLS, ControlSpec, INK_PALETTES, POI_LIGHTS, WHIP_BOXES, format_control_value,
    format_control_value_for, get_control_spec, get_control_spec_by_path,
};
