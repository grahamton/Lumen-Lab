//! Comprehensive test suite porting assertions from:
//! - `src/store/useStore.test.js`
//! - `src/store/regressions.test.js`
//! - `src/store/midi.test.js`
//! - `src/hooks/useAnimator.test.js`
//! - `src/utils/projectionMapping.test.js`
//! - `src/utils/projectionSources.test.js`

use std::f64::consts::PI;
use std::time::{Duration, Instant};

use lumenlab_core::*;

fn assert_close(a: f64, b: f64, eps: f64) {
    assert!(
        (a - b).abs() <= eps,
        "expected {a} to be within {eps} of {b} (diff = {})",
        (a - b).abs()
    );
}

fn fresh_default_state() -> AppState {
    AppState::default()
}

// ============================================================================
// 1. Store Defaults, Updates, Reset, Lock Geometry, Fractal Generator
// ============================================================================

#[test]
fn initializes_with_expected_defaults() {
    let state = fresh_default_state();
    assert_eq!(state.schema_version, SCHEMA_VERSION);
    assert_eq!(state.transforms.scale, 1.0);
    assert!(!state.audio.enabled);
    assert!(state.media.is_none());
    assert!(state.media_library.is_empty());
    assert!(state.active_media_id.is_none());
    assert_eq!(state.ui.last_active_section, "geometry");
    assert!(!state.projection.is_on());
    assert!(!state.symmetry.enabled);
    assert!(!state.projection.calibrating);
    assert!(!state.projection.editing_surfaces);
    assert_eq!(state.projection.surface_edit_mode, SurfaceEditMode::Warp);
    assert!(state.projection.corners.is_none());
    assert_eq!(state.projection.selected_corner, 0);
    assert_eq!(state.projection.selected_mask_point, 0);
    assert!(state.projection.show_test_pattern);
    assert_eq!(state.projection.nudge_step, 1);
    assert!(!state.projection.blackout);
    assert_eq!(state.projection.pattern_mode, PatternMode::Off);
    assert_eq!(state.projection.pattern_type, PatternType::Grid);
    assert!(state.projection.profiles.is_empty());
    assert!(state.projection.selected_surface_id.is_none());
    assert!(state.projection.surfaces.is_empty());
    assert_eq!(
        state.ui.look_transition_length,
        LookTransitionLength::Instant
    );
}

#[test]
fn old_project_ui_settings_default_to_instant_look_transitions() {
    let mut persisted = serde_json::to_value(PersistedState::default()).unwrap();
    persisted["ui"]
        .as_object_mut()
        .unwrap()
        .remove("lookTransitionLength");

    let persisted: PersistedState = serde_json::from_value(persisted).unwrap();
    let state = merge_persisted_state(Some(persisted), AppState::default());
    assert_eq!(
        state.ui.look_transition_length,
        LookTransitionLength::Instant
    );
}

#[test]
fn updates_transforms_audio_and_effects() {
    let mut state = fresh_default_state();
    state.set_transforms(|t| {
        t.scale = 2.5;
        t.rotation = 45.0;
    });
    assert_eq!(state.transforms.scale, 2.5);
    assert_eq!(state.transforms.rotation, 45.0);

    state.audio.enabled = true;
    state.audio.sensitivity = 1.5;
    state.audio.reactivity = AudioReactivity {
        bass: 2.0,
        mid: 0.5,
        high: 1.0,
    };
    assert!(state.audio.enabled);
    assert_eq!(state.audio.sensitivity, 1.5);
    assert_eq!(state.audio.reactivity.bass, 2.0);
    assert_eq!(state.audio.reactivity.mid, 0.5);

    state.set_effects(|e| {
        e.bloom = 0.8;
        e.noise = 0.2;
    });
    assert_eq!(state.effects.bloom, 0.8);
    assert_eq!(state.effects.noise, 0.2);
}

#[test]
fn supports_all_generator_types() {
    let all = [
        ("none", GeneratorType::None, 0),
        ("fibonacci", GeneratorType::Fibonacci, 1),
        ("voronoi", GeneratorType::Voronoi, 2),
        ("grid", GeneratorType::Grid, 3),
        ("liquid", GeneratorType::Liquid, 4),
        ("plasma", GeneratorType::Plasma, 5),
        ("fractal", GeneratorType::Fractal, 6),
        ("gates", GeneratorType::Gates, 7),
        ("lightshow", GeneratorType::LightShow, 8),
        ("ferrofluid", GeneratorType::Ferrofluid, 9),
        ("ferroink", GeneratorType::FerroInk, 10),
        ("filament", GeneratorType::Filament, 11),
        ("icedye", GeneratorType::IceDye, 12),
        ("bark", GeneratorType::Bark, 13),
        ("poi", GeneratorType::Poi, 14),
        ("whip", GeneratorType::Whip, 15),
    ];
    for (wire, expected, idx) in all {
        let json = format!(r#"{{"type": "{wire}"}}"#);
        let parsed: GeneratorState = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.generator_type, expected);
        assert_eq!(parsed.generator_type.as_u32(), idx);
        assert_eq!(expected.as_str(), wire);
        let saved = serde_json::to_string(&parsed).unwrap();
        assert_eq!(
            serde_json::from_str::<GeneratorState>(&saved).unwrap(),
            parsed
        );
        assert!(parsed.is_animated);
        assert_eq!(parsed.param1, 50.0);
        // Looks from before there was Texture have none.
        assert_eq!(parsed.texture, 0.0);
        // Nor did they have Orbit and Light.
        assert_eq!((parsed.orbit, parsed.light), (0.0, 0.0));
        // The box of Whip Dance starts as large as the picture.
        assert_eq!((parsed.walls, parsed.room), (0.0, 100.0));
    }
}

#[test]
fn reset_all_restores_starter_look_and_reset_params_preserves_audio() {
    let mut state = fresh_default_state();
    state.set_transforms(|t| t.scale = 5.0);
    state.audio.enabled = true;

    state.reset_all();
    let starter = find_builtin_preset(STARTER_PRESET_NAME).unwrap();
    assert_eq!(state.transforms.scale, starter.state.transforms.scale);
    assert_eq!(
        state.generator.generator_type,
        starter.state.generator.generator_type
    );
    assert_eq!(state.color.hue, 0.0);
    assert!(state.movers.drifts());
    assert!(!state.audio.enabled);

    state.set_transforms(|t| t.scale = 5.0);
    state.audio.enabled = true;
    state.reset_params();
    assert_eq!(state.transforms.scale, 1.0);
    assert!(state.audio.enabled);
}

#[test]
fn lock_geometry_preserves_transforms_symmetry_warp_tiling_on_snapshot_load() {
    let mut state = fresh_default_state();
    state.transforms.scale = 2.75;
    state.symmetry.slices = 14;
    state.warp.warp_type = WarpType::Polar;
    state.tiling.tiling_type = TilingType::P2;
    state.ui.lock_geometry = true;

    let preset = find_builtin_preset("Velvet Maze").unwrap();
    state.load_snapshot(&preset.state, true);

    // Geometry locked
    assert_eq!(state.transforms.scale, 2.75);
    assert_eq!(state.symmetry.slices, 14);
    assert_eq!(state.warp.warp_type, WarpType::Polar);
    assert_eq!(state.tiling.tiling_type, TilingType::P2);
    // Color, effects, displacement, generator updated
    assert_eq!(state.color.hue, 0.8);
    assert_eq!(state.generator.generator_type, GeneratorType::Ferrofluid);
}

// ============================================================================
// 2. Projection Calibration, Profiles, Surfaces, Masks
// ============================================================================

#[test]
fn projection_calibration_profiles_and_surfaces_lifecycle() {
    let mut state = fresh_default_state();
    state.set_projection_calibrating(true);
    assert!(state.projection.is_on());
    state.set_projection_calibrating(false);
    assert!(!state.projection.is_on());

    let quad = [
        Point2D::new(0.12, 0.08),
        Point2D::new(0.88, 0.09),
        Point2D::new(0.9, 0.92),
        Point2D::new(0.1, 0.88),
    ];
    state.set_projection_corners(Some(quad));
    state.projection.selected_corner = 2;
    state.projection.pattern_mode = PatternMode::Replace;
    state.projection.pattern_type = PatternType::Crosshair;
    let profile_id = state.save_projection_profile("House Left").unwrap();
    assert_eq!(state.projection.profiles.len(), 1);

    state.reset_projection();
    assert!(state.projection.corners.is_none());
    assert_eq!(state.projection.selected_corner, 0);

    state.projection.pattern_mode = PatternMode::Off;
    state.projection.pattern_type = PatternType::Grid;
    assert!(state.apply_projection_profile(&profile_id));
    assert_eq!(state.projection.pattern_mode, PatternMode::Replace);
    assert_eq!(state.projection.pattern_type, PatternType::Crosshair);
    assert_close(state.projection.corners.unwrap()[0].x, 0.12, 1e-9);

    let s1 = state.add_projection_surface(Some("Main Wall".into()));
    assert_eq!(state.projection.surfaces.len(), 1);
    assert_eq!(
        state.projection.selected_surface_id.as_deref(),
        Some(s1.as_str())
    );

    let s2 = state.duplicate_projection_surface(&s1).unwrap();
    assert_eq!(state.projection.surfaces.len(), 2);
    assert_eq!(
        state.projection.selected_surface_id.as_deref(),
        Some(s2.as_str())
    );
    assert_eq!(state.projection.surfaces[0].mask_points.len(), 4);
    assert_eq!(
        state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Live
    );

    // Mask add / remove / reset
    assert!(state.add_projection_surface_mask_point(&s1, 1));
    assert_eq!(state.projection.surfaces[0].mask_points.len(), 5);
    assert!(state.remove_projection_surface_mask_point(&s1, 2));
    assert_eq!(state.projection.surfaces[0].mask_points.len(), 4);
    assert!(state.reset_projection_surface_mask(&s1));
    assert_eq!(state.projection.surfaces[0].mask_points.len(), 4);
    assert_eq!(
        state.projection.surfaces[0].mask_points[0],
        Point2D::new(0.0, 0.0)
    );
}

// ============================================================================
// 3. Media Library & Surface Source Repairs
// ============================================================================

