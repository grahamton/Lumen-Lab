//! Application-level UI commands, display descriptors, and the shared GPUI
//! [`AppStoreEntity`] bridging `lumenlab-core`'s [`AppState`] with `lumenlab-ui` views.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, EventEmitter, RenderImage};
use lumenlab_core::{
    AppState, EasingKind, HelpEntry, PanelId, PanelLayout, SceneScan, SceneStateSnapshot, Tempo,
    apply_easing, get_help_for, interpolate_state,
};

use crate::look_pads::{Look, LookList};
use crate::mask_editor::MaskEditor;
use crate::mcp_panel::McpRequest;
use crate::pattern_files_panel::PatternFilesView;

struct LookTransition {
    start: SceneStateSnapshot,
    target: SceneStateSnapshot,
    last_applied: SceneStateSnapshot,
    undo_len: usize,
    /// Beats since the start, below 0 while it waits for the next beat. Counted here, as Beat one
    /// and tapping number the beats of the song anew.
    beats: f64,
    counted_at: Instant,
    beat_count: u8,
}

/// Side-effect commands emitted by `lumenlab-ui` views for `lumenlab-app` to execute
/// (native file dialogs, GPU 4K export, recording, display/projector window management).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiCommand {
    /// Open native file picker for an image or video asset.
    OpenMediaFile,
    /// Open native save dialog and export the full `.json` project document.
    SaveProjectFile,
    /// Open native file picker and import a `.json` project or preset file.
    LoadProjectFile,
    /// Render and export a 3840px-long-edge full-FX PNG still via `lumenlab-gpu`.
    Export4kPng,
    /// Toggle video recording (`ffmpeg` sidecar).
    ToggleRecord,
    /// Toggle main window fullscreen (`F`).
    ToggleFullscreen,
    /// Open (or re-target) the dedicated fullscreen projector output window on `display_id`.
    OpenProjectionWindow(Option<u64>),
    /// Close the dedicated projector output window.
    CloseProjectionWindow,
    /// Re-enumerate connected OS displays and refresh [`AppStoreEntity::displays`].
    RefreshDisplays,
    /// Film the scene while projecting stripes, then show it behind the shapes.
    StartSceneScan,
    /// Stop a running scene scan.
    CancelSceneScan,
    /// Save the pictures of the last scan as files.
    SaveSceneScan,
    /// Load the scan pictures saved last.
    LoadSceneScan,
    /// Open native file picker for pattern files.
    PickPatternFile,
    /// Check the pattern file here once more and use it if it works.
    TurnOnPatternFile(PathBuf),
    /// Take the pattern file here out of the app.
    RemovePatternFile(PathBuf),
    /// Show the pattern file here in the folder it is in.
    ShowPatternFile(PathBuf),
    /// Forget why the last pattern file was not added.
    ClosePatternProblem,
    /// Display a transient toast / notification message.
    TriggerToast(String),
}

/// Display / projector metadata surfaced to the Output section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayInfo {
    /// Platform display ID (`u64::from(gpui_kit::DisplayId)`).
    pub id: u64,
    /// Stable display UUID string (when available from OS).
    pub uuid: Option<String>,
    /// Friendly monitor/projector label (e.g. `"EPSON PJ (1920×1080)"`).
    pub label: String,
    /// Physical or logical width in pixels.
    pub width: u32,
    /// Physical or logical height in pixels.
    pub height: u32,
    /// Whether this is the OS primary display.
    pub is_primary: bool,
}

/// Progress and result of the camera scan. The picture may show people, so it is only saved
/// when the user asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneScanStatus {
    /// What a running scan is doing, or `None` when idle.
    pub running: Option<String>,
    /// Whether a scanned picture is loaded.
    pub ready: bool,
    /// Whether to show that picture behind the shapes in the preview.
    pub show: bool,
    /// Whether the scan also found depth.
    pub depth: bool,
    /// Show the depth instead of the picture.
    pub show_depth: bool,
    /// Sweep the projected light through the scene from back to front.
    pub sweep: bool,
}

/// Plain-word audio source status shown in the Music panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AudioSignalStatus {
    #[default]
    Off,
    Hearing,
    VeryQuiet,
    Silent,
    NoDevice,
    /// Windows does not let the app listen.
    Blocked,
    /// The audio file is gone or can't be played.
    BadFile,
}

