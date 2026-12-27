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
    for (millis, source_shown, target_shown) in [
        (3990, true, false),
        (6000, false, false),
        (8000, false, true),
    ] {
        store.tick_look_transition(now + Duration::from_millis(millis));
        assert!(!store.is_showing_look(&source));
        assert!(store.is_showing_look(&target));
        let report = show(&store, [1920, 1080]);
        let looks = report["looks"]["saved"].as_array().unwrap();
        assert_eq!(looks[looks.len() - 2]["showing"] == true, source_shown);
        assert_eq!(looks.last().unwrap()["showing"] == true, target_shown);
    }
}

#[test]
fn halfway_save_and_performer_edit() {
    let (mut store, now) = four_beats();
    store.tick_look_transition(now + Duration::from_secs(6));
    let halfway = store.state.effective_authored_scene_state();
    assert!((halfway.color.hue - 0.5).abs() < 1e-6);
    let args = json!({"name": "Halfway"}).as_object().unwrap().clone();
    save_look(&mut store, &args).unwrap();
    assert_eq!(
        store.state.snapshots.last().unwrap().to_scene_snapshot(),
        halfway
    );
    store.tick_look_transition(now + Duration::from_millis(6500));
    assert!(store.look_transition_active());
    store.state.edit_scene(|scene| scene.color.hue = 0.1);
    store.tick_look_transition(now + Duration::from_secs(7));
    assert!(!store.look_transition_active());
    assert_eq!(store.state.effective_authored_scene_state().color.hue, 0.1);
}
