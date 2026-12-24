//! Declarative GPUI actions and context-scoped keyboard shortcuts for Lumen Lab.
//!
//! Scoping live-performance single-key bindings (`space`, `h`, `f`, `r`, `s`, `b`, `p`)
//! to [`CONTEXT_WORKSPACE`] and calibration corner keys (`1`-`4`, `tab`, `g`, arrows)
//! to [`CONTEXT_CALIBRATION`] ensures they never misfire while typing inside a
//! `gpui-kit` `Input` or modal focus trap.

use gpui_kit::{Action, App, KeyBinding, actions};
use serde::Deserialize;

/// Key context active on the main Lumen Lab workspace container.
pub const CONTEXT_WORKSPACE: &str = "Workspace";

/// Key context active while projection calibration or surface corner editing is open.
pub const CONTEXT_CALIBRATION: &str = "CalibrationOverlay";

/// Key context of the open Panels menu. It is inside the others, so its keys win.
pub const CONTEXT_PANELS_MENU: &str = "PanelsMenu";

/// Root key context while an overlay is open: both of the above. The overlays never take focus,
/// so their bindings only fire when the focused workspace element carries their context.
pub const CONTEXT_WORKSPACE_EDITING: &str = "Workspace CalibrationOverlay";

actions!(
    lumen,
    [
        /// Hide or show the panels (`H` or `Tab`).
        ToggleSidebar,
        /// Open or close the Panels menu (`L`).
        TogglePanelsMenu,
        /// Go to the next entry of the Panels menu.
        PanelsMenuNext,
        /// Go to the entry before it.
        PanelsMenuPrev,
        /// Open or close the panel, or use the layout.
        PanelsMenuPick,
        /// Close the Panels menu.
        PanelsMenuClose,
        /// Toggle main window fullscreen (`F`).
        ToggleFullscreen,
        /// Start or stop video recording (`R`).
        ToggleRecord,
        /// Freeze or resume global shader time (`Space`).
        ToggleFreeze,
        /// Save the current look into the snapshot shelf (`S`).
        SaveSnapshot,
        /// Toggle instant stage blackout (`B`).
        ToggleBlackout,
        /// Cycle alignment grid mode: off -> overlay -> replace (`P`).
        CyclePatternMode,
        /// Cycle alignment grid style: grid -> crosshair -> checker (`Shift+P`).
        CyclePatternType,
        /// Toggle the help dialog (`?`).
        ToggleHelp,
        /// Close active modal, calibration mode, or surface editor (`Escape`).
        CancelModalOrMode,
        /// Undo last parameter/layout gesture (`Ctrl+Z` / `Cmd+Z`).
        Undo,
        /// Redo last undone gesture (`Ctrl+Shift+Z` / `Cmd+Shift+Z` / `Ctrl+Y`).
        Redo,
        /// Select projection corner 1 (Top-Left, `1`).
        SelectCorner1,
        /// Select projection corner 2 (Top-Right, `2`).
        SelectCorner2,
        /// Select projection corner 3 (Bottom-Right, `3`).
        SelectCorner3,
        /// Select projection corner 4 (Bottom-Left, `4`).
        SelectCorner4,
        /// Cycle to next projection corner (`Tab`).
        NextCorner,
        /// Cycle to previous projection corner (`Shift+Tab`).
        PrevCorner,
        /// Toggle calibration warp guide grid visibility (`G`).
        ToggleCalibrationGrid,
    ]
);

/// Nudge the currently selected calibration corner or mask point by `(dx, dy)` step units.
///
/// The handler multiplies `(dx, dy)` by the active `projection.nudge_step` pixel setting.
/// `Shift+Arrow` emits `±10` while unmodified `Arrow` emits `±1`.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize, Action)]
#[action(namespace = lumen, no_json)]
pub struct NudgeCorner {
    pub dx: i32,
    pub dy: i32,
}

/// Registers all Lumen Lab keybindings scoped cleanly to [`CONTEXT_WORKSPACE`]
/// and [`CONTEXT_CALIBRATION`].
///
/// Call once during application bootstrap after [`crate::init_lumen_ui`].
pub fn bind_lumen_keys(cx: &mut App) {
    // `cmd` is the Win key on Windows, so only macOS gets it.
    let (undo, redo, redo_alt) = if cfg!(target_os = "macos") {
        ("cmd-z", "cmd-shift-z", "cmd-y")
    } else {
        ("ctrl-z", "ctrl-shift-z", "ctrl-y")
    };
    cx.bind_keys([
        // Workspace live-performance shortcuts
        KeyBinding::new("h", ToggleSidebar, Some(CONTEXT_WORKSPACE)),
        // Takes the place of stepping through the buttons, which Shift+Tab still does. While lining
        // up, Tab picks the next corner instead.
        KeyBinding::new("tab", ToggleSidebar, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("l", TogglePanelsMenu, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("down", PanelsMenuNext, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("right", PanelsMenuNext, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("tab", PanelsMenuNext, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("up", PanelsMenuPrev, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("left", PanelsMenuPrev, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("shift-tab", PanelsMenuPrev, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("enter", PanelsMenuPick, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("space", PanelsMenuPick, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("escape", PanelsMenuClose, Some(CONTEXT_PANELS_MENU)),
        KeyBinding::new("f", ToggleFullscreen, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("r", ToggleRecord, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("space", ToggleFreeze, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("s", SaveSnapshot, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("b", ToggleBlackout, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("p", CyclePatternMode, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("shift-p", CyclePatternType, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("?", ToggleHelp, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("shift-/", ToggleHelp, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new("escape", CancelModalOrMode, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new(undo, Undo, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new(redo, Redo, Some(CONTEXT_WORKSPACE)),
        KeyBinding::new(redo_alt, Redo, Some(CONTEXT_WORKSPACE)),
        // Calibration & surface-editor overlay shortcuts
        KeyBinding::new("escape", CancelModalOrMode, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("1", SelectCorner1, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("2", SelectCorner2, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("3", SelectCorner3, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("4", SelectCorner4, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("tab", NextCorner, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("shift-tab", PrevCorner, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new("g", ToggleCalibrationGrid, Some(CONTEXT_CALIBRATION)),
        KeyBinding::new(
            "up",
            NudgeCorner { dx: 0, dy: -1 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "down",
            NudgeCorner { dx: 0, dy: 1 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "left",
            NudgeCorner { dx: -1, dy: 0 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "right",
            NudgeCorner { dx: 1, dy: 0 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "shift-up",
            NudgeCorner { dx: 0, dy: -10 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "shift-down",
            NudgeCorner { dx: 0, dy: 10 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "shift-left",
            NudgeCorner { dx: -10, dy: 0 },
            Some(CONTEXT_CALIBRATION),
        ),
        KeyBinding::new(
            "shift-right",
            NudgeCorner { dx: 10, dy: 0 },
            Some(CONTEXT_CALIBRATION),
        ),
    ]);
}