/// Live, non-persisted audio monitor readout for the Music panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioMonitorState {
    /// Post-PulseTracker, post-Hit-strength driving level per band (`> 1.0` means clipping).
    pub drive: [f32; 4],
    /// Raw normalized FFT band level (`0.0..=1.0`) for the incoming-sound tick.
    pub raw: [f32; 4],
    /// Plain-word status of the active audio source.
    pub status: AudioSignalStatus,
    /// Active OS audio device or file name, when known.
    pub device: Option<String>,
}

/// Shared GPUI entity owning Lumen Lab's [`AppState`], connected [`DisplayInfo`] list,
/// and active `InfoBar` hover help key.
///
/// Views mutate `state` inside `store.update(cx, ...)` and emit [`UiCommand`]s via
/// [`AppStoreEntity::emit_command`]. `lumenlab-app` subscribes once with
/// `cx.subscribe(&store, ...)` to handle OS/GPU/IO side effects.
pub struct AppStoreEntity {
    pub state: AppState,
    pub displays: Vec<DisplayInfo>,
    pub hover_help_key: Option<String>,
    pub scan: SceneScanStatus,
    /// The last scan, for picking objects and saving.
    pub scene: Option<Arc<SceneScan>>,
    pub masks: MaskEditor,
    /// Whether MCP clients may get pictures of the room. Never saved, so it is off at each start.
    pub share_pictures: bool,
    /// Whether MCP clients may get pictures of the main visual. Never saved either.
    pub share_look: bool,
    /// Where each moving setting of the current look is on its slider now.
    pub moving: BTreeMap<String, f64>,
    /// Where a hand holds a magnet to the picture, as parts of its width and height. Ferrofluid
    /// follows it. It changes no setting, so it is not saved and needs no Undo or notify.
    pub magnet: Option<[f64; 2]>,
    /// The setting whose movement is being chosen, such as `transforms.scale`.
    pub open_mover: Option<String>,
    /// Whether the Panels menu is open.
    pub panels_menu: bool,
    /// Whether the MCP panel in the top bar is open.
    pub mcp_open: bool,
    /// Whether the tempo panel in the top bar is open.
    pub tempo_open: bool,
    /// Which of the four lights of the beat is on.
    pub beat_light: Option<u8>,
    /// What an MCP client asked for last. Not saved.
    pub last_request: Option<McpRequest>,
    /// The panel closed last, which one click brings back.
    pub closed_panel: Option<PanelId>,
    /// Set when the store notifies only to show movement, which is not worth a save.
    pub only_moved: Cell<bool>,
    /// Live Music panel monitor state (drive levels, raw input, device status). Not saved.
    pub audio_monitor: AudioMonitorState,
    /// The pictures of the looks, by their `still_key`.
    pub stills: HashMap<u64, Arc<RenderImage>>,
    /// What the Pattern files panel shows. Not saved.
    pub pattern_files: PatternFilesView,
    looks: RefCell<LookList>,
    look_transition: Option<LookTransition>,
}

impl EventEmitter<UiCommand> for AppStoreEntity {}

impl AppStoreEntity {
    pub fn new(state: AppState) -> Self {
        Self {
            state,
            displays: Vec::new(),
            hover_help_key: None,
            scan: SceneScanStatus::default(),
            scene: None,
            masks: MaskEditor::default(),
            share_pictures: false,
            share_look: false,
            moving: BTreeMap::new(),
            magnet: None,
            open_mover: None,
            panels_menu: false,
            mcp_open: false,
            tempo_open: false,
            beat_light: None,
            last_request: None,
            closed_panel: None,
            only_moved: Cell::new(false),
            audio_monitor: AudioMonitorState::default(),
            stills: HashMap::new(),
            pattern_files: PatternFilesView::default(),
            looks: RefCell::default(),
            look_transition: None,
        }
    }

    /// All looks of the Looks panel. It is the same list until a look changes.
    pub fn looks(&self) -> Rc<Vec<Look>> {
        self.looks.borrow_mut().update(&self.state)
    }

    /// Saves the look of now and returns what to tell about it.
    pub fn save_look(&mut self) -> String {
        self.state.add_snapshot();
        let name = self.state.snapshots.last().map(|look| look.name.as_str());
        format!("Saved {}", name.unwrap_or("look"))
    }

    /// Changes the beat. It is not saved, so this is not worth a save.
    pub fn change_tempo(&mut self, change: impl FnOnce(&mut Tempo, Instant)) {
        let now = Instant::now();
        change(&mut self.state.tempo, now);
        self.beat_light = self.state.tempo.light(now);
        self.only_moved.set(true);
    }

