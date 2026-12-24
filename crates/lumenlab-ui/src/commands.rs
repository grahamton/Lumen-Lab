//! Application-level UI commands, display descriptors, and the shared GPUI
//! [`AppStoreEntity`] bridging `lumenlab-core`'s [`AppState`] with `lumenlab-ui` views.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, EventEmitter, RenderImage};
use lumenlab_core::{AppState, HelpEntry, PanelId, PanelLayout, SceneScan, Tempo, get_help_for};

use crate::look_pads::{Look, LookList};
use crate::mask_editor::MaskEditor;
use crate::mcp_panel::McpRequest;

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
    /// The pictures of the looks, by their `still_key`.
    pub stills: HashMap<u64, Arc<RenderImage>>,
    looks: RefCell<LookList>,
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
            stills: HashMap::new(),
            looks: RefCell::default(),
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
