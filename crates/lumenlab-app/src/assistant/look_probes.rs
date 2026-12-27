//! Repeatable probes for LUMEN-83 and LUMEN-86. These describe current behavior;
//! the accompanying docs record policy recommendations without changing production code.

use super::*;
use lumenlab_core::{AppState, SceneRecord, SnapshotRecord, SymmetryType, UserPreset, WarpType};

fn probe_args(value: Value) -> Args {
    value.as_object().unwrap().clone()
}

#[test]
fn lumen_83_look_loading_exposes_mover_loss_replacement_and_geometry_lock() {
    let mut s = AppStoreEntity::new(AppState::default());
    s.state.generator.generator_type = GeneratorType::Filament;
    s.state.symmetry.enabled = true;
    s.state.symmetry.symmetry_type = SymmetryType::MirrorX;
    s.state.warp.warp_type = WarpType::LogPolar;
    s.state
        .movers
        .set("transforms.scale", Some(Mover::Spin { speed: 1.0 }));
    s.state
        .movers
        .set("generator.param2", Some(Mover::Spin { speed: 2.0 }));
    let before = s.state.live_scene_snapshot();

    let oil = builtin_presets()
        .into_iter()
        .find(|p| p.name == "Oil Lamp")
        .unwrap()
        .state;
    let crown = builtin_presets()
        .into_iter()
        .find(|p| p.name == "Black Crown")
        .unwrap()
        .state;
    let mut unlocked = before.clone();
    oil.put_on(&mut unlocked, false, false);
    assert!(unlocked.movers.0.is_empty());
    crown.put_on(&mut unlocked, false, false);
    assert_eq!(
        unlocked.movers.get("transforms.scale"),
        Some(Mover::Hit {
            part: HitPart::Bass,
            amount: 8.0
        })
    );
    let mut oil_loaded = before.clone();
    oil.put_on(&mut oil_loaded, false, true);
    assert_eq!(
        oil_loaded.generator.generator_type,
        GeneratorType::LightShow
    );
    assert_eq!(oil_loaded.symmetry, before.symmetry);
    assert_eq!(oil_loaded.warp, before.warp);
    assert!(oil_loaded.movers.get("generator.param2").is_none());
    assert_eq!(
        oil_loaded.movers.get("transforms.scale"),
        before.movers.get("transforms.scale")
    );

    let mut crown_loaded = before.clone();
    crown.put_on(&mut crown_loaded, false, true);
    assert_eq!(
        crown_loaded.movers.get("transforms.scale"),
        before.movers.get("transforms.scale")
    );
    assert!(crown_loaded.movers.get("generator.param2").is_none());
    assert_eq!(
        crown_loaded.movers.get("generator.param1"),
        crown.movers.get("generator.param1")
    );

    // An explicit mover write after the load can put a user-selected compatible mover back.
    let explicit = json!({"movers": {"generator.param2": {"type":"spin", "speed":2.0}}});
    let mut changes = Changes::new();
    set_main_visual(
        &mut s,
        &mut changes,
        &probe_args(json!({"look":"Oil Lamp", "movers":explicit["movers"]})),
    )
    .unwrap();
    assert_eq!(
        s.state.movers.get("generator.param2"),
        Some(Mover::Spin { speed: 2.0 })
    );
    assert_eq!(s.state.history.undo_len(), 1);
    set_main_visual(&mut s, &mut changes, &probe_args(json!({"undo":true}))).unwrap();
    assert_eq!(s.state.live_scene_snapshot(), before);
}

#[test]
fn lumen_83_silk_and_bubbles_share_a_path_but_change_meaning() {
    let silk = get_help_for("generator.param2", GeneratorType::Filament).unwrap();
    let bubbles = get_help_for("generator.param2", GeneratorType::LightShow).unwrap();
    assert_eq!(silk.name, "Silk");
    assert_eq!(bubbles.name, "Bubbles");
    assert_ne!(silk.id, bubbles.id);
}

#[test]
fn lumen_86_names_can_collide_but_ids_select_existing_sources() {
    let mut s = AppStoreEntity::new(AppState::default());
    let builtin = builtin_presets()
        .into_iter()
        .find(|p| p.name == "Oil Lamp")
        .unwrap();
    let saved_id = "saved-oil";
    s.state.snapshots.push(SnapshotRecord::from_scene_snapshot(
        saved_id,
        "Oil Lamp",
        builtin.state.clone(),
    ));
    s.state.scenes.push(SceneRecord {
        id: "scene-oil".into(),
        name: "Oil Lamp".into(),
        state: builtin.state.clone(),
        origin: None,
    });
    s.state.user_presets.push(UserPreset {
        id: "preset-oil".into(),
        name: "Oil Lamp".into(),
        state: builtin.state.clone(),
    });
    s.state.media_library.push(MediaAsset::new(
        "media-oil",
        MediaKind::Image,
        "data:image/png;base64,AA==",
        "Oil Lamp",
    ));

    assert_eq!(
        find_look(&s, saved_id).unwrap(),
        Found::Saved(saved_id.into())
    );
    assert_eq!(
        find_look(&s, "scene-oil").unwrap(),
        Found::Source(SurfaceSourceMode::Scene, "scene-oil".into())
    );
    assert_eq!(
        find_look(&s, "preset-oil").unwrap(),
        Found::Source(SurfaceSourceMode::User, "preset-oil".into())
    );
    assert_eq!(
        find_look(&s, "media-oil").unwrap(),
        Found::Source(SurfaceSourceMode::Media, "media-oil".into())
    );
    // Name lookup currently picks the first matching local entry (saved look), so callers
    // cannot disambiguate the other three entries or the same-named built-in by name.
    assert_eq!(
        find_look(&s, "oil lamp").unwrap(),
        Found::Saved(saved_id.into())
    );

    let raw = lumenlab_core::persistence::export_project_json(&s.state).unwrap();
    let mut restored = AppState::default();
    lumenlab_core::persistence::import_project_json(&mut restored, &raw).unwrap();
    assert_eq!(
        restored
            .snapshots
            .iter()
            .find(|x| x.id == saved_id)
            .unwrap()
            .name,
        "Oil Lamp"
    );
    assert_eq!(
        restored
            .scenes
            .iter()
            .find(|x| x.id == "scene-oil")
            .unwrap()
            .name,
        "Oil Lamp"
    );
    assert_eq!(
        restored
            .user_presets
            .iter()
            .find(|x| x.id == "preset-oil")
            .unwrap()
            .name,
        "Oil Lamp"
    );
    assert_eq!(
        restored
            .media_library
            .iter()
            .find(|x| x.id == "media-oil")
            .unwrap()
            .name,
        "Oil Lamp"
    );
}