#[test]
fn media_library_crud_and_surface_source_reset() {
    let mut state = fresh_default_state();
    state.add_media_asset(
        MediaAsset::new("asset-a", MediaKind::Image, "file:///a.png", "Alpha"),
        true,
    );
    state.add_media_asset(
        MediaAsset::new("asset-b", MediaKind::Video, "file:///b.mp4", "Beta"),
        false,
    );
    assert_eq!(state.media_library.len(), 2);
    assert_eq!(state.active_media_id.as_deref(), Some("asset-a"));
    assert_eq!(state.media.as_ref().unwrap().name, "Alpha");

    assert!(state.set_active_media_asset("asset-b"));
    assert_eq!(state.active_media_id.as_deref(), Some("asset-b"));
    assert_eq!(state.media.as_ref().unwrap().name, "Beta");

    state.rename_media_asset("asset-b", "Renamed Beta");
    assert_eq!(state.media_library[1].name, "Renamed Beta");
    assert_eq!(state.media.as_ref().unwrap().name, "Renamed Beta");

    // Bind surface directly to media asset-b, then remove asset-b -> resets to live.
    let sid = state.add_projection_surface(Some("Media Surface".into()));
    state.update_projection_surface(&sid, |s| {
        s.source_mode = SurfaceSourceMode::Media;
        s.source_id = "asset-b".to_string();
    });
    state.remove_media_asset("asset-b");
    assert_eq!(state.media_library.len(), 1);
    assert_eq!(state.active_media_id.as_deref(), Some("asset-a"));
    assert_eq!(
        state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Live
    );
    assert_eq!(state.projection.surfaces[0].source_id, "live");
}

#[test]
fn repairs_invalid_sources_and_forces_surfaces_live() {
    let mut state = fresh_default_state();
    state.projection.surfaces = vec![
        ProjectionSurface {
            id: "surface-1".into(),
            name: "Surface 1".into(),
            source_mode: SurfaceSourceMode::Media,
            source_id: "missing-asset".into(),
            ..ProjectionSurface::default()
        },
        ProjectionSurface {
            id: "surface-2".into(),
            name: "Surface 2".into(),
            source_mode: SurfaceSourceMode::Builtin,
            source_id: "0".into(),
            ..ProjectionSurface::default()
        },
    ];

    state.reset_invalid_projection_surface_sources(None);
    assert_eq!(
        state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Live
    );
    assert_eq!(
        state.projection.surfaces[1].source_mode,
        SurfaceSourceMode::Builtin
    );

    state.set_projection_surfaces_live();
    assert_eq!(
        state.projection.surfaces[1].source_mode,
        SurfaceSourceMode::Live
    );
}

// ============================================================================
// 4. Scenes, Draft-First Authoring & Shared-Scene Forking
// ============================================================================

#[test]
fn scenes_draft_authoring_shortcuts_and_shared_fork() {
    let mut state = fresh_default_state();
    let s1_id = state.add_projection_surface(Some("Scene Surface".into()));
    state.set_generator(|g| g.generator_type = GeneratorType::Plasma);
    let scene_id = state.save_scene("Scene A", true);

    assert_eq!(state.scenes.len(), 1);
    assert_eq!(
        state.scenes[0].state.generator.generator_type,
        GeneratorType::Plasma
    );
    assert_eq!(
        state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Scene
    );
    assert_eq!(state.projection.surfaces[0].source_id, scene_id);

    // Overwrite scene with Grid
    state.set_generator(|g| g.generator_type = GeneratorType::Grid);
    state.capture_scene_state(&scene_id);
    assert_eq!(
        state.scenes[0].state.generator.generator_type,
        GeneratorType::Grid
    );

    // Start editing scene while live is Voronoi
    state.set_generator(|g| g.generator_type = GeneratorType::Voronoi);
    assert!(state.start_scene_edit(&scene_id));
    assert_eq!(
        state.scene_editor.active_scene_id.as_deref(),
        Some(scene_id.as_str())
    );
    assert_eq!(state.scene_editor.mode, Some(SceneEditorMode::Library));
    assert!(!state.scene_editor.has_local_edits);
    assert_eq!(state.generator.generator_type, GeneratorType::Voronoi);

    // Edits target draft & scene in-place without mutating live
    state.set_generator(|g| g.generator_type = GeneratorType::Liquid);
    assert_eq!(
        state.scenes[0].state.generator.generator_type,
        GeneratorType::Liquid
    );
    assert!(state.scene_editor.has_local_edits);
    assert_eq!(state.generator.generator_type, GeneratorType::Voronoi);

    // Restore live ("DONE EDITING")
    assert!(state.stop_scene_edit(true));
    assert!(state.scene_editor.active_scene_id.is_none());
    assert_eq!(state.generator.generator_type, GeneratorType::Voronoi);

    // Apply draft to live ("USE ON MAIN")
    assert!(state.start_scene_edit(&scene_id));
    state.set_generator(|g| g.generator_type = GeneratorType::Fibonacci);
    assert!(state.stop_scene_edit(false));
    assert_eq!(state.generator.generator_type, GeneratorType::Fibonacci);

    // Shared scene auto-fork when authoring second surface
    let s2_id = state.add_projection_surface(Some("Scene Surface 2".into()));
    assert!(state.assign_scene_to_surface(&scene_id, Some(&s2_id)));
    let forked_id = state
        .author_projection_surface_scene(Some(&s2_id), false, None)
        .unwrap();
    assert_ne!(forked_id, scene_id);
    assert_eq!(state.scenes.len(), 2);
    assert_eq!(state.projection.surfaces[0].source_id, scene_id);
    assert_eq!(state.projection.surfaces[1].source_id, forked_id);
    assert_eq!(state.scene_editor.mode, Some(SceneEditorMode::Surface));
    assert_eq!(
        state.scene_editor.source_surface_id.as_deref(),
        Some(s2_id.as_str())
    );

    // Shortcut assignment for media/builtin/user creates reusable scenes
    state.stop_scene_edit(true);
    state.add_media_asset(
        MediaAsset::new("asset-a", MediaKind::Image, "file:///a.png", "Alpha"),
        false,
    );
    assert!(state.assign_projection_surface_source(
        Some(&s1_id),
        SurfaceSourceMode::Media,
        "asset-a",
        None
    ));
    assert_eq!(
        state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Scene
    );
    assert_eq!(state.scenes.last().unwrap().name, "Alpha Scene");
    assert_eq!(
        state.scenes.last().unwrap().state.generator.generator_type,
        GeneratorType::None
    );

    // Deleting a scene resets bound surfaces to live
    state.delete_scene(&forked_id);
    assert_eq!(
        state.projection.surfaces[1].source_mode,
        SurfaceSourceMode::Live
    );
}

// ============================================================================
// 5. Undo / Redo Coalescing & Draft Awareness (`regressions.test.js`)
// ============================================================================

#[test]
fn each_sweep_of_a_controller_stick_is_one_undo_step() {
    let mut state = AppState::default();
    let start = state.transforms.x;
    // Five seconds of holding the stick, a frame at a time, as the controller sends it.
    let sweep = |state: &mut AppState, from_ms: u64| {
        for frame in 0..300 {
            state.set_transforms_at(from_ms + frame * 16, |t| t.x += 0.1);
        }
        from_ms + 299 * 16
    };
    let end = sweep(&mut state, 10_000);
    let between = state.transforms.x;
    sweep(&mut state, end + UNDO_COALESCE_MS + 1);
    assert_eq!(state.history.undo_len(), 2);

    assert!(state.undo());
    assert_eq!(state.transforms.x, between);
    assert!(state.undo());
    assert_eq!(state.transforms.x, start);
}

#[test]
fn undo_redo_coalesces_within_750ms_and_splits_after_pause() {
    let mut state = fresh_default_state();
    let before = state.transforms.scale;

    // Rapid slider drag at t = 1000, 1050, 1100 -> 1 undo step
    state.set_transforms_at(1000, |t| t.scale = 2.0);
    state.set_transforms_at(1050, |t| t.scale = 2.5);
    state.set_transforms_at(1100, |t| t.scale = 3.0);
    assert_eq!(state.history.undo_len(), 1);

    assert!(state.undo());
    assert_eq!(state.transforms.scale, before);

    assert!(state.redo());
    assert_eq!(state.transforms.scale, 3.0);

    // Pause > 750ms creates separate undo steps
    state.history.clear();
    state.set_color_at(1000, |c| c.hue = 0.2);
    state.set_color_at(3000, |c| c.hue = 0.4);
    assert_eq!(state.history.undo_len(), 2);

    // Animation frames pass record_undo = false
    state.history.clear();
    let preset = builtin_preset_at(0).unwrap();
    state.load_snapshot(&preset.state, false);
    assert_eq!(state.history.undo_len(), 0);

    // 20-step cap
    for i in 0..30_u64 {
        state.set_transforms_at((i + 1) * 2000, |t| t.x = i as f64);
    }
    assert_eq!(state.history.undo_len(), UNDO_LIMIT);
}

// ============================================================================
// 6. Persistence, Media Dehydration, Schema Migration & Project JSON
// ============================================================================

#[test]
fn dehydrates_and_rehydrates_media_and_strips_blob_urls() {
    let image = MediaAsset::new(
        "media-1",
        MediaKind::Image,
        "data:image/png;base64,AAAA",
        "a.png",
    );
    let video = MediaAsset::new(
        "media-2",
        MediaKind::Video,
        "blob:http://localhost/123",
        "b.mp4",
    );

    let mut persisted = PersistedState {
        media: Some(image.clone()),
        media_library: vec![image.clone()],
        active_media_id: Some(image.id.clone()),
        snapshots: vec![SnapshotRecord {
            id: "1".into(),
            media: Some(image.clone()),
            ..SnapshotRecord::default()
        }],
        scenes: vec![SceneRecord {
            id: "s1".into(),
            name: "S1".into(),
            state: SceneStateSnapshot {
                media: Some(image.clone()),
                ..SceneStateSnapshot::default()
            },
            origin: None,
        }],
        user_presets: vec![UserPreset {
            id: "p1".into(),
            name: "P1".into(),
            state: SceneStateSnapshot {
                media: Some(image.clone()),
                ..SceneStateSnapshot::default()
            },
        }],
        ..PersistedState::default()
    };

    dehydrate_stored_media(&mut persisted);
    let json = serde_json::to_string(&persisted).unwrap();
    // Inline data URL appears exactly once (inside mediaLibrary).
    assert_eq!(json.matches(&image.src).count(), 1);
    assert!(persisted.snapshots[0].media.as_ref().unwrap().library_ref);

    let mut restored: PersistedState = serde_json::from_str(&json).unwrap();
    rehydrate_stored_media(&mut restored);
    assert_eq!(restored.media.as_ref(), Some(&image));
    assert_eq!(restored.snapshots[0].media.as_ref(), Some(&image));
    assert_eq!(restored.scenes[0].state.media.as_ref(), Some(&image));
    assert_eq!(restored.user_presets[0].state.media.as_ref(), Some(&image));

    // Blob videos dropped on rehydrate
    let mut blob_persisted = PersistedState {
        media: Some(video.as_library_ref()),
        media_library: vec![image.clone(), video],
        active_media_id: Some("media-2".into()),
        ..PersistedState::default()
    };
    rehydrate_stored_media(&mut blob_persisted);
    assert_eq!(blob_persisted.media_library, vec![image]);
    assert!(blob_persisted.media.is_none());
    assert!(blob_persisted.active_media_id.is_none());
}

