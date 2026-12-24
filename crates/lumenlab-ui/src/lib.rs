//! `gpui-kit` (`gpui-fast`) UI foundation, dark VJ theme, keybindings,
//! zero-copy DirectComposition `wgpu` portal, sidebar controls, help modal,
//! and interactive 2D vector projection overlays for Lumen Lab.

pub mod actions;
pub mod commands;
mod controls;
pub mod help_modal;
pub mod mask_editor;
pub mod overlays;
pub mod picture_handles;
pub mod portal;
pub mod projection_panel;
pub mod sections;
pub mod sidebar;
pub mod theme;
pub mod widgets;

pub use actions::{
    CONTEXT_CALIBRATION, CONTEXT_WORKSPACE, CONTEXT_WORKSPACE_EDITING, CancelModalOrMode,
    CyclePatternMode, CyclePatternType, NextCorner, NudgeCorner, PrevCorner, Redo, SaveSnapshot,
    SelectCorner1, SelectCorner2, SelectCorner3, SelectCorner4, ToggleBlackout,
    ToggleCalibrationGrid, ToggleFreeze, ToggleFullscreen, ToggleHelp, ToggleRecord, ToggleSidebar,
    Undo, bind_lumen_keys,
};
pub use commands::{AppStoreEntity, DisplayInfo, SceneScanStatus, UiCommand};
pub use help_modal::{EmptyStateCard, HelpModalOverlay, open_help_dialog};
pub use mask_editor::{MaskEditor, MaskTool, Pick};
pub use overlays::{ProjectionCalibrationOverlay, ProjectionSurfaceEditorOverlay};
pub use picture_handles::PictureHandlesOverlay;
pub use portal::{
    DisplayFriendlyInfo, PhysicalRect, PortalEvent, PortalSurfaceHandle, WgpuPortalController,
    enumerate_display_friendly_names, friendly_name_for_display_id,
};
pub use projection_panel::{ASSISTANT_PORT, OutputPanelUiState, render_output_section};
pub use sections::{
    SliderBank, render_param_fader, render_param_row, render_section_color, render_section_effects,
    render_section_geometry, render_section_motion, render_section_presets,
};
pub use sidebar::{ControlsShell, OutputSectionRenderer};
pub use theme::{FONT, FONT_NARROW, SIDEBAR_WIDTH_PX, init_lumen_ui, palette};
pub use widgets::{
    AudioMeterBars, ConfirmButton, ConfirmButtonState, DeferredToastOverlay, FloatingStatusPills,
    LumenParamRow, LumenSlider, LumenSliderEvent, LumenSliderState, ParamRowConfig, RotaryKnob,
    RotaryKnobEvent, RotaryKnobState,
};
