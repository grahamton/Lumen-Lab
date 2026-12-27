use super::*;
use lumenlab_core::{AppState, LookTransitionLength};
use std::time::Duration;

fn four_beats() -> (AppStoreEntity, Instant) {
    let mut store = AppStoreEntity::new(AppState::default());
    store.state.ui.look_transition_length = LookTransitionLength::FourBeats;
    store
        .state
        .with_active_scene_snapshot(|scene| scene.color.hue = 0.25);
    store.save_look();
    let mut target = store.state.effective_authored_scene_state();
    target.color.hue = 0.75;

    store
        .state
        .with_active_scene_snapshot(|scene| *scene = target.clone());
    store.save_look();
    store
        .state
        .with_active_scene_snapshot(|scene| scene.color.hue = 0.25);
    let now = Instant::now();
    for beat in 0..4 {
        store.state.tempo.tap(now + Duration::from_secs(beat));
    }
    assert!(store.select_look(&target, now + Duration::from_millis(3500)));
    (store, now)
}

#[test]
fn pad_and_show_during_wait_glide_and_arrival() {
    let (mut store, now) = four_beats();
    let saved = &store.state.snapshots;
    let source = saved[saved.len() - 2].to_scene_snapshot();
    let target = saved.last().unwrap().to_scene_snapshot();
    for millis in [3990, 6000, 8000] {
        store.tick_look_transition(now + Duration::from_millis(millis));
        assert!(!store.is_showing_look(&source));
        assert!(store.is_showing_look(&target));
        let report = show(&store, [1920, 1080]);
        let looks = report["looks"]["saved"].as_array().unwrap();
        assert!(looks[looks.len() - 2]["showing"] != true);
        assert!(looks.last().unwrap()["showing"] == true);
    }
}

#[test]
fn ai_changes_wait_for_a_blend_and_performer_edits_win() {
    let (mut store, now) = four_beats();
    store.tick_look_transition(now + Duration::from_secs(6));
    let halfway = store.state.effective_authored_scene_state();
    assert!((halfway.color.hue - 0.5).abs() < 1e-6);
    for tool in tools() {
        let name = tool["name"].as_str().unwrap();
        if is_read_only(name) {
            continue;
        }
        let allowed = matches!(name, "set_show" | "edit_mask" | "add_media");
        assert_eq!(check_blend(&store, name).is_ok(), allowed, "{name}");
    }
    let report = show(&store, [1920, 1080]);
    assert_eq!(report["changing_look_beats_left"], 2.0);
    store.tick_look_transition(now + Duration::from_millis(6500));
    assert!(store.look_transition_active());
    store.state.edit_scene(|scene| scene.color.hue = 0.1);
    store.tick_look_transition(now + Duration::from_secs(7));
    assert!(!store.look_transition_active());
    assert!(check_blend(&store, "save_look").is_ok());
    assert!(show(&store, [1920, 1080])["changing_look_beats_left"].is_null());
    assert_eq!(store.state.effective_authored_scene_state().color.hue, 0.1);
}