#[test]
fn merge_persisted_state_handles_first_launch_and_schema_migration() {
    let current = fresh_default_state();
    let first_launch = merge_persisted_state(None, current.clone());
    assert!(first_launch.movers.drifts());
    assert_eq!(first_launch.user_presets, current.user_presets);

    let mut old = PersistedState {
        schema_version: 2,
        transforms: TransformsState {
            x: 9.0,
            y: 9.0,
            scale: 4.0,
            rotation: 90.0,
        },
        user_presets: vec![UserPreset {
            id: "1".into(),
            name: "Mine".into(),
            state: SceneStateSnapshot::default(),
        }],
        snapshots: vec![SnapshotRecord {
            id: "snap-1".into(),
            ..SnapshotRecord::default()
        }],
        media_library: vec![MediaAsset::new(
            "media-1",
            MediaKind::Image,
            "file:///a.png",
            "a.png",
        )],
        ..PersistedState::default()
    };
    old.midi
        .mappings
        .insert("1-cc-10".into(), "transforms.scale".into());

    let migrated = merge_persisted_state(Some(old), current.clone());
    assert_eq!(migrated.schema_version, SCHEMA_VERSION);
    assert_eq!(migrated.user_presets.len(), 1);
    assert_eq!(migrated.snapshots.len(), 1);
    assert_eq!(migrated.media_library.len(), 1);
    assert_eq!(
        migrated.midi.mappings.get("1-cc-10").map(String::as_str),
        Some("transforms.scale")
    );
    assert_eq!(migrated.transforms, current.transforms);
    assert!(migrated.ui.reset_notice.is_some());
}

#[test]
fn project_export_import_roundtrip_and_legacy_normalization() {
    let mut state = fresh_default_state();
    state.add_media_asset(
        MediaAsset::new("asset-a", MediaKind::Image, "file:///a.png", "Alpha"),
        false,
    );
    state.set_generator(|g| g.generator_type = GeneratorType::Plasma);
    state.add_projection_surface(Some("Project Surface".into()));
    let scene_id = state.save_scene("Scene A", true);
    state.save_user_preset("Preset A");
    state.start_scene_edit(&scene_id);
    state.set_generator(|g| g.generator_type = GeneratorType::Grid);

    let exported = export_project_document(&state);
    assert_eq!(exported.doc_type, "lumenlab-project");
    assert_eq!(
        exported
            .project
            .live_state
            .as_ref()
            .unwrap()
            .generator
            .generator_type,
        GeneratorType::Plasma
    );
    assert_eq!(
        exported.project.sources.as_ref().unwrap().scenes[0]
            .state
            .generator
            .generator_type,
        GeneratorType::Grid
    );

    // Ensure session-only flags are absent from exported projection JSON
    let json = export_project_json(&state).unwrap();
    let val: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(
        val["project"]["projection"]
            .get("outputWindowOpen")
            .is_none()
    );
    assert!(val["project"]["projection"].get("calibrating").is_none());

    let mut target = create_starter_state();
    target.ui.help_open = false;
    import_project_json(&mut target, &json).unwrap();
    assert_eq!(target.generator.generator_type, GeneratorType::Plasma);
    assert_eq!(target.media_library[0].name, "Alpha");
    assert_eq!(target.scenes.len(), 1);
    assert_eq!(target.user_presets.len(), 1);
    assert!(target.projection.is_on());
    assert!(!target.projection.output_window_open);
    assert!(!target.projection.calibrating);
    assert!(target.scene_editor.active_scene_id.is_none());
    assert!(!target.ui.help_open);

    // Legacy JS JSON with numeric IDs & un-normalized surface modes
    let legacy_json = r#"{
      "type": "lumenlab-project",
      "project": {
        "liveState": { "generator": { "type": "voronoi" } },
        "mediaLibrary": [{ "id": "asset-a", "type": "image", "src": "file:///a.png", "name": "Alpha" }],
        "projection": {
          "enabled": true,
          "surfaces": [
            { "id": "s1", "name": "Media Surface", "visible": true, "sourceMode": "media", "sourceId": "asset-a" },
            { "id": "s2", "name": "Preset Surface", "visible": true, "sourceMode": "builtin", "sourceId": 0 }
          ]
        },
        "userPresets": [{ "id": 101, "name": "Look A", "state": { "color": { "hue": 0.25 } } }],
        "snapshots": [{ "id": 1, "transforms": { "x": 1, "y": 2 } }]
      }
    }"#;
    let mut legacy_state = fresh_default_state();
    import_project_json(&mut legacy_state, legacy_json).unwrap();
    assert_eq!(legacy_state.scenes.len(), 2);
    assert_eq!(
        legacy_state.projection.surfaces[0].source_mode,
        SurfaceSourceMode::Scene
    );
    assert_eq!(
        legacy_state.projection.surfaces[1].source_mode,
        SurfaceSourceMode::Scene
    );
    assert_eq!(legacy_state.user_presets[0].id, "101");
    assert_eq!(legacy_state.snapshots[0].id, "1");
    assert_eq!(legacy_state.color.sat, 1.0); // defaulted cleanly
}

#[test]
fn ferrofluid_is_saved_and_older_looks_get_its_settings() {
    let crown = builtin_presets()
        .into_iter()
        .find(|preset| preset.name == "Black Crown")
        .unwrap()
        .state;
    let saved = serde_json::to_value(&crown).unwrap();
    let opened: SceneStateSnapshot = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(opened, crown);

    let mut older = saved;
    let generator = older["generator"].as_object_mut().unwrap();
    for setting in ["spikes", "center", "shine"] {
        assert!(generator.remove(setting).is_some());
    }
    let opened: SceneStateSnapshot = serde_json::from_value(older).unwrap();
    let generator = opened.generator;
    assert_eq!(
        [generator.spikes, generator.center, generator.shine],
        [50.0; 3]
    );
}

#[test]
fn older_ferro_ink_looks_keep_their_colors() {
    let mut look = builtin_presets()
        .into_iter()
        .find(|preset| preset.name == "Ink Wells")
        .unwrap()
        .state;
    look.generator.palette = 3.0;
    let mut saved = serde_json::to_value(&look).unwrap();
    let opened: SceneStateSnapshot = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(opened, look);

    let generator = saved["generator"].as_object_mut().unwrap();
    assert!(generator.remove("palette").is_some());
    let opened: SceneStateSnapshot = serde_json::from_value(saved).unwrap();
    assert_eq!(opened.generator.palette, 0.0);
}

#[test]
fn disk_storage_envelope_roundtrip() {
    let mut state = create_starter_state();
    state.set_midi_mapping("1-cc-20", "effects.bloom");
    state.save_user_preset("Saved Disk Look");

    let path =
        std::env::temp_dir().join(format!("lumenlab_core_test_{}.json", uuid::Uuid::new_v4()));
    save_storage_to_path(&state, &path).unwrap();
    let loaded = load_storage_from_path(&path).unwrap();
    let _ = std::fs::remove_file(&path);

    assert_eq!(loaded.user_presets.len(), 1);
    assert_eq!(loaded.user_presets[0].name, "Saved Disk Look");
    assert_eq!(
        loaded.midi.mappings.get("1-cc-20").map(String::as_str),
        Some("effects.bloom")
    );
}

/// A folder of its own for one test, with `raw` as the saved state.
fn saved_as(raw: &[u8]) -> (std::path::PathBuf, std::path::PathBuf) {
    let folder = std::env::temp_dir().join(format!("lumenlab_core_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("lumen-storage.json");
    std::fs::write(&file, raw).unwrap();
    (folder, file)
}

/// Two saved looks, one of them with a pattern from a newer version, which is also on screen.
fn from_a_newer_version() -> Vec<u8> {
    let mut state = create_starter_state();
    state.save_user_preset("Old friend");
    state.add_snapshot();
    state.set_generator(|g| g.generator_type = GeneratorType::Bark);
    state.save_user_preset("From the future");
    state.add_snapshot();
    let (folder, file) = saved_as(b"");
    save_storage_to_path(&state, &file).unwrap();
    let raw = std::fs::read_to_string(&file).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert!(raw.contains(r#""type": "bark""#));
    raw.replace(r#""type": "bark""#, r#""type": "aurora""#)
        .into_bytes()
}

#[test]
fn a_pattern_from_a_newer_version_does_not_lose_the_looks() {
    let raw = from_a_newer_version();
    let (folder, file) = saved_as(&raw);
    let loaded = load_storage_from_path(&file).unwrap();

    let names: Vec<_> = loaded.user_presets.iter().map(|p| &p.name[..]).collect();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"Old friend") && names.contains(&"From the future"));
    assert_eq!(loaded.snapshots.len(), 2);
    assert_eq!(loaded.generator.generator_type, GeneratorType::None);
    let patterns: Vec<_> = (loaded.user_presets.iter())
        .map(|p| p.state.generator.generator_type)
        .collect();
    assert!(patterns.contains(&GeneratorType::FerroInk) && patterns.contains(&GeneratorType::None));
    let notice = loaded.ui.storage_notice.clone().unwrap();
    assert!(notice.contains("aurora"), "{notice}");

    // The next save writes over the file, so its pattern has to be somewhere else by then.
    save_storage_to_path(&loaded, &file).unwrap();
    let copy = folder.join("lumen-storage.old-1.json");
    assert_eq!(std::fs::read(copy).unwrap(), raw);
    // From then on there is nothing to tell.
    let again = load_storage_from_path(&file).unwrap();
    assert_eq!(again.ui.storage_notice, None);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_saved_state_that_does_not_open_is_kept_as_a_copy() {
    let (folder, file) = saved_as(b"{ broken");
    // The same file twice needs one copy only.
    for _ in 0..2 {
        assert!(load_storage_from_path(&file).is_err());
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    }
    // Another one never takes the place of the first. This one is not even text.
    std::fs::write(&file, [0xff, 0xfe]).unwrap();
    assert!(load_storage_from_path(&file).is_err());
    let copy = |n: u32| std::fs::read(folder.join(format!("lumen-storage.old-{n}.json"))).unwrap();
    assert_eq!(copy(1), b"{ broken");
    assert_eq!(copy(2), [0xff, 0xfe]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_project_with_a_pattern_from_a_newer_version_opens() {
    let mut state = create_starter_state();
    state.set_generator(|g| g.generator_type = GeneratorType::Bark);
    state.add_snapshot();
    let raw = export_project_json(&state).unwrap();
    let newer = raw.replace(r#""bark""#, r#""aurora""#);
    assert_ne!(raw, newer);

    let mut opened = create_starter_state();
    import_project_json(&mut opened, &newer).unwrap();
    assert_eq!(opened.snapshots.len(), 1);
    assert_eq!(opened.generator.generator_type, GeneratorType::None);
    assert!(opened.ui.storage_notice.unwrap().contains("aurora"));

    let mut opened = create_starter_state();
    import_project_json(&mut opened, &raw).unwrap();
    assert_eq!(opened.generator.generator_type, GeneratorType::Bark);
    assert_eq!(opened.ui.storage_notice, None);
}

// ============================================================================
// 7. MIDI Learn, Labels & Quantization (`midi.test.js`)
// ============================================================================

#[test]
fn midi_learn_drive_clear_and_quantization() {
    let mut state = create_starter_state();

    // Learn mode creates mapping and clears midiLearnId
    state.set_midi_learn(true);
    state.ui.midi_learn_id = Some("generator.param1".into());
    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 10,
        value: 0.5,
    });
    assert_eq!(
        state.midi.mappings.get("1-cc-10").map(String::as_str),
        Some("generator.param1")
    );
    assert!(state.ui.midi_learn_id.is_none());

    // Re-learning replaces previous mapping & formats channel > 1 label
    state.ui.midi_learn_id = Some("effects.bloom".into());
    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 1,
        value: 0.0,
    });
    state.ui.midi_learn_id = Some("effects.bloom".into());
    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 2,
        note: 7,
        value: 0.0,
    });
    assert_eq!(
        get_midi_mapping_label(&state.midi.mappings, "effects.bloom").as_deref(),
        Some("CC7/2")
    );

    // Exiting learn mode prevents new bindings
    state.set_midi_learn(false);
    assert!(!state.ui.midi_learn_active);
    assert!(state.ui.midi_learn_id.is_none());

    // Driving integer-quantized & smooth params
    state.set_midi_mapping("1-cc-40", "symmetry.slices");
    state.set_midi_mapping("1-cc-41", "color.posterize");
    state.set_midi_mapping("1-cc-42", "effects.chromaticAberration");
    state.set_midi_mapping("1-cc-43", "animation.bpm");

    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 40,
        value: 0.37,
    });
    assert_eq!(state.effective_authored_scene_state().symmetry.slices, 13);

    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 41,
        value: 0.33,
    });
    assert_eq!(state.color.posterize, 23.0);

    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 41,
        value: 1.0,
    });
    assert_eq!(state.color.posterize, 2.0);

    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 42,
        value: 0.333,
    });
    assert_close(state.effects.chromatic_aberration, 0.333, 1e-6);

    state.handle_midi_message(MidiMessage {
        msg_type: "cc".into(),
        channel: 1,
        note: 43,
        value: 0.5,
    });
    assert_eq!(state.animation.bpm, 110.0);

    state.clear_midi_mappings_for("effects.bloom");
    assert!(get_midi_mapping_label(&state.midi.mappings, "effects.bloom").is_none());
}