    /// Selects a look, optionally gliding from the current scene over a beat span.
    pub fn select_look(&mut self, look: &SceneStateSnapshot, now: Instant) -> bool {
        if self.is_showing_look(look) {
            return false;
        }
        self.look_transition = None;
        self.only_moved.set(false);
        let Some(beat_count) = self.state.ui.look_transition_length.beats() else {
            self.state.load_snapshot(look, true);
            return true;
        };

        let start = self.state.effective_authored_scene_state();
        let apply_media = look.has_media();
        let mut target = start.clone();
        look.put_on(&mut target, apply_media, self.state.ui.lock_geometry);
        if target == start {
            return false;
        }

        let beats = self.state.tempo.at(now).map_or(0.0, |beat| {
            let on_the_beat = (beat.beats - beat.beats.round()).abs() < 1e-8;
            if on_the_beat {
                0.0
            } else {
                beat.beats - beat.beats.ceil()
            }
        });

        // Record one undo step for choosing the look, then keep the starting picture visible
        // until the beat-aligned transition begins.
        self.state.apply_scene_state_snapshot(&target, true, true);
        self.state
            .with_active_scene_snapshot(|scene| *scene = start.clone());
        self.look_transition = Some(LookTransition {
            start: start.clone(),
            target,
            last_applied: start,
            undo_len: self.state.history.undo_len(),
            beats,
            counted_at: now,
            beat_count,
        });
        self.only_moved.set(true);
        true
    }

    /// Advances a look transition using the shared beat or the default BPM when untapped.
    pub fn tick_look_transition(&mut self, now: Instant) -> bool {
        let Some(transition) = self.look_transition.as_mut() else {
            return false;
        };
        if self.state.effective_authored_scene_state() != transition.last_applied
            || self.state.history.undo_len() != transition.undo_len
        {
            self.look_transition = None;
            self.only_moved.set(false);
            return true;
        }

        let secs = now
            .saturating_duration_since(transition.counted_at)
            .as_secs_f64();
        transition.beats += secs * self.state.tempo.bpm() / 60.0;
        transition.counted_at = now;
        let progress = transition.beats / f64::from(transition.beat_count);
        // Adding up beats is off by a hair.
        if progress <= 1e-9 {
            return false;
        }
        if progress >= 1.0 - 1e-9 {
            self.state
                .apply_scene_state_snapshot(&transition.target, true, false);
            self.look_transition = None;
            return true;
        }

        let eased = apply_easing(EasingKind::EaseInOut, progress);
        let mut next = interpolate_state(&transition.start, &transition.target, eased);
        let discrete = if eased < 0.5 {
            &transition.start
        } else {
            &transition.target
        };
        next.media.clone_from(&discrete.media);
        next.active_media_id.clone_from(&discrete.active_media_id);
        next.generator.is_animated = discrete.generator.is_animated;
        if next == transition.last_applied {
            return false;
        }
        self.state.apply_scene_state_snapshot(&next, true, false);
        if let Some(transition) = self.look_transition.as_mut() {
            transition.last_applied = self.state.effective_authored_scene_state();
        }
        true
    }

    pub fn look_transition_active(&self) -> bool {
        self.look_transition.is_some()
    }

    /// How many beats a look change still takes, with the wait for its first beat.
    pub fn look_transition_beats_left(&self) -> Option<f64> {
        (self.look_transition.as_ref())
            .map(|transition| (f64::from(transition.beat_count) - transition.beats).max(0.0))
    }

    pub fn is_showing_look(&self, look: &SceneStateSnapshot) -> bool {
        let Some(transition) = self.look_transition.as_ref() else {
            return self.state.is_showing(look);
        };
        let mut target = self.state.effective_authored_scene_state();
        look.put_on(&mut target, look.has_media(), self.state.ui.lock_geometry);
        target == transition.target
    }

    /// Goes to the end of a running transition at once. Call it before something needs the chosen
    /// look and not a blend: Undo, or opening and closing another look.
    pub fn finish_look_transition(&mut self) {
        let Some(transition) = self.look_transition.take() else {
            return;
        };
        self.only_moved.set(false);
        // Something else changed the look since, and that counts.
        if self.state.effective_authored_scene_state() == transition.last_applied
            && self.state.history.undo_len() == transition.undo_len
        {
            self.state
                .apply_scene_state_snapshot(&transition.target, true, false);
        }
    }

    pub fn cancel_look_transition(&mut self) {
        self.look_transition = None;
        self.only_moved.set(false);
    }

