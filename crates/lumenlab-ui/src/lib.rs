//! `gpui-kit` (`gpui-fast`) UI foundation, dark VJ theme, keybindings,
//! zero-copy DirectComposition `wgpu` portal, panels, help modal,
//! and interactive 2D vector projection overlays for Lumen Lab.

pub mod actions;
pub mod commands;
mod controls;
pub mod help_modal;
pub mod look_pads;
pub mod mask_editor;
pub mod mcp_panel;
pub mod overlays;
pub mod panels;
mod pattern_files_panel;
pub mod picture_handles;
pub mod portal;
pub mod projection_panel;
pub mod sections;
mod tempo_bar;
pub mod theme;
pub mod widgets;

pub use actions::{
    CONTEXT_CALIBRATION, CONTEXT_PANELS_MENU, CONTEXT_WORKSPACE, CONTEXT_WORKSPACE_EDITING,
    CancelModalOrMode, CyclePatternMode, CyclePatternType, NextCorner, NudgeCorner, PrevCorner,
    Redo, SaveSnapshot, SelectCorner1, SelectCorner2, SelectCorner3, SelectCorner4, SetBeatOne,
    TapTempo, ToggleBlackout, ToggleCalibrationGrid, ToggleFreeze, ToggleFullscreen, ToggleHelp,
    TogglePanelsMenu, ToggleRecord, ToggleSidebar, Undo, bind_lumen_keys,
};
pub use commands::{
    AppStoreEntity, AudioMonitorState, AudioSignalStatus, DisplayInfo, SceneScanStatus, UiCommand,
};
pub use help_modal::{EmptyStateCard, HelpModalOverlay, open_help_dialog};
pub use look_pads::Look;
pub use mask_editor::{MaskEditor, MaskTool, Pick};
pub use mcp_panel::{ASSISTANT_PORT, McpRequest};
pub use overlays::{ProjectionCalibrationOverlay, ProjectionSurfaceEditorOverlay};
pub use panels::PanelsShell;
pub use pattern_files_panel::{PatternFileRow, PatternFileState, PatternFilesView};
pub use picture_handles::PictureHandlesOverlay;
pub use portal::{
    DisplayFriendlyInfo, PhysicalRect, PortalEvent, PortalSurfaceHandle, WgpuPortalController,
    enumerate_display_friendly_names, friendly_name_for_display_id,
};
pub use projection_panel::{OutputPanelUiState, render_output_section};
pub use sections::{SliderBank, render_param_fader, render_param_row, render_section_presets};
pub use theme::{FONT, FONT_NARROW, init_lumen_ui, palette};
pub use widgets::{
    AudioMeterBars, ConfirmButton, ConfirmButtonState, DeferredToastOverlay, FloatingStatusPills,
    LumenParamRow, LumenSlider, LumenSliderEvent, LumenSliderState, ParamRowConfig, RotaryKnob,
    RotaryKnobEvent, RotaryKnobState,
};