// ============================================================================
// 8. Built-in Presets, UI Config & Help Text
// ============================================================================

#[test]
fn all_builtin_presets_load_cleanly_with_finite_values() {
    let presets = builtin_presets();
    assert_eq!(presets.len(), BUILTIN_PRESET_COUNT);
    assert_eq!(presets.len(), 18);

    let mut state = fresh_default_state();
    for preset in &presets {
        state.load_snapshot(&preset.state, false);
        assert!(state.color.hue.is_finite());
        assert!(state.color.sat.is_finite());
        assert!(state.color.light.is_finite());
        assert!(state.color.posterize.is_finite());
        assert!(state.generator.is_animated);
        assert_eq!(
            state.generator.generator_type,
            preset.state.generator.generator_type
        );
    }
}

#[test]
fn ui_config_and_help_text_formatters() {
    assert_eq!(ALL_CONTROLS.len(), 51);
    assert_eq!(
        format_control_value("transforms", "rotation", PI, 0.01),
        "180°"
    );
    assert_eq!(
        format_control_value("color", "posterize", 256.0, 1.0),
        "Off"
    );
    assert_eq!(format_control_value("color", "posterize", 33.0, 1.0), "Off");
    assert_eq!(format_control_value("color", "posterize", 12.0, 1.0), "12");
    let palettes = get_help("generator.palette").unwrap().tip;
    for (i, name) in INK_PALETTES.iter().enumerate() {
        assert_eq!(
            &format_control_value_for("generator", "palette", i as f64),
            name
        );
        assert!(palettes.contains(name), "{name} is not in the help");
    }
    let lights = get_help("generator.light").unwrap().tip;
    for (i, name) in POI_LIGHTS.iter().enumerate() {
        assert_eq!(
            &format_control_value_for("generator", "light", i as f64),
            name
        );
        assert!(lights.contains(name), "{name} is not in the help");
    }
    let boxes = get_help("generator.walls").unwrap().tip;
    for (i, name) in WHIP_BOXES.iter().enumerate() {
        assert_eq!(
            &format_control_value_for("generator", "walls", i as f64),
            name
        );
        assert!(boxes.contains(name), "{name} is not in the help");
    }
    assert_eq!(format_control_value("effects", "bloom", 1.5, 0.1), "1.50");
    assert_eq!(format_control_value("symmetry", "slices", 8.0, 1.0), "8");

    assert!(HELP_ENTRIES.len() >= 80);
    assert_eq!(get_help("ui.undo").unwrap().name, "Undo");
    assert_eq!(get_help("section.output").unwrap().name, "Output");
}

// ============================================================================
// 9. Animator (`useAnimator.test.js`)
// ============================================================================

#[test]
fn interpolate_state_matches_js_animator_tests() {
    let base = SceneStateSnapshot {
        symmetry: SymmetryState {
            enabled: false,
            symmetry_type: SymmetryType::Radial,
            slices: 6,
            offset: 0.0,
        },
        ..SceneStateSnapshot::default()
    };

    // Symmetry switch + slice rounding + offset lerp
    let mut s1 = base.clone();
    let mut s2 = base.clone();
    s2.symmetry = SymmetryState {
        enabled: true,
        symmetry_type: SymmetryType::MirrorX,
        slices: 4,
        offset: 0.2,
    };
    let mid = interpolate_state(&s1, &s2, 0.6);
    assert!(mid.symmetry.enabled);
    assert_eq!(mid.symmetry.symmetry_type, SymmetryType::MirrorX);
    assert_eq!(mid.symmetry.slices, 5);
    assert_close(mid.symmetry.offset, 0.12, 1e-4);

    // Generator type & params
    s1.generator = GeneratorState {
        generator_type: GeneratorType::Voronoi,
        param1: 10.0,
        param2: 20.0,
        param3: 30.0,
        ..GeneratorState::default()
    };
    s2.generator = GeneratorState {
        generator_type: GeneratorType::Plasma,
        param1: 90.0,
        param2: 40.0,
        param3: 60.0,
        ..GeneratorState::default()
    };
    let mid_gen = interpolate_state(&s1, &s2, 0.75);
    assert_eq!(mid_gen.generator.generator_type, GeneratorType::Plasma);
    assert_close(mid_gen.generator.param1, 70.0, 1e-4);
    assert_close(mid_gen.generator.param2, 35.0, 1e-4);
    assert_close(mid_gen.generator.param3, 52.5, 1e-4);

    // Color channels
    s1.color = ColorState {
        posterize: 32.0,
        hue: 0.0,
        sat: 1.0,
        light: 1.0,
    };
    s2.color = ColorState {
        posterize: 8.0,
        hue: 0.5,
        sat: 1.5,
        light: 0.5,
    };
    let mid_col = interpolate_state(&s1, &s2, 0.5);
    assert_close(mid_col.color.posterize, 20.0, 1e-4);
    assert_close(mid_col.color.hue, 0.25, 1e-4);
    assert_close(mid_col.color.sat, 1.25, 1e-4);
    assert_close(mid_col.color.light, 0.75, 1e-4);

    // Warp / tiling
    s1.warp.warp_type = WarpType::None;
    s1.tiling = TilingState {
        tiling_type: TilingType::P1,
        scale: 1.0,
    };
    s2.warp.warp_type = WarpType::Polar;
    s2.tiling = TilingState {
        tiling_type: TilingType::P4m,
        scale: 2.0,
    };
    let mid_wt = interpolate_state(&s1, &s2, 0.7);
    assert_eq!(mid_wt.warp.warp_type, WarpType::Polar);
    assert_eq!(mid_wt.tiling.tiling_type, TilingType::P4m);
    assert_close(mid_wt.tiling.scale, 1.7, 1e-4);

    // Shortest-path angle lerp across -PI/+PI boundary
    assert_close(lerp_angle(0.1, 2.0 * PI - 0.1, 0.5), 0.0, 1e-6);
}

#[test]
fn snapshot_animator_modes_and_strobe_safety() {
    let mut state = fresh_default_state();
    state.set_transforms(|t| t.scale = 1.0);
    state.add_snapshot();
    state.set_transforms(|t| t.scale = 3.0);
    state.add_snapshot();
    state.animation.is_playing = true;
    state.animation.strobe_safety = true;
    state.animation.transition_time = 100.0; // clamped to 500ms by strobe_safety!
    state.animation.mode = AnimationMode::Once;
    state.animation.easing = EasingKind::Linear;

    let mut anim = SnapshotAnimator::new();
    assert!(anim.tick(&mut state, 1000.0));
    assert_close(state.transforms.scale, 1.0, 1e-6);
    assert!(anim.tick(&mut state, 1250.0)); // halfway through clamped 500ms
    assert_close(state.transforms.scale, 2.0, 1e-6);
    assert!(anim.tick(&mut state, 1500.0)); // finishes once mode
    assert_close(state.transforms.scale, 3.0, 1e-6);
    assert!(!state.animation.is_playing);

    // All 6 easings hit endpoints 0 -> 0 and 1 -> 1
    for kind in [
        EasingKind::Linear,
        EasingKind::EaseIn,
        EasingKind::EaseOut,
        EasingKind::EaseInOut,
        EasingKind::Bounce,
        EasingKind::Elastic,
    ] {
        assert_close(apply_easing(kind, 0.0), 0.0, 1e-6);
        assert_close(apply_easing(kind, 1.0), 1.0, 1e-6);
    }
}

// ============================================================================
// 10. Homography & Projection Mapping (`projectionMapping.test.js`)
// ============================================================================

#[test]
fn homography_output_rect_invert_and_warp_guides() {
    let rect = get_output_rect(1000.0, 1000.0, 1920.0, 1080.0, "video");
    assert_eq!(
        rect,
        OutputRect {
            width: 1000.0,
            height: 562.5,
            left: 0.0,
            top: 218.75,
        }
    );

    let r2 = OutputRect {
        left: 50.0,
        top: 20.0,
        width: 300.0,
        height: 150.0,
    };
    assert_eq!(get_projection_target_points(None, r2), get_rect_points(r2));

    let source = [
        Point2D::new(0.0, 0.0),
        Point2D::new(400.0, 0.0),
        Point2D::new(400.0, 225.0),
        Point2D::new(0.0, 225.0),
    ];
    let target = [
        Point2D::new(30.0, 20.0),
        Point2D::new(460.0, 45.0),
        Point2D::new(420.0, 280.0),
        Point2D::new(10.0, 250.0),
    ];

    let h = compute_homography(source, target);
    let m4 = compute_projective_matrix_4x4(source, target);
    for (s, t) in source.iter().zip(target.iter()) {
        let mapped = apply_homography(h, s.x, s.y);
        assert_close(mapped.x, t.x, 1e-4);
        assert_close(mapped.y, t.y, 1e-4);
        let mapped4 = apply_projective_matrix_4x4(&m4, s.x, s.y);
        assert_close(mapped4.x, t.x, 1e-4);
        assert_close(mapped4.y, t.y, 1e-4);
    }

    // Invert round-trip
    let h_inv = invert_3x3(h).unwrap();
    let mid = apply_homography(h, 200.0, 112.5);
    assert!(mid.x > 150.0 && mid.x < 300.0);
    assert!(mid.y > 90.0 && mid.y < 180.0);
    let back = apply_homography(h_inv, mid.x, mid.y);
    assert_close(back.x, 200.0, 1e-5);
    assert_close(back.y, 112.5, 1e-5);

    // Guide lines (4 subdivisions -> 6 polylines, 25 vertices each)
    let guides = build_warp_guide_lines(target, 4, 24);
    assert_eq!(guides.len(), 6);
    assert_eq!(guides[0].len(), 25);
}