    pub fn set_panel(&mut self, id: PanelId, open: bool) {
        self.state.ui.open_panels.set(id, open);
        self.closed_panel = (!open).then_some(id);
    }

    pub fn set_layout(&mut self, layout: PanelLayout) {
        self.state.ui.open_panels.pick(layout);
        self.closed_panel = None;
    }

    /// Emits a [`UiCommand`] to `lumenlab-app` subscribers.
    pub fn emit_command(&mut self, cmd: UiCommand, cx: &mut Context<Self>) {
        if let UiCommand::TriggerToast(ref msg) = cmd {
            self.state.notify(Some(msg.clone()));
        }
        cx.emit(cmd);
        cx.notify();
    }

    /// Updates the hovered/focused control key driving the Ableton-style bottom `InfoBar`.
    pub fn set_hover_help(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        if self.hover_help_key != key {
            self.hover_help_key = key;
            cx.notify();
        }
    }

    /// Resolves the active [`HelpEntry`] for the currently hovered control, if any.
    /// The name and tip of a control, as it is for the pattern of now.
    pub fn help_for(&self, id: &str) -> Option<&'static HelpEntry> {
        let scene = self.state.effective_authored_scene_state();
        get_help_for(id, scene.generator.generator_type)
    }

    pub fn active_help_entry(&self) -> Option<&'static HelpEntry> {
        self.help_for(self.hover_help_key.as_deref()?)
    }

    /// Replaces the known display list after monitor enumeration or hotplug.
    pub fn set_displays(&mut self, displays: Vec<DisplayInfo>, cx: &mut Context<Self>) {
        self.displays = displays;
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use lumenlab_core::{LookTransitionLength, Tempo, builtin_presets};

    use super::AppStoreEntity;

    fn different_builtin(store: &AppStoreEntity) -> lumenlab_core::SceneStateSnapshot {
        let state = &store.state;
        builtin_presets()
            .into_iter()
            .find(|preset| !state.is_showing(&preset.state))
            .expect("a built-in look differs from the default")
            .state
    }

    #[test]
    fn beat_transition_lands_on_target_and_is_one_undo_step() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let before = store.state.effective_authored_scene_state();
        let target = different_builtin(&store);
        store.state.ui.look_transition_length = LookTransitionLength::FourBeats;
        let undo_before = store.state.history.undo_len();
        let now = Instant::now();

        assert!(store.select_look(&target, now));
        assert!(store.look_transition_active());
        assert!(store.is_showing_look(&target));
        assert!(!store.state.is_showing(&target));
        assert!(!store.select_look(&target, now + Duration::from_millis(100)));
        assert!(store.tick_look_transition(now + Duration::from_secs(1)));
        let middle = store.state.effective_authored_scene_state();
        assert_ne!(middle, before);
        assert_ne!(middle, target);

        assert!(store.tick_look_transition(now + Duration::from_secs(2)));
        assert!(!store.look_transition_active());
        assert_eq!(store.state.effective_authored_scene_state(), target);
        assert_eq!(store.state.history.undo_len(), undo_before + 1);
        assert!(store.state.undo());
        assert_eq!(store.state.effective_authored_scene_state(), before);
    }

    #[test]
    fn editing_during_a_transition_keeps_the_current_scene() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let target = different_builtin(&store);
        store.state.ui.look_transition_length = LookTransitionLength::SixteenBeats;
        let now = Instant::now();

        assert!(store.select_look(&target, now));
        assert!(store.tick_look_transition(now + Duration::from_secs(2)));
        store
            .state
            .edit_scene(|scene| scene.color.hue = (scene.color.hue + 0.1).fract());
        let edited = store.state.effective_authored_scene_state();

        assert!(store.tick_look_transition(now + Duration::from_secs(3)));
        assert!(!store.look_transition_active());
        assert_eq!(store.state.effective_authored_scene_state(), edited);
    }

    #[test]
    fn tapped_tempo_starts_on_the_next_beat_and_sets_transition_length() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let target = different_builtin(&store);
        store.state.ui.look_transition_length = LookTransitionLength::FourBeats;
        let now = Instant::now();
        for beat in 0..4 {
            store.state.tempo.tap(now + Duration::from_secs(beat));
        }
        let selected_at = now + Duration::from_millis(3500);

        assert!(store.select_look(&target, selected_at));
        assert!(!store.tick_look_transition(selected_at + Duration::from_millis(490)));
        assert!(store.look_transition_active());
        assert!(store.tick_look_transition(selected_at + Duration::from_millis(4500)));
        assert_eq!(store.state.effective_authored_scene_state(), target);
    }

    #[test]
    fn a_new_beat_one_or_tempo_does_not_hold_up_a_transition() {
        let changes: [fn(&mut Tempo, Instant); 3] = [Tempo::beat_one, Tempo::tap, |tempo, at| {
            tempo.multiply(2.0, at)
        }];
        for change in changes {
            let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
            let target = different_builtin(&store);
            store.state.ui.look_transition_length = LookTransitionLength::EightBeats;
            let now = Instant::now();
            for beat in 0..4 {
                store.state.tempo.tap(now + Duration::from_secs(beat));
            }
            // Long into the song, at 60 beats per minute.
            let at = |secs| now + Duration::from_secs(600) + Duration::from_secs_f64(secs);
            assert!(store.select_look(&target, at(0.0)));
            assert!(store.tick_look_transition(at(4.0)));
            change(&mut store.state.tempo, at(4.3));
            let before = store.state.effective_authored_scene_state();
            assert!(store.tick_look_transition(at(4.4)));
            assert_ne!(store.state.effective_authored_scene_state(), before);
            assert!(store.look_transition_active(), "it jumped to the end");
            assert!(store.tick_look_transition(at(8.1)));
            assert!(!store.look_transition_active());
            assert_eq!(store.state.effective_authored_scene_state(), target);
        }
    }

    #[test]
    fn undo_and_redo_in_a_transition_give_whole_looks() {
        for secs in [0.0, 1.0] {
            let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
            let before = store.state.effective_authored_scene_state();
            let target = different_builtin(&store);
            store.state.ui.look_transition_length = LookTransitionLength::EightBeats;
            let now = Instant::now();
            assert!(store.select_look(&target, now));
            store.tick_look_transition(now + Duration::from_secs_f64(secs));
            assert!(store.look_transition_active());

            assert!(store.undo());
            assert!(!store.look_transition_active());
            assert_eq!(store.state.effective_authored_scene_state(), before);
            assert!(store.redo());
            assert_eq!(store.state.effective_authored_scene_state(), target);
        }
    }

    #[test]
    fn a_finished_transition_leaves_the_whole_look_behind_an_open_shape_look() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let id = store.state.add_projection_surface(None);
        let target = different_builtin(&store);
        store.state.ui.look_transition_length = LookTransitionLength::EightBeats;
        let now = Instant::now();
        assert!(store.select_look(&target, now));
        assert!(store.tick_look_transition(now + Duration::from_secs(1)));

        store.finish_look_transition();
        store
            .state
            .author_projection_surface_scene(Some(&id), false, None)
            .unwrap();
        assert!(!store.tick_look_transition(now + Duration::from_secs(2)));
        assert!(store.state.stop_scene_edit(true));
        assert_eq!(store.state.effective_authored_scene_state(), target);
    }

    #[test]
    fn a_still_look_starts_to_move_when_the_pattern_switches() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let mut target = different_builtin(&store);
        target.generator.is_animated = true;
        store.state.generator.is_animated = false;
        store.state.ui.look_transition_length = LookTransitionLength::FourBeats;
        let now = Instant::now();
        assert!(store.select_look(&target, now));
        store.tick_look_transition(now + Duration::from_millis(900));
        assert!(!store.state.generator.is_animated);
        store.tick_look_transition(now + Duration::from_millis(1100));
        assert!(store.look_transition_active());
        assert!(store.state.generator.is_animated);
    }

    #[test]
    fn undo_cancels_a_beat_transition_while_waiting_for_the_next_beat() {
        let mut store = AppStoreEntity::new(lumenlab_core::AppState::default());
        let before = store.state.effective_authored_scene_state();
        let target = different_builtin(&store);
        store.state.ui.look_transition_length = LookTransitionLength::FourBeats;
        let now = Instant::now();
        for beat in 0..4 {
            store.state.tempo.tap(now + Duration::from_secs(beat));
        }
        let selected_at = now + Duration::from_millis(3500);

        assert!(store.select_look(&target, selected_at));
        assert!(!store.tick_look_transition(selected_at + Duration::from_millis(490)));
        assert!(store.look_transition_active());
        assert!(store.state.undo());
        assert_eq!(store.state.effective_authored_scene_state(), before);

        assert!(store.tick_look_transition(selected_at + Duration::from_millis(500)));
        assert!(!store.look_transition_active());
        assert_eq!(store.state.effective_authored_scene_state(), before);
    }
}