// ============================================================================
// 11. Projection Sources (`projectionSources.test.js`)
// ============================================================================

#[test]
fn projection_sources_dedup_validation_and_draft_priority() {
    let media = vec![
        MediaAsset::new("asset-1", MediaKind::Image, "file:///alpha.png", "Alpha"),
        MediaAsset::new("asset-2", MediaKind::Image, "file:///beta.png", "Beta"),
    ];
    let scenes = vec![SceneRecord {
        id: "scene-1".into(),
        name: "Scene 1".into(),
        state: SceneStateSnapshot {
            generator: GeneratorState {
                generator_type: GeneratorType::Plasma,
                param1: 20.0,
                param2: 80.0,
                param3: 50.0,
                ..GeneratorState::default()
            },
            ..SceneStateSnapshot::default()
        },
        origin: None,
    }];
    let draft = SceneStateSnapshot {
        generator: GeneratorState {
            generator_type: GeneratorType::Voronoi,
            param1: 10.0,
            param2: 20.0,
            param3: 30.0,
            ..GeneratorState::default()
        },
        ..SceneStateSnapshot::default()
    };

    let ctx = ProjectionSourceContext {
        live_state: Some(SceneStateSnapshot::default()),
        media_library: &media,
        scenes: &scenes,
        user_presets: &[],
        builtin_presets: builtin_presets(),
        active_scene_id: Some("scene-1"),
        active_scene_draft_state: Some(&draft),
    };

    // Deduplicates non-live sources and skips hidden/live surfaces
    let surfaces = vec![
        ProjectionSurface {
            id: "s1".into(),
            visible: true,
            source_mode: SurfaceSourceMode::Media,
            source_id: "asset-1".into(),
            ..ProjectionSurface::default()
        },
        ProjectionSurface {
            id: "s2".into(),
            visible: true,
            source_mode: SurfaceSourceMode::Media,
            source_id: "asset-1".into(),
            ..ProjectionSurface::default()
        },
        ProjectionSurface {
            id: "s3".into(),
            visible: false,
            source_mode: SurfaceSourceMode::Media,
            source_id: "asset-2".into(),
            ..ProjectionSurface::default()
        },
        ProjectionSurface {
            id: "s4".into(),
            visible: true,
            source_mode: SurfaceSourceMode::Live,
            source_id: "live".into(),
            ..ProjectionSurface::default()
        },
    ];
    let defs = collect_projection_source_definitions(&surfaces, &ctx);
    assert_eq!(defs.len(), 1);
    assert_eq!(defs[0].key, "media:asset-1");

    // Prefers active draft state for scene being authored
    let scene_surface = ProjectionSurface {
        id: "s5".into(),
        visible: true,
        source_mode: SurfaceSourceMode::Scene,
        source_id: "scene-1".into(),
        ..ProjectionSurface::default()
    };
    let scene_def = get_projection_surface_source_definition(&scene_surface, &ctx);
    assert_eq!(scene_def.key, "scene:scene-1");
    assert!(scene_def.meta.is_valid);
    assert_eq!(
        scene_def.state_override.unwrap().generator.generator_type,
        GeneratorType::Voronoi
    );

    // Visible vs renderable vs live-renderable
    let projection = ProjectionState {
        surfaces: vec![
            ProjectionSurface {
                id: "s-missing".into(),
                visible: true,
                source_mode: SurfaceSourceMode::Media,
                source_id: "missing".into(),
                ..ProjectionSurface::default()
            },
            ProjectionSurface {
                id: "s-live".into(),
                visible: true,
                source_mode: SurfaceSourceMode::Live,
                source_id: "live".into(),
                ..ProjectionSurface::default()
            },
            ProjectionSurface {
                id: "s-hidden".into(),
                visible: false,
                source_mode: SurfaceSourceMode::Builtin,
                source_id: "0".into(),
                ..ProjectionSurface::default()
            },
        ],
        ..ProjectionState::default()
    };
    assert_eq!(get_visible_projection_surfaces(&projection).len(), 2);
    assert_eq!(
        get_renderable_projection_surfaces(&projection, &ctx).len(),
        1
    );
    assert!(has_renderable_live_projection_surface(&projection, &ctx));
    assert!(has_renderable_projection_surface(&projection, &ctx));
}

/// The value of `path` when it is `value`, for a spin at `phase` or a hit at `level`.
fn moved(path: &str, mover: Mover, value: f64, phase: f64, level: f64) -> f64 {
    let spec = movable_control(path).unwrap();
    mover.moved(spec, value, phase, &[level; 4])
}

#[test]
fn hits_push_every_slider_and_rest_between() {
    let mut count = 0;
    for spec in ALL_CONTROLS {
        let Some(spec) = movable_control(&spec.path()) else {
            continue;
        };
        count += 1;
        for value in [spec.min, (spec.min + spec.max) / 2.0, spec.max] {
            let path = spec.path();
            assert_eq!(moved(&path, Mover::HIT, value, 0.0, 0.0), value);
            let hit = moved(&path, Mover::HIT, value, 0.0, 1.0);
            assert!(hit != value, "{path} stays at {value}");
            let free = loops(spec) || path == "transforms.scale";
            assert!(free || (spec.min..=spec.max).contains(&hit), "{path} {hit}");
            assert!((spec.min..=spec.max).contains(&on_slider(spec, hit)));
        }
    }
    assert_eq!(count, 46);
    // Zoom grows by the same part at any zoom, and fewer colors means a lower value.
    assert_close(
        moved("transforms.scale", Mover::HIT, 2.0, 0.0, 1.0),
        2.4,
        1e-9,
    );
    assert!(moved("color.posterize", Mover::HIT, 256.0, 0.0, 1.0) < 30.0);
}

#[test]
fn spins_go_round_or_up_and_back() {
    let (spin, back) = (Mover::SPIN, Mover::Spin { speed: -10.0 });
    assert_close(
        moved("transforms.rotation", spin, 1.0, 0.25, 0.0),
        1.0 + PI / 2.0,
        1e-9,
    );
    for path in ["transforms.scale", "effects.bloom", "symmetry.offset"] {
        let spec = movable_control(path).unwrap();
        let value = (spec.min + spec.max) / 3.0;
        for (phase, up, down) in [
            (0.0, value, value),
            (0.5, spec.max, spec.min),
            (1.0, value, value),
        ] {
            assert_close(moved(path, spin, value, phase, 0.0), up, 1e-9);
            assert_close(moved(path, back, value, phase, 0.0), down, 1e-9);
        }
    }
    let rotation = movable_control("transforms.rotation").unwrap();
    assert_close(on_slider(rotation, 1.0 + PI), 1.0 - PI, 1e-9);
}

#[test]
fn movers_are_saved_undone_and_given_to_older_looks() {
    let mut state = AppState::default();
    state.push_undo();
    state.with_active_scene_snapshot(|s| {
        s.movers.set("color.hue", Some(Mover::SPIN));
        s.movers.set("transforms.scale", None);
    });
    state.add_snapshot();
    let movers = state.movers.clone();
    assert_ne!(movers, Movers::default());

    let json = serde_json::to_string(&StorageEnvelope {
        state: to_persisted_state(&state),
        version: 0,
    })
    .unwrap();
    let loaded = load_storage_from_str(&json).unwrap();
    assert_eq!(loaded.movers, movers);
    assert_eq!(loaded.snapshots[0].movers, movers);
    let mut imported = AppState::default();
    import_project_json(&mut imported, &export_project_json(&state).unwrap()).unwrap();
    assert_eq!(imported.movers, movers);

    assert!(state.undo());
    assert_eq!(state.movers, Movers::default());
    assert!(state.redo());
    assert_eq!(state.movers, movers);

    // A file from before there were movers.
    let mut old: serde_json::Value = serde_json::from_str(&json).unwrap();
    old["state"].as_object_mut().unwrap().remove("movers");
    old["state"]["snapshots"][0]
        .as_object_mut()
        .unwrap()
        .remove("movers");
    let loaded = load_storage_from_str(&old.to_string()).unwrap();
    assert_eq!(loaded.movers, Movers::default());
    assert_eq!(loaded.snapshots[0].movers, Movers::default());

    // With the geometry locked, a new look only brings its other movers.
    state.ui.lock_geometry = true;
    state.load_snapshot(&SceneStateSnapshot::default(), true);
    assert_eq!(state.movers.get("transforms.scale"), None);
    assert_eq!(state.movers.get("color.hue"), None);
    assert!(state.movers.get("effects.bloom").is_some());

    // The lock also covers Repeat, both ways.
    let mut look = SceneStateSnapshot::default();
    look.movers.set("tiling.scale", movers.get("color.hue"));
    state.load_snapshot(&look, true);
    assert_eq!(state.movers.get("tiling.scale"), None);
    state.movers = look.movers.clone();
    state.load_snapshot(&SceneStateSnapshot::default(), true);
    assert!(state.movers.get("tiling.scale").is_some());
}

#[test]
fn undo_and_start_over_cover_drift_speed_and_the_frame() {
    let mut state = AppState::default();
    state.push_undo();
    state.movers.set_drift(true);
    state.animation.bpm = 200.0;
    state.audio.sensitivity = 1.7;
    state.audio.reactivity.bass = 0.2;
    assert!(state.undo());
    let fresh = AppState::default();
    assert_eq!(state.movers, fresh.movers);
    assert_eq!(state.animation.bpm, fresh.animation.bpm);
    assert_eq!(state.audio.sensitivity, fresh.audio.sensitivity);
    assert_eq!(state.audio.reactivity, fresh.audio.reactivity);

    state.movers.set_drift(true);
    state.animation.bpm = 200.0;
    state.canvas.shape = lumenlab_core::CanvasShape::Circle;
    state.ui.global_pause = true;
    state.reset_params();
    assert_eq!(state.movers, fresh.movers);
    assert_eq!(state.animation.bpm, fresh.animation.bpm);
    assert_eq!(state.canvas.shape, fresh.canvas.shape);
    assert!(!state.ui.global_pause);
}

#[test]
fn shapes_and_lining_up_are_never_open_together() {
    let mut state = AppState::default();
    state.set_projection_calibrating(true);
    let id = state.add_projection_surface(None);
    assert!(state.projection.editing_surfaces && !state.projection.calibrating);
    // A point chosen on a shape that had more of them.
    state.projection.selected_mask_point = 9;
    assert!(state.add_projection_surface_mask_point(&id, 9));
    assert!(state.remove_projection_surface_mask_point(&id, 9));
    // The shapes stay on the wall when the tools close.
    state.projection.editing_surfaces = false;
    assert!(state.projection.is_on());
}

#[test]
fn files_from_before_the_settings_were_slimmed_still_look_the_same() {
    let old_look = serde_json::json!({
        "effects": { "shift": 60.0, "chromaticAberration": 0.5 },
        "movers": {
            "transforms.scale": { "type": "hit", "part": "bass", "amount": 10.0 },
            "effects.solarize": { "type": "hit", "part": "highs", "amount": 30.0 }
        }
    });
    let mut snapshot = old_look.clone();
    snapshot["id"] = "1".into();
    snapshot["effects"] = serde_json::json!({ "shift": 0.0, "chromaticAberration": 0.9 });
    snapshot["movers"] = serde_json::json!({
        "transforms.scale": { "type": "hit", "part": "bass", "amount": 10.0 },
        "transforms.rotation": { "type": "hit", "part": "mids", "amount": 5.0 },
        "effects.solarize": { "type": "hit", "part": "highs", "amount": 25.0 }
    });
    let mut custom_bloom = old_look.clone();
    custom_bloom["id"] = "2".into();
    custom_bloom["movers"] = serde_json::json!({
        "effects.solarize": { "type": "hit", "part": "highs", "amount": 25.0 },
        "effects.bloom": { "type": "hit", "part": "kick", "amount": 60.0 }
    });
    let mut file = old_look.clone();
    file["schemaVersion"] = SCHEMA_VERSION.into();
    file["flux"] = serde_json::json!({ "enabled": true, "amount": 0.3 });
    file["snapshots"] = serde_json::json!([snapshot, custom_bloom]);
    file["projection"] =
        serde_json::json!({ "enabled": true, "blackout": true, "guideOpacity": 0.4 });
    let state = load_storage_from_str(&file.to_string()).unwrap();
    assert_close(state.effects.wide_split(), 60.0, 1e-9);
    assert!(state.movers.drifts() && !state.projection.blackout);
    let fresh = Movers::default();
    assert_eq!(
        state.movers.get("transforms.scale"),
        fresh.get("transforms.scale")
    );
    // Chosen by hand, so it stays.
    let chosen = Some(Mover::Hit {
        part: HitPart::Highs,
        amount: 30.0,
    });
    assert_eq!(state.movers.get("effects.solarize"), chosen);
    assert_eq!(state.snapshots[0].effects.wide_split(), 0.0);
    assert!(!state.snapshots[0].movers.drifts());
    // Old default movers upgrade to the current smooth defaults.
    assert_eq!(state.snapshots[0].movers, fresh);
    // Upgrading an old default never overwrites a user-chosen mover on the target path.
    assert_eq!(state.snapshots[1].movers.get("effects.solarize"), None);
    assert_eq!(
        state.snapshots[1].movers.get("effects.bloom"),
        Some(Mover::Hit {
            part: HitPart::Kick,
            amount: 60.0,
        })
    );

    let project = serde_json::json!({
        "type": "lumenlab-project",
        "project": { "liveState": old_look, "flux": { "enabled": true } }
    });
    let mut state = AppState::default();
    import_project_json(&mut state, &project.to_string()).unwrap();
    assert_close(state.effects.wide_split(), 60.0, 1e-9);
    assert!(state.movers.drifts());

    // What is saved now is not changed again.
    state.effects.chromatic_aberration = 0.9;
    let old_amount = Some(Mover::Hit {
        part: HitPart::Bass,
        amount: 10.0,
    });
    state.movers.set("transforms.scale", old_amount);
    let mut again = AppState::default();
    import_project_json(&mut again, &export_project_json(&state).unwrap()).unwrap();
    assert_eq!(again.effects, state.effects);
    assert_eq!(again.movers, state.movers);
}

#[test]
fn every_pattern_names_its_detail_and_fewer_colors_starts_on_the_left() {
    for pattern in [
        "fibonacci",
        "voronoi",
        "grid",
        "liquid",
        "plasma",
        "fractal",
        "gates",
        "lightshow",
        "ferrofluid",
        "ferroink",
        "filament",
        "icedye",
        "bark",
        "poi",
        "whip",
    ] {
        assert!(
            get_help(&format!("generator.param2.{pattern}")).is_some(),
            "{pattern}"
        );
    }
    let scales = get_help_for("generator.texture", GeneratorType::IceDye).unwrap();
    assert_eq!(scales.name, "Scales");
    let texture = get_help_for("generator.texture", GeneratorType::Gates).unwrap();
    assert_eq!(texture.name, "Texture");
    let named = get_help_for("generator.param2", GeneratorType::Gates).unwrap();
    assert_eq!(named.name, "Twist");
    let spec = get_control_spec("color", "posterize").unwrap();
    assert_eq!((spec.normalize(33.0), spec.normalize(2.0)), (0.0, 1.0));
    assert_eq!(format_control_value("animation", "bpm", 120.0, 1.0), "1x");
}

#[test]
fn all_on_main_leaves_hidden_shapes_alone_unless_their_look_is_gone() {
    let mut state = AppState::default();
    for (visible, source) in [(true, "0"), (false, "0"), (false, "gone")] {
        let id = state.add_projection_surface(None);
        state.update_projection_surface(&id, |s| {
            s.visible = visible;
            s.source_mode = SurfaceSourceMode::Builtin;
            s.source_id = source.into();
        });
    }
    state.set_projection_surfaces_live();
    let is_live = |i: usize| state.projection.surfaces[i].source_mode == SurfaceSourceMode::Live;
    assert!(is_live(0) && !is_live(1) && is_live(2));
}

#[test]
fn a_panel_reset_puts_only_that_panel_back_in_one_step() {
    let changed = {
        let mut state = AppState::default();
        state.symmetry.enabled = true;
        state.symmetry.symmetry_type = SymmetryType::MirrorX;
        state.warp.warp_type = WarpType::Polar;
        state.displacement.amp = 80.0;
        state.tiling.tiling_type = TilingType::P2;
        state.transforms.scale = 3.0;
        state.color.hue = 0.4;
        state.effects.invert = 100.0;
        state.effects.bloom = 2.0;
        state.canvas.shape = lumenlab_core::CanvasShape::Circle;
        state.generator.param1 = 90.0;
        state.generator.generator_type = GeneratorType::Liquid;
        state.animation.bpm = 60.0;
        state.movers.set_drift(true);
        state
    };
    for id in PanelId::CONSOLE {
        let mut state = changed.clone();
        assert!(id.in_use(&state), "{id:?}");
        id.reset(&mut state);
        assert!(!id.in_use(&state), "{id:?} is still in use");
        assert_eq!(
            state.generator.generator_type,
            changed.generator.generator_type
        );
        for other in PanelId::CONSOLE {
            // Drift and Place both have Angle and Position X.
            let linked = matches!((id, other), (PanelId::Place, PanelId::Motion));
            if other != id && !linked {
                assert!(other.in_use(&state), "{id:?} also reset {other:?}");
            }
        }
        assert!(state.undo());
        assert_eq!(
            state.effective_authored_scene_state(),
            changed.effective_authored_scene_state()
        );
        assert_eq!(state.canvas, changed.canvas);
        assert_eq!(state.animation.bpm, changed.animation.bpm);
    }
}

#[test]
fn the_music_panel_names_what_each_band_moves() {
    let mut look = AppState::default().effective_authored_scene_state();
    look.generator.generator_type = GeneratorType::Gates;
    look.movers.set("generator.param2", Some(Mover::HIT));
    assert_eq!(
        look.moved_by_music(),
        [
            (HitPart::Kick, vec!["Twist", "the pattern"]),
            (HitPart::Bass, vec!["Zoom", "the pattern"]),
            (HitPart::Mids, vec!["Complexity", "the pattern"]),
            (HitPart::Highs, vec!["Glow", "the pattern"]),
        ]
    );
}

const LINED_UP: [Point2D; 4] = [
    Point2D::new(0.1, -0.05),
    Point2D::new(0.9, 0.1),
    Point2D::new(1.1, 0.95),
    Point2D::new(0.05, 0.9),
];

fn assert_corners(got: [Point2D; 4], want: [Point2D; 4]) {
    for (got, want) in got.iter().zip(want) {
        assert_close(got.x, want.x, 1e-9);
        assert_close(got.y, want.y, 1e-9);
    }
}

fn square_canvas() -> AppState {
    let mut state = AppState::default();
    state.canvas.aspect = "1:1".into();
    (state.canvas.width, state.canvas.height) = (1080, 1080);
    state
}

#[test]
fn line_up_corners_stay_on_the_same_spot_of_the_picture() {
    // Panels open and closed, a tall window, and projectors of several shapes.
    let outputs = [
        [1280, 720],
        [900, 720],
        [500, 900],
        [1920, 1200],
        [1024, 768],
        [3840, 2160],
    ];
    for mut state in [AppState::default(), square_canvas()] {
        state.set_projection_corners(Some(LINED_UP));
        for size in outputs {
            let [w, h] = size.map(f64::from);
            let rect = state.output_rect(w, h);
            let on_output = state
                .corners_on_output(size)
                .map(|p| point_in_rect(Point2D::new(p.x * w, p.y * h), rect));
            assert_corners(on_output, LINED_UP);
        }
    }
}

#[test]
fn moving_a_line_up_corner_leaves_the_others_alone() {
    // The picture is 900 x 900 with bars of 350 on the left and right.
    let viewport = [1600.0, 900.0];
    let mut state = square_canvas();
    state.drag_projection_corner(0, Point2D::new(260.0, 90.0), viewport);
    let mut want = [(-0.1, 0.1), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point2D { x, y });
    assert_corners(state.projection.corners.unwrap(), want);

    // Out of the window stops at its edge.
    state.drag_projection_corner(0, Point2D::new(-50.0, -50.0), viewport);
    want[0] = Point2D::new(-350.0 / 900.0, 0.0);
    assert_corners(state.projection.corners.unwrap(), want);
    state.nudge_projection_corner(-5.0, 9.0, viewport);
    want[0].y = 0.01;
    assert_corners(state.projection.corners.unwrap(), want);

    // Without bars that corner and the one opposite are out of view. A nudge does not pull them in.
    want[2] = Point2D::new(1.2, 1.0);
    state.set_projection_corners(Some(want));
    let no_bars = [900.0, 900.0];
    state.nudge_projection_corner(0.0, 9.0, no_bars);
    want[0].y = 0.02;
    assert_corners(state.projection.corners.unwrap(), want);
    state.nudge_projection_corner(9.0, 0.0, no_bars);
    want[0].x += 0.01;
    assert_corners(state.projection.corners.unwrap(), want);
}

#[test]
fn older_line_ups_look_the_same_on_a_16_9_projector() {
    let quad = |corners: [Point2D; 4]| serde_json::json!(corners);
    for state in [AppState::default(), square_canvas()] {
        // What was saved: places on the whole output.
        let saved = {
            let mut state = state.clone();
            state.set_projection_corners(Some(LINED_UP));
            state.corners_on_output([1920, 1080])
        };
        if state.canvas.width == 1920 {
            assert_corners(saved, LINED_UP);
        }
        let surface_points =
            [(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)].map(|(x, y)| Point2D { x, y });
        let projection = serde_json::json!({
            "points": quad(saved),
            "profiles": [{ "id": "1", "name": "Wall", "points": quad(saved) }],
            "surfaces": [{ "id": "a", "points": quad(surface_points) }]
        });
        let check = |state: &AppState| {
            assert_corners(state.projection.corners.unwrap(), LINED_UP);
            assert_corners(state.projection.profiles[0].corners, LINED_UP);
            assert_corners(state.projection.surfaces[0].points, surface_points);
        };

        let file = serde_json::json!({ "state": {
            "schemaVersion": SCHEMA_VERSION,
            "canvas": state.canvas,
            "projection": projection
        }});
        let loaded = load_storage_from_str(&file.to_string()).unwrap();
        check(&loaded);

        // A file saved now is not converted again.
        let envelope = StorageEnvelope {
            state: to_persisted_state(&loaded),
            version: 0,
        };
        check(&load_storage_from_str(&serde_json::to_string(&envelope).unwrap()).unwrap());

        let part = serde_json::json!({ "canvas": state.canvas, "projection": projection });
        let with_layout = serde_json::json!({
            "type": "lumenlab-project",
            "project": { "layout": part, "canvas": state.canvas, "projection": projection }
        });
        for project in [with_layout, part] {
            let mut opened = AppState::default();
            import_project_json(&mut opened, &project.to_string()).unwrap();
            check(&opened);
            let mut again = AppState::default();
            import_project_json(&mut again, &export_project_json(&opened).unwrap()).unwrap();
            check(&again);
        }
    }

    // No line up stays no line up.
    let file = serde_json::json!({
        "schemaVersion": SCHEMA_VERSION,
        "projection": { "points": null }
    });
    let loaded = load_storage_from_str(&file.to_string()).unwrap();
    assert!(loaded.projection.corners.is_none());
}

// ============================================================================
// Undo of shapes, line up corners and deleted looks
// ============================================================================

fn add_shape(state: &mut AppState, name: &str) -> String {
    state.edit_shapes(|s| s.add_projection_surface(Some(name.into())))
}

fn shape_names(state: &AppState) -> Vec<&str> {
    let surfaces = &state.projection.surfaces;
    surfaces.iter().map(|s| s.name.as_str()).collect()
}

#[test]
fn undo_brings_back_a_deleted_shape_with_its_mask_and_place() {
    let mut state = AppState::default();
    add_shape(&mut state, "A");
    let id = add_shape(&mut state, "B");
    add_shape(&mut state, "C");
    let mask = PixelMask::from_fn(|p| p.x < 0.5);
    state.update_projection_surface(&id, |s| s.mask = Some(mask.clone()));
    let before = state.projection.surfaces.clone();

    state.edit_shapes(|s| s.remove_projection_surface(&id));
    assert_eq!(shape_names(&state), ["A", "C"]);
    assert!(state.undo());
    assert_eq!(state.projection.surfaces, before);
    // It is the same copy, so a mask is not kept twice.
    let kept = state.projection.surfaces[1].mask.as_ref().unwrap();
    assert!(kept.is_same_copy(&mask));
    assert!(state.redo());
    assert_eq!(shape_names(&state), ["A", "C"]);

    // Back to before the first shape and forward again.
    for _ in 0..4 {
        assert!(state.undo());
    }
    assert!(!state.undo());
    assert!(state.projection.surfaces.is_empty());
    for _ in 0..3 {
        assert!(state.redo());
    }
    assert_eq!(state.projection.surfaces, before);
}

#[test]
fn undoing_a_move_keeps_a_mask_made_later() {
    let mut state = AppState::default();
    let id = add_shape(&mut state, "A");
    let start = state.projection.surfaces[0].points;
    state.edit_shapes(|s| s.set_projection_surface_points(&id, LINED_UP));
    let mask = PixelMask::from_fn(|p| p.y < 0.5);
    state.update_projection_surface(&id, |s| s.mask = Some(mask.clone()));

    assert!(state.undo());
    assert_eq!(state.projection.surfaces[0].points, start);
    assert_eq!(state.projection.surfaces[0].mask, Some(mask.clone()));
    assert!(state.redo());
    assert_eq!(state.projection.surfaces[0].points, LINED_UP);
    assert_eq!(state.projection.surfaces[0].mask, Some(mask));
    // Steps only hold on to the mask of a shape that is gone.
    let holds_mask = |step: &UndoStep| match step {
        UndoStep::Shapes(shapes) => shapes.surfaces.iter().any(|s| s.mask.is_some()),
        _ => false,
    };
    assert!(!state.history.undo_stack.iter().any(holds_mask));
    state.edit_shapes(|s| s.remove_projection_surface(&id));
    assert!(holds_mask(&state.history.undo_stack[0]));
}

#[test]
fn undo_keeps_shapes_and_the_look_apart() {
    let mut state = AppState::default();
    let id = add_shape(&mut state, "A");
    let start = state.projection.surfaces[0].points;
    // All at once, so nothing but the kind of change tells the steps apart.
    state.set_transforms(|t| t.scale = 2.0);
    state.edit_shapes(|s| s.set_projection_surface_points(&id, LINED_UP));
    state.set_transforms(|t| t.scale = 3.0);
    assert_eq!(state.history.undo_len(), 4);

    let now = |s: &AppState| (s.transforms.scale, s.projection.surfaces[0].points);
    let steps = [(3.0, LINED_UP), (2.0, LINED_UP), (2.0, start), (1.0, start)];
    for step in &steps[1..] {
        assert!(state.undo());
        assert_eq!(now(&state), *step);
    }
    for step in steps[..3].iter().rev() {
        assert!(state.redo());
        assert_eq!(now(&state), *step);
    }

    // Choosing a shape or changing nothing is no step.
    let steps = state.history.undo_len();
    state.edit_shapes(|s| s.projection.selected_surface_id = None);
    state.edit_shapes(|s| s.set_projection_surface_points(&id, LINED_UP));
    assert_eq!(state.history.undo_len(), steps);
}

#[test]
fn undo_covers_line_up_and_a_run_of_nudges_is_one_step() {
    let view = [1920.0, 1080.0];
    let mut state = AppState::default();
    state.projection.blackout = true;
    for _ in 0..5 {
        state.nudge_projection_corner(10.0, 0.0, view);
    }
    let first = state.projection.corners;
    assert_eq!(state.history.undo_len(), 1);
    // Another corner is another step, and so is the same one after a pause.
    state.projection.selected_corner = 2;
    state.nudge_projection_corner(-10.0, 0.0, view);
    state.history.reset_coalesce_timer();
    state.nudge_projection_corner(-10.0, 0.0, view);
    assert_eq!(state.history.undo_len(), 3);
    let last = state.projection.corners;

    state.edit_shapes(|s| s.reset_projection());
    assert_eq!(state.projection.corners, None);
    assert!(state.undo());
    assert_eq!(state.projection.corners, last);
    assert!(state.undo() && state.undo());
    assert_eq!(state.projection.corners, first);
    assert!(state.undo());
    assert_eq!(state.projection.corners, None);
    assert!(state.redo());
    assert_eq!(state.projection.corners, first);
    assert!(state.projection.blackout);

    let mut state = AppState::default();
    add_shape(&mut state, "A");
    let start = state.projection.surfaces[0].points;
    for _ in 0..5 {
        assert!(state.nudge_projection_surface(0.0, 10.0, view));
    }
    assert_eq!(state.history.undo_len(), 2);
    assert!(state.undo());
    assert_eq!(state.projection.surfaces[0].points, start);
}

#[test]
fn undo_brings_back_deleted_looks() {
    let mut state = AppState::default();
    let ids = [0.5, 1.0, 1.5].map(|scale| {
        state.transforms.scale = scale;
        state.add_snapshot()
    });
    let before = state.snapshots.clone();
    let live = state.live_scene_snapshot();
    state.delete_snapshot(1);
    // A look saved after that stays.
    let later = state.add_snapshot();
    let order =
        |s: &AppState| -> Vec<String> { s.snapshots.iter().map(|l| l.id.clone()).collect() };
    let [a, b, c] = ids;
    assert!(state.undo());
    assert_eq!(order(&state), [a.clone(), b, c.clone(), later.clone()]);
    assert_eq!(state.snapshots[..3], before);
    assert!(state.redo());
    assert_eq!(order(&state), [a, c, later]);
    assert!(state.undo());
    assert_eq!(state.live_scene_snapshot(), live);
    state.delete_snapshot(9);
    assert_eq!(state.history.undo_len(), 0);
}

#[test]
fn undo_brings_back_a_deleted_shape_look_on_its_shapes() {
    let mut state = AppState::default();
    let id = add_shape(&mut state, "A");
    add_shape(&mut state, "B");
    let look = state.save_scene("Look", false);
    state.edit_shapes(|s| s.assign_scene_to_surface(&look, Some(&id)));
    let before = (state.scenes.clone(), state.projection.surfaces.clone());

    state.delete_scene(&look);
    let after = (state.scenes.clone(), state.projection.surfaces.clone());
    assert!(after.0.is_empty());
    assert!(state.undo());
    assert_eq!(
        (&state.scenes, &state.projection.surfaces),
        (&before.0, &before.1)
    );
    assert!(state.redo());
    assert_eq!(
        (&state.scenes, &state.projection.surfaces),
        (&after.0, &after.1)
    );
}

#[test]
fn undo_puts_settings_back_on_the_look_they_came_from() {
    let mut state = AppState::default();
    let id = add_shape(&mut state, "A");
    state.set_transforms(|t| t.scale = 2.0);
    let main = state.live_scene_snapshot();
    let look = state
        .edit_shapes(|s| s.author_projection_surface_scene(Some(&id), false, None))
        .unwrap();
    state.set_transforms(|t| t.scale = 5.0);
    state.stop_scene_edit(true);
    let look_scale = |s: &AppState| {
        let look = s.scenes.iter().find(|scene| scene.id == look);
        look.unwrap().state.transforms.scale
    };
    assert_eq!(look_scale(&state), 5.0);

    assert!(state.undo());
    assert_eq!(look_scale(&state), 2.0);
    assert_eq!(state.live_scene_snapshot(), main);
    assert!(state.redo());
    assert_eq!(look_scale(&state), 5.0);
    assert_eq!(state.live_scene_snapshot(), main);

    // With the look open, going back to before it was opened closes it.
    state.start_scene_edit(&look);
    state.scene_editor.source_surface_id = Some(id);
    assert!(state.undo() && state.undo());
    assert!(state.active_authored_scene_id().is_none());
    assert_eq!(state.live_scene_snapshot(), main);
    assert!(state.undo());
    assert_eq!(state.transforms.scale, 1.0);
    // The settings of the shape look are not put on the main visual.
    assert!(state.redo() && state.redo() && state.redo());
    assert_eq!(state.live_scene_snapshot(), main);
    assert_eq!(look_scale(&state), 5.0);
}

// ============================================================================
// Names and pictures of looks
// ============================================================================

/// The state after closing and opening the app.
fn reopened(state: &AppState) -> AppState {
    let file = std::env::temp_dir().join(format!(
        "lumen-looks-{}-{:?}.json",
        std::process::id(),
        std::thread::current().id()
    ));
    save_storage_to_path(state, &file).unwrap();
    let loaded = load_storage_from_path(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    loaded
}

#[test]
fn looks_are_named_after_their_settings() {
    let named = |change: &dyn Fn(&mut SceneStateSnapshot)| {
        let mut look = SceneStateSnapshot::default();
        look.symmetry.enabled = false;
        change(&mut look);
        look_name(&look)
    };
    let lava = |l: &mut SceneStateSnapshot| {
        l.generator.generator_type = GeneratorType::Liquid;
        l.warp.warp_type = WarpType::Polar;
        l.symmetry.enabled = true;
        l.symmetry.slices = 6;
    };
    assert_eq!(named(&lava), "Lava tunnel, 6 slices");
    assert_eq!(
        named(&|l| l.generator.generator_type = GeneratorType::Ferrofluid),
        "Ferrofluid"
    );
    assert_eq!(
        named(&|l| {
            l.generator.generator_type = GeneratorType::None;
            l.media = Some(MediaAsset {
                name: "red flower.final.png".into(),
                ..MediaAsset::default()
            });
        }),
        "red flower.final"
    );

    // The same settings twice get two names.
    let mut state = fresh_default_state();
    state.with_active_scene_snapshot(lava);
    state.add_snapshot();
    state.add_snapshot();
    let names: Vec<_> = state.snapshots.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        ["Lava tunnel, 6 slices", "Lava tunnel, 6 slices (2)"]
    );
}

#[test]
fn a_look_keeps_its_new_name_and_undo_brings_the_old_one_back() {
    let mut state = fresh_default_state();
    let id = state.add_snapshot();
    let first = state.snapshots[0].name.clone();
    assert!(!state.rename_snapshot(&id, "  "), "an empty name");
    assert!(!state.rename_snapshot(&id, &first), "the same name");
    assert!(!state.rename_snapshot("gone", "Drop"));
    assert!(state.rename_snapshot(&id, "  The drop "));
    assert_eq!(state.snapshots[0].name, "The drop");

    assert_eq!(reopened(&state).snapshots, state.snapshots);
    let mut other = fresh_default_state();
    import_project_json(&mut other, &export_project_json(&state).unwrap()).unwrap();
    assert_eq!(other.snapshots[0].name, "The drop");

    state.undo();
    assert_eq!(state.snapshots[0].name, first);
    state.redo();
    assert_eq!(state.snapshots[0].name, "The drop");

    state.rename_snapshot(&id, &"long ".repeat(50));
    assert!(state.snapshots[0].name.chars().count() <= LOOK_NAME_LENGTH);
}

#[test]
fn looks_of_older_files_get_names() {
    let mut state = fresh_default_state();
    for preset in builtin_presets().iter().take(3) {
        state.load_snapshot(&preset.state, false);
        state.add_snapshot();
    }
    let without_names = |json: &str| {
        let mut file: serde_json::Value = serde_json::from_str(json).unwrap();
        fn strip(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::Object(map) => {
                    if let Some(looks) = map.get_mut("snapshots").and_then(|s| s.as_array_mut()) {
                        for look in looks {
                            assert!(look.as_object_mut().unwrap().remove("name").is_some());
                        }
                    }
                    map.values_mut().for_each(strip);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(strip),
                _ => {}
            }
        }
        strip(&mut file);
        file.to_string()
    };

    let mut project = fresh_default_state();
    let old = without_names(&export_project_json(&state).unwrap());
    import_project_json(&mut project, &old).unwrap();
    assert_eq!(project.snapshots, state.snapshots);

    let file = std::env::temp_dir().join(format!("lumen-old-looks-{}.json", std::process::id()));
    save_storage_to_path(&state, &file).unwrap();
    let old = without_names(&std::fs::read_to_string(&file).unwrap());
    std::fs::remove_file(&file).unwrap();
    assert_eq!(
        load_storage_from_str(&old).unwrap().snapshots,
        state.snapshots
    );
}

#[test]
fn only_the_look_on_screen_is_marked_also_after_a_restart() {
    let presets = builtin_presets();
    let mut state = fresh_default_state();
    for (i, preset) in presets.iter().enumerate() {
        state.load_snapshot(&preset.state, false);
        for state in [&state, &reopened(&state)] {
            let marked: Vec<_> = (0..presets.len())
                .filter(|j| state.is_showing(&presets[*j].state))
                .collect();
            assert_eq!(marked, [i], "{}", preset.name);
        }
    }

    // A saved look too, until something changes.
    state.add_snapshot();
    let loaded = reopened(&state);
    let look = loaded.snapshots[0].to_scene_snapshot();
    assert!(loaded.is_showing(&look));
    state.set_color(|c| c.hue += 1.0);
    assert!(!state.is_showing(&look));

    // With the place and folds locked, those do not count.
    state.ui.lock_geometry = true;
    state.set_transforms(|t| t.scale = 3.0);
    state.load_snapshot(&look, false);
    assert!(state.is_showing(&look));
}

#[test]
fn the_picture_of_a_look_depends_on_its_settings_only() {
    let presets = builtin_presets();
    let keys: std::collections::HashSet<u64> =
        presets.iter().map(|p| still_key(&p.state)).collect();
    assert_eq!(keys.len(), presets.len());

    let mut state = fresh_default_state();
    for preset in &presets {
        state.load_snapshot(&preset.state, false);
        state.add_snapshot();
    }
    let keys = |state: &AppState| -> Vec<u64> {
        let looks = state.snapshots.iter();
        looks.map(|l| still_key(&l.to_scene_snapshot())).collect()
    };
    let before = keys(&state);
    let id = state.snapshots[0].id.clone();
    state.rename_snapshot(&id, "Another name");
    assert_eq!(keys(&state), before);
    assert_eq!(keys(&reopened(&state)), before);
}

#[test]
fn a_saved_look_goes_on_a_shape() {
    let mut state = fresh_default_state();
    state.set_generator(|g| g.generator_type = GeneratorType::Plasma);
    let look = state.add_snapshot();
    state.rename_snapshot(&look, "Lantern");
    state.set_generator(|g| g.generator_type = GeneratorType::Grid);
    let first = add_shape(&mut state, "A");
    let second = add_shape(&mut state, "B");

    assert!(!state.put_saved_look_on_shape("gone", &first));
    assert!(state.edit_shapes(|s| s.put_saved_look_on_shape(&look, &first)));
    assert!(state.put_saved_look_on_shape(&look, &second));
    let on = |state: &AppState, id: &str| {
        let surface = state.projection.surfaces.iter().find(|s| s.id == id);
        surface
            .map(|s| (s.source_mode, s.source_id.clone()))
            .unwrap()
    };
    assert_eq!(on(&state, &first), on(&state, &second), "one look for both");
    assert_eq!(on(&state, &first).0, SurfaceSourceMode::Scene);
    let scene = state.scenes.iter().find(|s| s.id == on(&state, &first).1);
    let scene = scene.unwrap();
    assert_eq!(scene.name, "Lantern");
    assert_eq!(scene.state.generator.generator_type, GeneratorType::Plasma);
    assert_eq!(state.generator.generator_type, GeneratorType::Grid);

    // Deleting the saved look leaves the shapes as they are.
    let shown = on(&state, &first);
    state.delete_snapshot(0);
    assert_eq!(on(&reopened(&state), &first), shown);
}

// ============================================================================
// Tempo
// ============================================================================

#[test]
fn a_midi_pad_taps_the_tempo_on_the_press_only() {
    let mut state = AppState::default();
    let message = |kind: &str, note, value| MidiMessage {
        msg_type: kind.into(),
        channel: 1,
        note,
        value,
    };
    state.set_midi_learn(true);
    state.ui.midi_learn_id = Some("tempo.tap".into());
    // Letting go of a pad that was pressed before is not the pad that was meant.
    assert_eq!(state.handle_midi_message(message("noteOff", 35, 0.0)), None);
    assert_eq!(state.handle_midi_message(message("noteOn", 36, 0.2)), None);
    assert_eq!(
        get_midi_mapping_label(&state.midi.mappings, "tempo.tap").as_deref(),
        Some("N36")
    );
    state.ui.midi_learn_id = Some("tempo.beatOne".into());
    state.handle_midi_message(message("cc", 50, 1.0));
    state.set_midi_learn(false);

    for (kind, note, value, expected) in [
        ("noteOn", 36, 0.2, Some(TempoAction::Tap)),
        ("noteOff", 36, 0.0, None),
        ("cc", 50, 1.0, Some(TempoAction::BeatOne)),
        ("cc", 50, 0.0, None),
        ("noteOn", 37, 1.0, None),
    ] {
        let action = state.handle_midi_message(message(kind, note, value));
        assert_eq!(action, expected, "{kind} {note} {value}");
    }
}

#[test]
fn tempo_leaves_the_saved_speed_alone() {
    let start = Instant::now();
    let mut state = AppState::default();
    state.animation.bpm = 90.0;
    let before = export_project_json(&state).unwrap();
    for i in 0..4 {
        state.tempo.tap(start + Duration::from_millis(i * 400));
    }
    state.tempo.multiply(0.5, start);
    assert_eq!(state.tempo.label(), "75");
    assert_eq!(state.animation.bpm, 90.0);
    let saved = serde_json::to_value(to_persisted_state(&state)).unwrap();
    assert_eq!(saved["animation"]["bpm"], 90.0);
    assert_eq!(saved.get("tempo"), None);

    // The song plays on while a project opens, or while all starts over.
    state.animation.bpm = 200.0;
    let tempo = state.tempo.clone();
    import_project_json(&mut state, &before).unwrap();
    assert_eq!(state.animation.bpm, 90.0);
    assert_eq!(state.tempo, tempo);
    state.reset_all();
    assert_eq!(state.tempo, tempo);
}
