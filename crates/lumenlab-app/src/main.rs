//! Lumen Lab v2.0 — Native Rust (`gpui-kit` / `gpui-fast` + `wgpu`) desktop host.

mod assistant;
mod bridge;
mod cli;
mod clocks;
mod frame_pacer;
mod glide;
mod mcp;
mod movement;
mod pattern_files;
mod projector_window;
mod pulse;
mod runtime;
mod scan;
mod song_levels;
#[cfg(test)]
mod speed;
mod stills;

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::component::Root;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, ExternalPaths, FocusHandle,
    Focusable, InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, PathPromptOptions, Render, ScrollEvent,
    SharedString, Styled as _, Subscription, TaskExt as _, TitlebarOptions, Window, WindowBounds,
    WindowKind, WindowOptions, canvas, deferred, div, prelude::FluentBuilder as _, px, size,
};
use lumenlab_core::{
    AppState, GeneratorType, MediaAsset, MediaKind as CoreMediaKind, NO_DEPTH, PanelId,
    PatternMode, PersistenceError, ProjectionSourceContext, ProjectorView, SceneScan,
    SurfaceEditMode, Tempo, builtin_presets, create_starter_state, default_storage_path,
    export_project_json, has_renderable_projection_surface, import_project_json,
    load_storage_from_path,
};
use lumenlab_gpu::{GpuEngine, PresentStatus, SCAN_BACKDROP_KEY, SCAN_DEPTH_KEY};
use lumenlab_io::{
    GamepadAction, MediaKind as IoMediaKind, RecordingFormat, classify_media_path, load_image,
    path_to_file_url, save_png,
};
use lumenlab_ui::{
    AppStoreEntity, CONTEXT_WORKSPACE, CONTEXT_WORKSPACE_EDITING, CancelModalOrMode,
    CyclePatternMode, CyclePatternType, DeferredToastOverlay, DisplayInfo, EmptyStateCard,
    FloatingStatusPills, HelpModalOverlay, NextCorner, NudgeCorner, PanelsShell, PatternFileState,
    PictureHandlesOverlay, PortalEvent, PrevCorner, ProjectionCalibrationOverlay,
    ProjectionSurfaceEditorOverlay, Redo, SaveSnapshot, SelectCorner1, SelectCorner2,
    SelectCorner3, SelectCorner4, SetBeatOne, TapTempo, ToggleBlackout, ToggleCalibrationGrid,
    ToggleFreeze, ToggleFullscreen, ToggleHelp, TogglePanelsMenu, ToggleRecord, ToggleSidebar,
    UiCommand, Undo, WgpuPortalController, bind_lumen_keys, friendly_name_for_display_id,
    init_lumen_ui, palette,
};

use crate::cli::{CliOptions, SingleInstanceGuard};
use crate::frame_pacer::{FrameLog, FramePacer};
use crate::pattern_files::{PatternFiles, is_pattern_file};
use crate::projector_window::{attach_portal_to_gpu, open_projector_window};
use crate::runtime::EngineRuntime;
use crate::scan::{ScanEvent, ScanSession};
use crate::stills::Stills;

fn debug_input_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("LUMEN_DEBUG_INPUT").is_some())
}

/// Extracts the native Win32 `HWND` for `request_win32_redraw`.
#[cfg(target_os = "windows")]
fn extract_win32_hwnd(window: &Window) -> Option<isize> {
    match raw_window_handle::HasWindowHandle::window_handle(window)
        .ok()?
        .as_raw()
    {
        raw_window_handle::RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
fn extract_win32_hwnd(_window: &Window) -> Option<isize> {
    None
}

/// Requests a coalesced Win32 `WM_PAINT` on `hwnd`.
///
/// Workaround for an upstream bug in `gpui-fast-windows 0.1.23`: `draw_composed` omits
/// `frame_schedule::schedule_frame(window)` (unlike `draw`), so once any view invalidates
/// during a composed frame, `WindowInvalidator::dirty` latches `true` while
/// `FrameRequest::pending` stays `false`, preventing future `cx.notify()` calls from waking
/// `WM_PAINT`. `InvalidateRect(..., NULL, FALSE)` safely breaks that latch with zero idle cost.
#[cfg(target_os = "windows")]
#[inline]
fn request_win32_redraw(hwnd: Option<isize>) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn InvalidateRect(hwnd: isize, lp_rect: *const std::ffi::c_void, erase: i32) -> i32;
    }
    if let Some(h) = hwnd
        && h != 0
    {
        unsafe {
            InvalidateRect(h, std::ptr::null(), 0);
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[inline]
fn request_win32_redraw(_hwnd: Option<isize>) {}

/// Frames per second of a recording. Encoding 4K at 60 is more than many computers can keep up with.
fn recording_fps(width: u32, height: u32) -> u32 {
    if width * height > 2560 * 1600 { 30 } else { 60 }
}

fn now_unix_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

fn default_user_dir() -> PathBuf {
    #[cfg(windows)]
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let videos = PathBuf::from(&profile).join("Videos");
        if videos.is_dir() {
            return videos;
        }
        let docs = PathBuf::from(&profile).join("Documents");
        if docs.is_dir() {
            return docs;
        }
        return PathBuf::from(profile);
    }
    #[cfg(not(windows))]
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home);
    }
    std::env::temp_dir()
}

fn save_scan(scan: &SceneScan, folder: &Path) -> Result<(), String> {
    fs::create_dir_all(folder).map_err(|err| err.to_string())?;
    let pictures = [
        ("scan.png", Some(&scan.picture)),
        ("scan-dark-detail.png", scan.dark_detail.as_ref()),
        ("scan-depth.png", scan.depth.as_ref()),
    ];
    for (name, view) in pictures {
        if let Some(v) = view {
            save_png(&folder.join(name), v.width, v.height, &v.rgba8)
                .map_err(|err| err.to_string())?;
        }
    }
    Ok(())
}

fn scan_folder() -> PathBuf {
    default_user_dir().join("Lumen Lab scan")
}

fn load_scan(folder: &Path) -> Result<SceneScan, String> {
    let load = |name: &str| {
        load_image(&folder.join(name).to_string_lossy()).map(|image| ProjectorView {
            width: image.width,
            height: image.height,
            rgba8: image.rgba8,
        })
    };
    let picture = load("scan.png").map_err(|err| err.to_string())?;
    Ok(SceneScan::new(
        picture,
        load("scan-dark-detail.png").ok(),
        load("scan-depth.png").ok(),
    ))
}

/// Makes `scene` the current scan. Returns whether it has depth.
fn use_scan(
    scene: SceneScan,
    gpu: &mut GpuEngine,
    store: &Entity<AppStoreEntity>,
    cx: &mut App,
) -> Result<bool, String> {
    let mut upload = |key: &str, view: &ProjectorView| {
        gpu.upload_media_rgba8(key, view.width, view.height, &view.rgba8)
            .map_err(|err| err.to_string())
    };
    upload(SCAN_BACKDROP_KEY, &scene.picture)?;
    if let Some(depth) = &scene.depth {
        upload(SCAN_DEPTH_KEY, depth)?;
    }
    let has_depth = scene.depth.is_some();
    let scene = Arc::new(scene);
    // Gets picking ready, so the first click does not wait for it.
    let prepare = Arc::clone(&scene);
    std::thread::spawn(move || {
        prepare.patches();
    });
    store.update(cx, |s, cx| {
        s.scene = Some(scene);
        s.scan.ready = true;
        s.scan.depth = has_depth;
        s.scan.show = true;
        cx.notify();
    });
    Ok(has_depth)
}

fn collect_displays(cx: &App) -> Vec<DisplayInfo> {
    cx.displays()
        .into_iter()
        .enumerate()
        .map(|(index, display)| {
            let bounds = display.bounds();
            let width = f32::from(bounds.size.width).round().max(1.0) as u32;
            let height = f32::from(bounds.size.height).round().max(1.0) as u32;
            let friendly = friendly_name_for_display_id(display.id());
            let base_label = friendly.unwrap_or_else(|| format!("Display {}", index + 1));
            let label = format!("{base_label} ({width}×{height})");
            DisplayInfo {
                id: u64::from(display.id()),
                uuid: display.uuid().ok().map(|u| u.to_string()),
                label,
                width,
                height,
                is_primary: index == 0,
            }
        })
        .collect()
}

fn has_visual_source(state: &AppState) -> bool {
    let effective = state.effective_authored_scene_state();
    if effective.media.is_some() || effective.generator.generator_type != GeneratorType::None {
        return true;
    }
    if state.projection.blackout || state.projection.pattern_mode != PatternMode::Off {
        return true;
    }
    let ctx = ProjectionSourceContext {
        live_state: Some(state.live_scene_snapshot()),
        media_library: &state.media_library,
        scenes: &state.scenes,
        user_presets: &state.user_presets,
        builtin_presets: builtin_presets(),
        active_scene_id: state.active_authored_scene_id(),
        active_scene_draft_state: state.active_authored_scene_draft_state(),
    };
    has_renderable_projection_surface(&state.projection, &ctx)
}

fn new_media_id() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    format!("media-{}", now.map(|d| d.as_nanos()).unwrap_or(0))
}

fn load_media_path_into_state(path: &Path, state: &mut AppState) -> Result<String, String> {
    let kind = classify_media_path(path).ok_or_else(|| {
        format!(
            "Unsupported media file: {}",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        )
    })?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Media".to_string());
    let media_kind = match kind {
        IoMediaKind::Image => CoreMediaKind::Image,
        IoMediaKind::Video => CoreMediaKind::Video,
    };
    let url = path_to_file_url(path);
    let mut asset = MediaAsset::new(new_media_id(), media_kind, url, name.clone());
    asset.persist_mode = Some("file".to_string());
    state.push_undo();
    state.reset_for_upload();
    state.add_media_asset(asset, true);
    Ok(name)
}

const TOAST_DURATION: Duration = Duration::from_millis(1800);

/// Sets `state.toast` and schedules an automatic 1.8s expiry guarded by `toast.id`
/// so newer toasts are never prematurely dismissed.
fn trigger_deferred_toast(
    store: &Entity<AppStoreEntity>,
    message: impl Into<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let toast_id = store.update(cx, |s, cx| {
        s.state.notify(Some(message.into()));
        cx.notify();
        s.state.toast.as_ref().map(|t| t.id)
    });
    if let Some(id) = toast_id {
        schedule_toast_expiry(store.clone(), id, window, cx);
    }
}

fn schedule_toast_expiry(
    store: Entity<AppStoreEntity>,
    toast_id: u64,
    window: &mut Window,
    cx: &mut App,
) {
    window
        .spawn(cx, async move |cx| {
            cx.background_executor().timer(TOAST_DURATION).await;
            let _ = cx.update(|_, cx| {
                store.update(cx, |s, cx| {
                    if s.state.toast.as_ref().is_some_and(|t| t.id == toast_id) {
                        s.state.toast = None;
                        cx.notify();
                    }
                });
            });
        })
        .detach();
}

/// Main control window hosting the zero-copy `wgpu` canvas, the panels around it,
/// projection overlays, help modal, status pills, keyboard actions, and 60–120fps render loop.
struct MainWorkspaceView {
    focus_handle: FocusHandle,
    /// Whether T is held, as Windows repeats a key that is held.
    is_tap_held: bool,
    hwnd: Option<isize>,
    store: Entity<AppStoreEntity>,
    panels: Entity<PanelsShell>,
    picture_handles: Entity<PictureHandlesOverlay>,
    calibration_overlay: Entity<ProjectionCalibrationOverlay>,
    surface_overlay: Entity<ProjectionSurfaceEditorOverlay>,
    portal: WgpuPortalController,
    gpu: Rc<RefCell<GpuEngine>>,
    runtime: Rc<RefCell<EngineRuntime>>,
    projector_handle: Rc<RefCell<Option<AnyWindowHandle>>>,
    preview_size: Rc<Cell<[u32; 2]>>,
    projector_size: Rc<Cell<[u32; 2]>>,
    scan: Rc<RefCell<Option<ScanSession>>>,
    pattern_files: Rc<RefCell<PatternFiles>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for MainWorkspaceView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainWorkspaceView {
    fn new(
        window: &mut Window,
        gpu: Rc<RefCell<GpuEngine>>,
        runtime: Rc<RefCell<EngineRuntime>>,
        pattern_files: Rc<RefCell<PatternFiles>>,
        store: Entity<AppStoreEntity>,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let hwnd = extract_win32_hwnd(window);
        window.focus(&focus_handle, cx);
        let focus_first_frame = focus_handle.clone();
        window.on_next_frame(move |window, cx| {
            window.focus(&focus_first_frame, cx);
        });

        let panels = cx.new(|cx| PanelsShell::new(store.clone(), cx));
        let picture_handles = cx.new(|cx| PictureHandlesOverlay::new(store.clone(), cx));
        let calibration_overlay = cx.new(|cx| ProjectionCalibrationOverlay::new(store.clone(), cx));
        let surface_overlay = cx.new(|cx| ProjectionSurfaceEditorOverlay::new(store.clone(), cx));

        let portal = WgpuPortalController::attach(window)
            .expect("failed to attach wgpu portal to main window");

        let scale = window.scale_factor();
        let vp = window.viewport_size();
        // More than the picture needs, as its buffers are best not replaced later.
        let init_w = ((f32::from(vp.width) * scale).round() as u32).max(1);
        let init_h = ((f32::from(vp.height) * scale).round() as u32).max(1);
        let preview_size = Rc::new(Cell::new([init_w, init_h]));
        let projector_size = Rc::new(Cell::new([1920, 1080]));
        let projector_handle: Rc<RefCell<Option<AnyWindowHandle>>> = Rc::new(RefCell::new(None));
        let scan = Rc::new(RefCell::new(None));

        attach_portal_to_gpu(
            &mut gpu.borrow_mut(),
            "main",
            portal.surface_handle(),
            init_w,
            init_h,
        );
        log::info!(
            "Main portal attached: has_output={}, is_composition={}, init={}x{}",
            gpu.borrow().has_output("main"),
            portal.is_composition(),
            init_w,
            init_h,
        );
        if let Err(err) = portal.commit_composition() {
            log::warn!("Initial main composition commit failed: {err:#}");
        }

        let gpu_ev = Rc::clone(&gpu);
        let size_ev = Rc::clone(&preview_size);
        let portal_ev = portal.clone();
        portal.set_on_event(move |event| match event {
            PortalEvent::BoundsChanged(rect) => {
                if debug_input_enabled() {
                    log::info!(
                        "[LUMEN_DEBUG_INPUT] PortalEvent::BoundsChanged({}x{} at {},{})",
                        rect.width,
                        rect.height,
                        rect.x,
                        rect.y
                    );
                }
                if !rect.is_empty() {
                    size_ev.set([rect.width, rect.height]);
                    if let Err(err) =
                        gpu_ev
                            .borrow_mut()
                            .resize_output("main", rect.width, rect.height)
                    {
                        log::warn!("Main output resize failed: {err}");
                    } else if let Err(err) = portal_ev.commit_composition() {
                        log::warn!("Main resize composition commit failed: {err:#}");
                    }
                }
            }
            PortalEvent::VisualRecreated(new_handle) => {
                let [w, h] = size_ev.get();
                attach_portal_to_gpu(&mut gpu_ev.borrow_mut(), "main", new_handle, w, h);
                if let Err(err) = portal_ev.commit_composition() {
                    log::warn!("Main visual-recreated composition commit failed: {err:#}");
                }
            }
            PortalEvent::VisibilityChanged(_) => {}
        });

        // Initial OS display list population (prefer secondary projector display if present).
        let initial_displays = collect_displays(cx);
        store.update(cx, |s, cx| {
            if s.state.projection.display_id.is_none()
                && let Some(preferred) = initial_displays
                    .iter()
                    .find(|d| !d.is_primary)
                    .or_else(|| initial_displays.first())
            {
                s.state.projection.display_id = Some(preferred.id.to_string());
            }
            s.set_displays(initial_displays, cx);
        });

        let mut subscriptions = Vec::new();

        // Removing a focused control (tab switch, hidden panel) must not kill the shortcuts.
        subscriptions.push(cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.focus_handle, cx);
        }));

        subscriptions.push(cx.observe(&panels, |_, _, cx| cx.notify()));

        // Mark autosave dirty and re-render whenever AppStoreEntity notifies.
        // Hover help also notifies the store, but it is not worth a save.
        let runtime_obs = Rc::clone(&runtime);
        let mut last_hover_help = store.read(cx).hover_help_key.clone();
        subscriptions.push(cx.observe(&store, move |_, store, cx| {
            let hover_help = &store.read(cx).hover_help_key;
            let only_hovered = *hover_help != last_hover_help;
            if only_hovered {
                last_hover_help.clone_from(hover_help);
            }
            let only_moved = store.read(cx).only_moved.take();
            // A look transition is saved when it ends.
            if !(only_hovered || only_moved || store.read(cx).look_transition_active()) {
                runtime_obs.borrow_mut().mark_autosave_dirty();
            }
            if debug_input_enabled() {
                let snap = store.read(cx);
                let s = &snap.state;
                log::info!(
                    "[LUMEN_DEBUG_INPUT] store notify: gen={:?} scale={:.2} slices={} sym={} pause={} undo={} open={} hover={:?}",
                    s.generator.generator_type,
                    s.transforms.scale,
                    s.symmetry.slices,
                    s.symmetry.enabled,
                    s.ui.global_pause,
                    s.history.undo_len(),
                    s.ui.controls_open,
                    snap.hover_help_key,
                );
            }
            cx.notify();
            request_win32_redraw(hwnd);
        }));

        // Handle UI side-effect commands (file dialogs, 4K export, recording, projector window).
        subscriptions.push(cx.subscribe_in(
            &store,
            window,
            |this, _store, cmd: &UiCommand, window, cx| {
                this.handle_ui_command(cmd.clone(), window, cx);
            },
        ));

        // Clean teardown on window close: flush autosave, stop recording, close projector window.
        let runtime_close = Rc::clone(&runtime);
        let gpu_close = Rc::clone(&gpu);
        let store_close = store.clone();
        let proj_close = Rc::clone(&projector_handle);
        let portal_close = portal.clone();
        let files_close = Rc::clone(&pattern_files);
        window.on_window_should_close(cx, move |window, cx| {
            if let Some(proj) = proj_close.borrow_mut().take() {
                let _ = proj.update(cx, |_, win, _| win.remove_window());
            }
            store_close.update(cx, |s, _| {
                let mut rt = runtime_close.borrow_mut();
                let _ = rt.stop_recording(&mut s.state);
                rt.flush_autosave(&mut s.state);
            });
            gpu_close.borrow_mut().detach_output("projector");
            gpu_close.borrow_mut().detach_output("main");
            let _ = portal_close.detach(window);
            files_close.borrow_mut().close();
            true
        });

        // Kick off the unified render & I/O loop. A thread wakes it at the pace of the screen, so
        // the Win32 message pump and GPUI UI thread never wait for it.
        start_render_loop(
            window,
            hwnd,
            store.clone(),
            Rc::clone(&gpu),
            Rc::clone(&runtime),
            Rc::clone(&preview_size),
            Rc::clone(&projector_size),
            Rc::clone(&projector_handle),
            Rc::clone(&scan),
            Rc::clone(&pattern_files),
            cx,
        );

        Self {
            focus_handle,
            is_tap_held: false,
            hwnd,
            store,
            panels,
            picture_handles,
            calibration_overlay,
            surface_overlay,
            portal,
            gpu,
            runtime,
            projector_handle,
            preview_size,
            projector_size,
            scan,
            pattern_files,
            _subscriptions: subscriptions,
        }
    }

    fn show_toast(&self, msg: impl Into<String>, window: &mut Window, cx: &mut Context<Self>) {
        trigger_deferred_toast(&self.store, msg, window, cx);
    }

    fn handle_dropped_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (patterns, others): (Vec<_>, Vec<_>) =
            (paths.paths().iter()).partition(|path| is_pattern_file(path));
        if !patterns.is_empty() {
            self.pattern_files.borrow_mut().add_all(patterns);
        }
        if let Some(first) = others.first() {
            let res = self.store.update(cx, |s, cx| {
                let out = load_media_path_into_state(first, &mut s.state);
                cx.notify();
                out
            });
            match res {
                Ok(name) => {
                    let mut rt = self.runtime.borrow_mut();
                    rt.clear_failed_media();
                    rt.mark_autosave_dirty();
                    drop(rt);
                    self.show_toast(format!("Loaded {name}"), window, cx);
                }
                Err(err) => {
                    self.show_toast(err, window, cx);
                }
            }
        }
    }

    fn handle_ui_command(&mut self, cmd: UiCommand, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            UiCommand::OpenMediaFile => {
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open Image or Video".into()),
                });
                let store = self.store.clone();
                let runtime = Rc::clone(&self.runtime);
                cx.spawn_in(window, async move |_, cx| {
                    if let Ok(Ok(Some(paths))) = receiver.await
                        && let Some(path) = paths.first()
                    {
                        let _ = cx.update(|window, cx| {
                            let res = store.update(cx, |s, cx| {
                                let out = load_media_path_into_state(path, &mut s.state);
                                cx.notify();
                                out
                            });
                            match res {
                                Ok(name) => {
                                    let mut rt = runtime.borrow_mut();
                                    rt.clear_failed_media();
                                    rt.mark_autosave_dirty();
                                    drop(rt);
                                    trigger_deferred_toast(
                                        &store,
                                        format!("Loaded {name}"),
                                        window,
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    trigger_deferred_toast(&store, err, window, cx);
                                }
                            }
                        });
                    }
                })
                .detach();
            }
            UiCommand::PickPatternFile => {
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: Some("Add Pattern (.lumenpattern)".into()),
                });
                let files = Rc::clone(&self.pattern_files);
                cx.spawn_in(window, async move |_, _| {
                    if let Ok(Ok(Some(paths))) = receiver.await {
                        files.borrow_mut().add_all(&paths);
                    }
                })
                .detach();
            }
            UiCommand::TurnOnPatternFile(path) => self.pattern_files.borrow_mut().turn_on(&path),
            UiCommand::RemovePatternFile(path) => {
                let mut files = self.pattern_files.borrow_mut();
                let told = files.remove(&path, &mut self.gpu.borrow_mut());
                drop(files);
                self.show_toast(told.unwrap_or_else(|problem| problem), window, cx);
            }
            UiCommand::ShowPatternFile(path) => cx.reveal_path(&path),
            UiCommand::ClosePatternProblem => self.pattern_files.borrow_mut().close_problem(),
            UiCommand::SaveProjectFile => {
                let receiver =
                    cx.prompt_for_new_path(&default_user_dir(), Some("lumenlab-project.json"));
                let store = self.store.clone();
                cx.spawn_in(window, async move |_, cx| {
                    if let Ok(Ok(Some(mut path))) = receiver.await {
                        if path.extension().is_none() {
                            path.set_extension("json");
                        }
                        let _ = cx.update(|window, cx| {
                            let json_res = export_project_json(&store.read(cx).state);
                            match json_res.and_then(|j| fs::write(&path, j).map_err(Into::into)) {
                                Ok(()) => {
                                    trigger_deferred_toast(
                                        &store,
                                        format!("Saved project to {}", path.display()),
                                        window,
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    trigger_deferred_toast(
                                        &store,
                                        format!("Failed to save project: {err}"),
                                        window,
                                        cx,
                                    );
                                }
                            }
                        });
                    }
                })
                .detach();
            }
            UiCommand::LoadProjectFile => {
                let receiver = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Load Lumen Lab Project (.json)".into()),
                });
                let store = self.store.clone();
                let runtime = Rc::clone(&self.runtime);
                cx.spawn_in(window, async move |_, cx| {
                    if let Ok(Ok(Some(paths))) = receiver.await
                        && let Some(path) = paths.first()
                    {
                        let _ = cx.update(|window, cx| match fs::read_to_string(path) {
                            Ok(raw) => {
                                let res = store.update(cx, |s, cx| {
                                    let out = import_project_json(&mut s.state, &raw);
                                    cx.notify();
                                    out
                                });
                                match res {
                                    Ok(()) => {
                                        let mut rt = runtime.borrow_mut();
                                        rt.clear_failed_media();
                                        rt.mark_autosave_dirty();
                                        drop(rt);
                                        trigger_deferred_toast(
                                            &store,
                                            "Project loaded",
                                            window,
                                            cx,
                                        );
                                    }
                                    Err(err) => {
                                        trigger_deferred_toast(
                                            &store,
                                            format!("Unable to load project: {err}"),
                                            window,
                                            cx,
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                trigger_deferred_toast(
                                    &store,
                                    format!("Read error: {err}"),
                                    window,
                                    cx,
                                );
                            }
                        });
                    }
                })
                .detach();
            }
            UiCommand::Export4kPng => {
                let default_name = format!("LumenLab_{}.png", now_unix_ms() as u64);
                let receiver = cx.prompt_for_new_path(&default_user_dir(), Some(&default_name));
                let store = self.store.clone();
                let gpu = Rc::clone(&self.gpu);
                let runtime = Rc::clone(&self.runtime);
                cx.spawn_in(window, async move |_, cx| {
                    if let Ok(Ok(Some(mut path))) = receiver.await {
                        if path.extension().is_none() {
                            path.set_extension("png");
                        }
                        let _ = cx.update(|window, cx| {
                            let state = store.read(cx).state.clone();
                            let res = runtime.borrow().export_4k_png(
                                &state,
                                &mut gpu.borrow_mut(),
                                &path,
                                3840,
                            );
                            match res {
                                Ok(saved) => {
                                    trigger_deferred_toast(
                                        &store,
                                        format!("Exported 4K PNG: {}", saved.display()),
                                        window,
                                        cx,
                                    );
                                }
                                Err(err) => {
                                    trigger_deferred_toast(
                                        &store,
                                        format!("4K PNG export failed: {err}"),
                                        window,
                                        cx,
                                    );
                                }
                            }
                        });
                    }
                })
                .detach();
            }
            UiCommand::ToggleRecord => {
                self.toggle_recording(window, cx);
            }
            UiCommand::ToggleFullscreen => {
                window.toggle_fullscreen();
            }
            UiCommand::OpenProjectionWindow(display_id) => {
                if let Some(existing) = self.projector_handle.borrow_mut().take() {
                    let _ = existing.update(cx, |_, win, _| win.remove_window());
                    self.gpu.borrow_mut().detach_output("projector");
                }
                let open_task = open_projector_window(
                    display_id,
                    Rc::clone(&self.gpu),
                    self.store.clone(),
                    Rc::clone(&self.projector_size),
                    Rc::clone(&self.projector_handle),
                    cx,
                );
                let store = self.store.clone();
                let proj_slot = Rc::clone(&self.projector_handle);
                cx.spawn_in(window, async move |_, cx| match open_task.await {
                    Ok(handle) => {
                        *proj_slot.borrow_mut() = Some(handle);
                        let _ = cx.update(|_, cx| {
                            store.update(cx, |s, cx| {
                                s.state.projection.output_window_open = true;
                                cx.notify();
                            });
                        });
                    }
                    Err(err) => {
                        let _ = cx.update(|window, cx| {
                            trigger_deferred_toast(
                                &store,
                                format!("Could not open projector window: {err}"),
                                window,
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }
            UiCommand::CloseProjectionWindow => {
                if let Some(handle) = self.projector_handle.borrow_mut().take() {
                    let _ = handle.update(cx, |_, win, _| win.remove_window());
                }
                self.gpu.borrow_mut().detach_output("projector");
                self.store.update(cx, |s, cx| {
                    s.state.projection.output_window_open = false;
                    cx.notify();
                });
            }
            UiCommand::StartSceneScan => self.start_scene_scan(window, cx),
            UiCommand::CancelSceneScan => {
                self.scan.borrow_mut().take();
                self.store.update(cx, |s, cx| {
                    s.scan.running = None;
                    cx.notify();
                });
                self.show_toast("Scan cancelled", window, cx);
            }
            UiCommand::SaveSceneScan => {
                let folder = scan_folder();
                let saved = self.store.read(cx).scene.as_ref();
                let toast = match saved.map(|s| save_scan(s, &folder)) {
                    Some(Ok(())) => format!("Scan saved in {}", folder.display()),
                    Some(Err(message)) => format!("Could not save the scan: {message}"),
                    None => return,
                };
                self.show_toast(toast, window, cx);
            }
            UiCommand::LoadSceneScan => {
                let folder = scan_folder();
                let toast = match load_scan(&folder)
                    .and_then(|scene| use_scan(scene, &mut self.gpu.borrow_mut(), &self.store, cx))
                {
                    Ok(_) => "Saved scan loaded".to_string(),
                    Err(message) => format!("Could not load a scan: {message}"),
                };
                self.show_toast(toast, window, cx);
            }
            UiCommand::RefreshDisplays => {
                let displays = collect_displays(cx);
                self.store.update(cx, |s, cx| s.set_displays(displays, cx));
            }
            UiCommand::TriggerToast(msg) => {
                self.show_toast(msg, window, cx);
            }
        }
    }

    fn start_scene_scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The laptop screen is not a projector: on a single display there is nothing to scan.
        let problem = if collect_displays(cx).len() < 2 {
            Some("No projector found. Press Win+P and choose Extend")
        } else if !self.gpu.borrow().has_output("projector") {
            Some("Open the output window on the projector first")
        } else {
            None
        };
        if let Some(problem) = problem {
            self.show_toast(problem, window, cx);
            return;
        }
        *self.scan.borrow_mut() = Some(ScanSession::start(self.projector_size.get()));
        self.store.update(cx, |s, cx| {
            s.scan.running = Some("Starting the camera".into());
            cx.notify();
        });
    }

    fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_active = self.runtime.borrow().is_recording();
        if is_active {
            let res = self.store.update(cx, |s, cx| {
                let out = self.runtime.borrow_mut().stop_recording(&mut s.state);
                cx.notify();
                out
            });
            match res {
                Ok(Some(summary)) => {
                    self.show_toast(
                        format!(
                            "Saved video ({} frames) to {}",
                            summary.frames_written,
                            summary.output_path.display()
                        ),
                        window,
                        cx,
                    );
                }
                Ok(None) => {}
                Err(err) => {
                    self.show_toast(format!("Recording stop error: {err}"), window, cx);
                }
            }
        } else {
            let [w, h] = if self.gpu.borrow().has_output("projector") {
                self.projector_size.get()
            } else {
                self.preview_size.get()
            };
            // Video encoders need even sizes.
            let [w, h] = [(w & !1).max(2), (h & !1).max(2)];
            let out_path =
                default_user_dir().join(format!("LumenLab_Rec_{}.mp4", now_unix_ms() as u64));
            let res = self.store.update(cx, |s, cx| {
                let out = self.runtime.borrow_mut().start_recording(
                    &mut s.state,
                    w,
                    h,
                    recording_fps(w, h),
                    RecordingFormat::Mp4,
                    out_path.clone(),
                );
                cx.notify();
                out
            });
            match res {
                Ok(()) => {
                    self.show_toast("Recording · press R to stop", window, cx);
                }
                Err(err) => {
                    self.show_toast(format!("Could not start recording: {err}"), window, cx);
                }
            }
        }
    }

    fn nudge_selected_corner(
        &mut self,
        dx_units: i32,
        dy_units: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scale = window.scale_factor().max(0.1) as f64;
        let [pw, ph] = self.preview_size.get();
        let vw = (pw as f64 / scale).max(1.0);
        let vh = (ph as f64 / scale).max(1.0);
        self.store.update(cx, |s, cx| {
            let proj = &s.state.projection;
            let step = proj.nudge_step.max(1) as f64;
            let (dx, dy) = (f64::from(dx_units) * step, f64::from(dy_units) * step);
            if proj.editing_surfaces && proj.surface_edit_mode == SurfaceEditMode::Warp {
                if s.state.nudge_projection_surface(dx, dy, [vw, vh]) {
                    cx.notify();
                }
                return;
            }
            if !proj.calibrating {
                return;
            }
            s.state.nudge_projection_corner(dx, dy, [vw, vh]);
            cx.notify();
        });
    }
}

impl Render for MainWorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (
            controls_open,
            help_open,
            recording_active,
            recording_secs,
            blackout_active,
            storage_notice,
            toast_message,
            is_empty_canvas,
            editing_corners,
            frozen,
        ) = {
            let s = &self.store.read(cx).state;
            (
                s.ui.controls_open,
                s.ui.help_open,
                s.recording.is_active,
                s.recording.progress.floor().max(0.0) as u32,
                s.projection.blackout,
                s.ui.storage_notice.clone().map(SharedString::from),
                s.toast
                    .as_ref()
                    .map(|t| SharedString::from(t.message.clone())),
                !has_visual_source(s),
                s.projection.calibrating || s.projection.editing_surfaces,
                s.ui.global_pause,
            )
        };
        let missing_pattern = {
            let s = self.store.read(cx);
            let scene = s.state.effective_authored_scene_state();
            let pattern = scene.generator.generator_type;
            pattern.is_missing().then(|| {
                let is_checking = (s.pattern_files.rows.iter())
                    .any(|r| r.state == PatternFileState::Checking && r.name == pattern.name());
                EmptyStateCard::missing_pattern(pattern.name(), is_checking)
            })
        };

        if debug_input_enabled() {
            let s = &self.store.read(cx).state;
            log::info!(
                "[LUMEN_DEBUG_INPUT] MainWorkspaceView::render gen={:?} sym={} pause={}",
                s.generator.generator_type,
                s.symmetry.enabled,
                s.ui.global_pause,
            );
        }

        let store_unhide = self.store.clone();
        let store_help_close = self.store.clone();
        let store_resume = self.store.clone();
        let store_notice = self.store.clone();
        let focus_help_close = self.focus_handle.clone();

        // The live picture with everything drawn over it. The panels go around it.
        let stage = div()
            .id("lumen-canvas-stage")
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .overflow_hidden()
            // 2a. Zero-copy wgpu DirectComposition portal (tracks the room the panels leave)
            .child(self.portal.element())
            // 2b. Deferred canvas drop target (priority 1, NO `.occlude()`) so OS file
            //     drops over the native `wgpu` visual reach MainWorkspaceView.
            .child(
                deferred(
                    div()
                        .id("lumen-external-drop-layer")
                        .absolute()
                        .inset_0()
                        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                            this.handle_dropped_paths(paths, window, cx);
                        }))
                        .when(debug_input_enabled(), |el| {
                            el.child(
                                canvas(
                                    |bounds, _, _| {
                                        static LOGGED: std::sync::atomic::AtomicBool =
                                            std::sync::atomic::AtomicBool::new(false);
                                        if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed)
                                        {
                                            log::info!(
                                                "[LUMEN_DEBUG_INPUT] drop-layer bounds={:?}",
                                                bounds
                                            );
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .size_full(),
                            )
                        }),
                )
                .with_priority(1),
            )
            // 2c. Blank-state helper card when no source is active
            .when(is_empty_canvas, |el| el.child(EmptyStateCard::new()))
            .children(missing_pattern)
            // 2d. Handles on the live picture (priority 10), projection calibration & surface
            //     overlays (priority 20)
            .child(self.picture_handles.clone())
            .child(self.calibration_overlay.clone())
            .child(self.surface_overlay.clone())
            // 2e. Floating live-status pills (unhide button, REC, BLACKOUT, storage notice)
            .child(
                FloatingStatusPills::new(
                    controls_open,
                    recording_active,
                    recording_secs,
                    blackout_active,
                )
                .storage_notice(storage_notice, move |_, cx| {
                    store_notice.update(cx, |s, cx| {
                        s.state.ui.storage_notice = None;
                        cx.notify();
                    });
                })
                .frozen(frozen, move |_, cx| {
                    store_resume.update(cx, |s, cx| {
                        s.state.ui.global_pause = false;
                        cx.notify();
                    });
                })
                .on_show_controls(move |_, cx| {
                    store_unhide.update(cx, |s, cx| {
                        s.state.ui.controls_open = true;
                        cx.notify();
                    });
                }),
            )
            // 2f. What just happened (priority 35: above the picture and the help)
            .child(DeferredToastOverlay::new(toast_message));
        let workspace = self
            .panels
            .update(cx, |panels, cx| panels.frame(stage, window, cx));

        div()
            .id("lumen-workspace-root")
            .key_context(if editing_corners {
                CONTEXT_WORKSPACE_EDITING
            } else {
                CONTEXT_WORKSPACE
            })
            .track_focus(&self.focus_handle)
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(palette::canvas_black())
            // Workspace & calibration keyboard actions
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.ui.controls_open = !s.state.ui.controls_open;
                    s.panels_menu = false;
                    s.mcp_open = false;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &TogglePanelsMenu, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.panels_menu = !(s.panels_menu && s.state.ui.controls_open);
                    s.state.ui.controls_open = true;
                    s.mcp_open = false;
                    s.tempo_open = false;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|_, _: &ToggleFullscreen, window, _| {
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|this, _: &ToggleRecord, window, cx| {
                this.toggle_recording(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFreeze, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.ui.global_pause = !s.state.ui.global_pause;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &SaveSnapshot, window, cx| {
                let message = this.store.update(cx, |s, cx| {
                    cx.notify();
                    s.save_look()
                });
                this.show_toast(message, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBlackout, window, cx| {
                let blackout = this.store.update(cx, |s, cx| {
                    s.state.projection.blackout = !s.state.projection.blackout;
                    cx.notify();
                    s.state.projection.blackout
                });
                this.show_toast(
                    if blackout {
                        "Blackout on · press B to bring it back"
                    } else {
                        "Blackout off"
                    },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &TapTempo, _, cx| {
                if !std::mem::replace(&mut this.is_tap_held, true) {
                    this.store.update(cx, |s, cx| {
                        s.change_tempo(Tempo::tap);
                        cx.notify();
                    });
                }
            }))
            .capture_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                if event.keystroke.key == "t" {
                    this.is_tap_held = false;
                }
            }))
            .on_action(cx.listener(|this, _: &SetBeatOne, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.change_tempo(Tempo::beat_one);
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &CyclePatternMode, window, cx| {
                let label = this.store.update(cx, |s, cx| {
                    let next = s.state.projection.pattern_mode.next();
                    s.state.projection.pattern_mode = next;
                    cx.notify();
                    next.status_label()
                });
                this.show_toast(label, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CyclePatternType, window, cx| {
                let style = this.store.update(cx, |s, cx| {
                    let next = s.state.projection.pattern_type.next();
                    s.state.projection.pattern_type = next;
                    cx.notify();
                    next.as_str()
                });
                this.show_toast(format!("Grid style: {style}"), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleHelp, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.ui.help_open = !s.state.ui.help_open;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &CancelModalOrMode, _, cx| {
                this.store.update(cx, |s, cx| {
                    if s.state.ui.help_open {
                        s.state.ui.help_open = false;
                    } else if s.mcp_open {
                        s.mcp_open = false;
                    } else if s.tempo_open {
                        s.tempo_open = false;
                    } else if s.state.ui.midi_learn_active {
                        s.state.set_midi_learn(false);
                    } else if s.state.projection.calibrating {
                        s.state.set_projection_calibrating(false);
                    } else if s.state.projection.editing_surfaces {
                        s.state.projection.editing_surfaces = false;
                    } else {
                        s.open_mover = None;
                    }
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                let did = this.store.update(cx, |s, cx| {
                    let ok = s.undo();
                    cx.notify();
                    ok
                });
                this.show_toast(if did { "Undo" } else { "Nothing to undo" }, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                let did = this.store.update(cx, |s, cx| {
                    let ok = s.redo();
                    cx.notify();
                    ok
                });
                this.show_toast(if did { "Redo" } else { "Nothing to redo" }, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectCorner1, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner = 0;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &SelectCorner2, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner = 1;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &SelectCorner3, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner = 2;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &SelectCorner4, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner = 3;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &NextCorner, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner =
                        (s.state.projection.selected_corner + 1) % 4;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &PrevCorner, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.selected_corner =
                        (s.state.projection.selected_corner + 3) % 4;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, _: &ToggleCalibrationGrid, _, cx| {
                this.store.update(cx, |s, cx| {
                    s.state.projection.show_test_pattern = !s.state.projection.show_test_pattern;
                    cx.notify();
                });
            }))
            .on_action(cx.listener(|this, action: &NudgeCorner, window, cx| {
                this.nudge_selected_corner(action.dx, action.dy, window, cx);
            }))
            // External image/video file drag-and-drop (base fallback)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_dropped_paths(paths, window, cx);
            }))
            .child(workspace)
            // 3. Full-window 4-step Help modal overlay (priority 30)
            .when(help_open, |el| {
                el.child(HelpModalOverlay::new().on_close(move |window, cx| {
                    store_help_close.update(cx, |s, cx| {
                        s.state.ui.help_open = false;
                        cx.notify();
                    });
                    window.focus(&focus_help_close, cx);
                }))
            })
            // 4. Win32 composed-frame repaint wake hook (zero idle cost; breaks `gpui-fast-windows`
            //    `draw_composed` missing-`schedule_frame` deadlock on mouse/scroll/key interactions)
            //    plus optional `LUMEN_DEBUG_INPUT=1` diagnostic trace.
            .child({
                let hwnd = self.hwnd;
                let debug = debug_input_enabled();
                canvas(
                    move |bounds, window, _| {
                        if debug {
                            static LOGGED: std::sync::atomic::AtomicBool =
                                std::sync::atomic::AtomicBool::new(false);
                            if !LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                                log::info!(
                                    "[LUMEN_DEBUG_INPUT] window viewport={:?} scale={} probe_bounds={:?}",
                                    window.viewport_size(),
                                    window.scale_factor(),
                                    bounds,
                                );
                            }
                        }
                    },
                    move |_, _, window, _| {
                        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, _| {
                            if debug {
                                log::info!(
                                    "[LUMEN_DEBUG_INPUT] MouseDown phase={:?} btn={:?} pos={:?} win_mouse={:?} clicks={}",
                                    phase,
                                    ev.button,
                                    ev.position,
                                    window.mouse_position(),
                                    ev.click_count,
                                );
                            }
                            if phase.bubble() {
                                request_win32_redraw(hwnd);
                            }
                        });
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, _| {
                            if phase.bubble() {
                                if debug {
                                    log::info!(
                                        "[LUMEN_DEBUG_INPUT] MouseUp bubble btn={:?} pos={:?}",
                                        ev.button,
                                        ev.position,
                                    );
                                }
                                request_win32_redraw(hwnd);
                            }
                        });
                        window.on_mouse_event(move |_: &MouseMoveEvent, phase, _, _| {
                            if phase.bubble() {
                                request_win32_redraw(hwnd);
                            }
                        });
                        window.on_mouse_event(move |_: &ScrollEvent, phase, _, _| {
                            if phase.bubble() {
                                request_win32_redraw(hwnd);
                            }
                        });
                        window.on_key_event(move |_: &KeyDownEvent, phase, _, _| {
                            if phase.bubble() {
                                request_win32_redraw(hwnd);
                            }
                        });
                    },
                )
                .w(px(0.0))
                .h(px(0.0))
            })
    }
}

struct RenderTickState {
    last_frame: Instant,
    last_meter_notify: Instant,
    heartbeat_start: Instant,
    presented_frames: u64,
    heartbeat_logged: bool,
}

impl RenderTickState {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            last_frame: now,
            last_meter_notify: now,
            heartbeat_start: now,
            presented_frames: 0,
            heartbeat_logged: false,
        }
    }
}

/// Applies what the scan worker reports. Returns `true` if the UI changed.
fn poll_scene_scan(
    scan: &RefCell<Option<ScanSession>>,
    gpu: &RefCell<GpuEngine>,
    store: &Entity<AppStoreEntity>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let mut slot = scan.borrow_mut();
    let Some(session) = slot.as_mut() else {
        return false;
    };
    let mut status = None;
    let mut outcome = None;
    if !gpu.borrow().has_output("projector") {
        outcome = Some(Some(Err("The output window was closed".to_string())));
    }
    while outcome.is_none()
        && let Some(event) = session.poll()
    {
        match event {
            ScanEvent::Status(text) => status = Some(text),
            ScanEvent::Show(_) => {}
            ScanEvent::Finished(result) => outcome = Some(result),
        }
    }
    let Some(outcome) = outcome else {
        let Some(status) = status else {
            return false;
        };
        store.update(cx, |s, cx| {
            s.scan.running = Some(status);
            cx.notify();
        });
        return true;
    };

    *slot = None;
    let result = outcome
        .map(|result| result.and_then(|scene| use_scan(scene, &mut gpu.borrow_mut(), store, cx)));
    let toast = store.update(cx, |s, cx| {
        s.scan.running = None;
        let toast = match result {
            Some(Ok(has_depth)) => {
                let projection = &mut s.state.projection;
                if !has_depth {
                    NO_DEPTH.to_string()
                } else if projection.surfaces.is_empty() {
                    "Scan ready · add a shape and drag it onto an object".to_string()
                } else {
                    projection.calibrating = false;
                    projection.editing_surfaces = true;
                    "Scan ready · drag your shapes onto the objects".to_string()
                }
            }
            Some(Err(message)) => {
                log::warn!("Scan failed: {message}");
                message
            }
            None => "Scan cancelled".to_string(),
        };
        cx.notify();
        toast
    });
    trigger_deferred_toast(store, toast, window, cx);
    true
}

/// Goes on with the checks of pattern files. Returns `true` if the UI changed.
fn poll_pattern_files(
    files: &RefCell<PatternFiles>,
    gpu: &RefCell<GpuEngine>,
    store: &Entity<AppStoreEntity>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let told = files.borrow_mut().poll(&mut gpu.borrow_mut());
    let view = files.borrow_mut().changed_view();
    let is_changed = told.is_some() || view.is_some();
    if let Some(view) = view {
        store.update(cx, |s, cx| {
            // Where it says what is being checked, and what is wrong.
            let was = &s.pattern_files;
            if (view.problem.is_some() && was.problem != view.problem)
                || (view.adding.is_some() && was.adding.is_none())
            {
                s.set_panel(PanelId::PatternFiles, true);
            }
            s.pattern_files = view;
            cx.notify();
        });
    }
    if let Some(told) = told {
        trigger_deferred_toast(store, told, window, cx);
    }
    is_changed
}

/// Runs the unified render & I/O loop on the window's async foreground context, one frame per
/// tick of the [`FramePacer`]. It follows the output window's screen while that is open.
///
/// This cleanly yields to the Win32 message pump between frames (zero UI-thread starvation),
/// never depends on GPUI dirty-state to keep `wgpu` animating, and exits automatically when
/// the main window closes.
#[allow(clippy::too_many_arguments)]
fn start_render_loop(
    window: &mut Window,
    hwnd: Option<isize>,
    store: Entity<AppStoreEntity>,
    gpu: Rc<RefCell<GpuEngine>>,
    runtime: Rc<RefCell<EngineRuntime>>,
    preview_size: Rc<Cell<[u32; 2]>>,
    projector_size: Rc<Cell<[u32; 2]>>,
    projector_handle: Rc<RefCell<Option<AnyWindowHandle>>>,
    scan: Rc<RefCell<Option<ScanSession>>>,
    pattern_files: Rc<RefCell<PatternFiles>>,
    cx: &mut Context<MainWorkspaceView>,
) {
    let mut tick_state = RenderTickState::new();
    let mut assistant = assistant::Assistant::default();
    let mut shown_request: Option<String> = None;
    let mut stills = Stills::new(runtime.borrow().storage_path());
    let mut last_seen_toast_id: Option<u64> = None;
    let pacer = FramePacer::start(hwnd);
    let mut frame_log = FrameLog::new();
    let mut projector: Option<(AnyWindowHandle, Option<isize>)> = None;
    cx.spawn_in(window, async move |_, cx| {
        while let Some(frame_time) = pacer.next().await {
            let step_ok = cx
                .update(|window, cx| {
                    let now = Instant::now();
                    let gap = frame_time.saturating_duration_since(tick_state.last_frame);
                    let dt_secs = gap.as_secs_f32().min(0.1);
                    tick_state.last_frame = frame_time;

                    // The output window may be replaced by a new one between two frames.
                    let open = *projector_handle.borrow();
                    if open != projector.map(|(handle, _)| handle) {
                        projector = open.map(|handle| {
                            let hwnd = handle.update(cx, |_, win, _| extract_win32_hwnd(win));
                            (handle, hwnd.ok().flatten())
                        });
                    }
                    pacer.follow(projector.and_then(|(_, hwnd)| hwnd).or(hwnd));
                    let should_notify_meters =
                        now.duration_since(tick_state.last_meter_notify).as_millis() >= 50;
                    if should_notify_meters {
                        tick_state.last_meter_notify = now;
                    }
                    let now_ms = now_unix_ms();

                    // Go on with the pictures for the pads. It comes first, as all that changes
                    // something worth a save comes after it.
                    let has_stills = store.update(cx, |s, cx| {
                        let looks = s.looks();
                        let ready =
                            stills.step(&looks, &s.state, &runtime.borrow(), &mut gpu.borrow_mut());
                        if ready.is_empty() {
                            return false;
                        }
                        s.stills.extend(ready);
                        s.only_moved.set(true);
                        cx.notify();
                        true
                    });

                    // 1. Poll audio, MIDI, gamepad, animator, and advance clocks
                    let (ui_dirty, new_toast_id) = store.update(cx, |s, cx| {
                        let mut rt = runtime.borrow_mut();
                        if !s.state.audio.enabled
                            && s.audio_monitor.status == lumenlab_ui::AudioSignalStatus::Off
                        {
                            rt.clear_audio_failed();
                        }
                        let was_transitioning = s.look_transition_active();
                        let mut changed = s.tick_look_transition(now);
                        let look_transition_active =
                            was_transitioning || s.look_transition_active();
                        if was_transitioning && !s.look_transition_active() {
                            rt.mark_autosave_dirty();
                        }
                        changed |= rt.tick_inputs(
                            &mut s.state,
                            dt_secs,
                            now_ms,
                            look_transition_active,
                        );
                        for action in std::mem::take(&mut rt.pressed) {
                            let message = match action {
                                GamepadAction::Undo if s.undo() => "Undo".to_string(),
                                GamepadAction::Undo => "Nothing to undo".to_string(),
                                GamepadAction::SaveLook => s.save_look(),
                                _ => continue,
                            };
                            s.state.notify(Some(message));
                            rt.mark_autosave_dirty();
                            changed = true;
                        }
                        let monitor = rt.audio_monitor(&s.state, now);
                        let monitor_status_changed = monitor.status != s.audio_monitor.status
                            || monitor.device != s.audio_monitor.device;
                        s.audio_monitor = monitor;
                        let live_meters = should_notify_meters
                            && (s.state.audio.enabled || s.state.recording.is_active);
                        // What moves is only shown on the sliders and the handles.
                        let ui = &s.state.ui;
                        let ui_shown = ui.controls_open;
                        let shown = ui_shown || ui.show_handles;
                        let scene = s.state.effective_authored_scene_state();
                        let moving = rt.gen_clocks.live.movement().on_sliders(&scene);
                        let moved = shown && moving != s.moving;
                        s.moving = moving;
                        // The open MCP panel counts the seconds since the last request.
                        let request = (s.last_request.as_ref())
                            .filter(|_| s.mcp_open && ui_shown)
                            .map(|r| r.describe(Instant::now()));
                        let aged = request != shown_request;
                        shown_request = request;
                        let light = s.state.tempo.light(now);
                        let beats = ui_shown && light != s.beat_light;
                        s.beat_light = light;
                        let dirty = changed
                            || monitor_status_changed
                            || live_meters
                            || moved
                            || aged
                            || beats;
                        if dirty {
                            s.only_moved
                                .set(s.look_transition_active() || !changed);
                            cx.notify();
                        }
                        (dirty, s.state.toast.as_ref().map(|t| t.id))
                    });
                    if ui_dirty || has_stills {
                        request_win32_redraw(hwnd);
                    }
                    if new_toast_id != last_seen_toast_id {
                        last_seen_toast_id = new_toast_id;
                        request_win32_redraw(hwnd);
                        if let Some(id) = new_toast_id {
                            schedule_toast_expiry(store.clone(), id, window, cx);
                        }
                    }

                    if poll_scene_scan(&scan, &gpu, &store, window, cx) {
                        store.read(cx).only_moved.set(false);
                        request_win32_redraw(hwnd);
                    }
                    if poll_pattern_files(&pattern_files, &gpu, &store, window, cx) {
                        request_win32_redraw(hwnd);
                    }
                    if assistant.poll(&store, &gpu, &runtime, projector_size.get(), cx) {
                        store.read(cx).only_moved.set(false);
                        request_win32_redraw(hwnd);
                    }

                    // 2. Sync media textures & render all deduplicated sources once on GpuEngine
                    {
                        let state_snapshot = store.read(cx).state.clone();
                        let mut rt = runtime.borrow_mut();
                        let mut gpu_guard = gpu.borrow_mut();

                        rt.sync_media_textures(&state_snapshot, &mut gpu_guard);
                        if let Some(problem) = rt.media_problem.take() {
                            store.update(cx, |s, cx| {
                                s.emit_command(UiCommand::TriggerToast(problem), cx);
                            });
                        }

                        let has_projector = gpu_guard.has_output("projector");
                        let recording = rt.is_recording();
                        let [pw, ph] = preview_size.get();
                        let scan_view = store.read(cx).scan.clone();
                        let mut frame = bridge::build_frame(
                            &state_snapshot,
                            &rt.pulse,
                            rt.time_sec,
                            &rt.gen_clocks,
                            [pw, ph],
                            // The scan has the shape of the projector, also while its window is closed.
                            (has_projector || scan_view.ready).then(|| projector_size.get()),
                        );

                        if let Some(at) = store.read(cx).magnet {
                            bridge::hold_magnet(&mut frame, &state_snapshot, at);
                        }

                        // A recording of the preview must not contain the room.
                        if scan_view.ready && scan_view.show && !recording {
                            bridge::show_scan_backdrop(&mut frame);
                            frame.preview_stage.backdrop_shows_depth =
                                scan_view.depth && scan_view.show_depth;
                        }
                        if store.read(cx).is_editing_mask() && !recording {
                            let projection = &state_snapshot.projection;
                            let selected = projection.selected_surface_id.as_deref();
                            let surfaces = &projection.surfaces;
                            if let Some(surface) = surfaces
                                .iter()
                                .find(|s| Some(s.id.as_str()) == selected)
                                .or(surfaces.first())
                            {
                                let on_scan = scan_view.ready && scan_view.show;
                                bridge::show_mask_editing(&mut frame, surface, on_scan);
                            }
                        }
                        if scan_view.depth && scan_view.sweep {
                            frame.projector_stage.depth_sweep =
                                Some(bridge::depth_sweep_position(rt.time_sec));
                        }
                        let mut scan_guard = scan.borrow_mut();
                        if let Some(session) = scan_guard.as_ref() {
                            frame.projector_stage.scan =
                                Some(bridge::scan_pattern(session.plan, session.step));
                        }

                        // Written down before a pattern draws for the first time.
                        pattern_files
                            .borrow_mut()
                            .mark(gpu_guard.file_patterns_on());
                        gpu_guard.render_sources(&frame.sources, frame.source_size);

                        if gpu_guard.has_output("main") {
                            let capture_main = recording && !has_projector;
                            match gpu_guard.composite_stage_to_output(
                                "main",
                                &frame.preview_surfaces,
                                &frame.preview_stage,
                                capture_main,
                            ) {
                                Ok(_) => {
                                    tick_state.presented_frames += 1;
                                    if !tick_state.heartbeat_logged {
                                        let elapsed = now
                                            .duration_since(tick_state.heartbeat_start)
                                            .as_secs_f32();
                                        if elapsed >= 1.0 {
                                            tick_state.heartbeat_logged = true;
                                            let info = gpu_guard.adapter_info();
                                            log::info!(
                                                "Lumen Lab render heartbeat: {} frames presented in {:.2}s, portal {}x{}, adapter='{}' ({:?})",
                                                tick_state.presented_frames,
                                                elapsed,
                                                pw,
                                                ph,
                                                info.name,
                                                info.backend,
                                            );
                                        }
                                    }
                                }
                                Err(err) => {
                                    log::warn!("Main output present error: {err}");
                                }
                            }
                        }

                        if has_projector {
                            match gpu_guard.composite_stage_to_output(
                                "projector",
                                &frame.projector_surfaces,
                                &frame.projector_stage,
                                recording,
                            ) {
                                Ok(PresentStatus::Presented | PresentStatus::Suboptimal) => {
                                    if let Some(session) = scan_guard.as_mut() {
                                        session.mark_presented();
                                    }
                                }
                                Ok(_) => {}
                                Err(err) => log::warn!("Projector output present error: {err}"),
                            }
                        }
                    }

                    // 3. Pump video recording frames & debounced autosave
                    store.update(cx, |s, _| {
                        let mut rt = runtime.borrow_mut();
                        rt.pump_recording_frames(&mut s.state, &mut gpu.borrow_mut());
                        rt.poll_autosave(&mut s.state);
                    });
                    frame_log.add(gap, now.elapsed());
                })
                .is_ok();

            if !step_ok {
                break;
            }
        }
    })
    .detach();
}

fn main() {
    env_logger::init();
    let cli = CliOptions::parse();
    let backend = cli.effective_backend();
    log::info!(
        "Starting Lumen Lab v{} (GPU backend: {:?})",
        env!("CARGO_PKG_VERSION"),
        backend
    );

    // The check of a pattern file runs in a process of its own, beside the app.
    if let Some(path) = pattern_files::file_to_check() {
        return pattern_files::check_and_tell(&path, backend);
    }
    if let Some((sound, levels)) = song_levels::files() {
        if let Err(err) = song_levels::write(&sound, &levels) {
            eprintln!("Could not listen to {}: {err}", sound.display());
            std::process::exit(1);
        }
        return;
    }

    let Some(_single_instance) = SingleInstanceGuard::acquire() else {
        log::info!("Another Lumen Lab instance is already running; exiting.");
        return;
    };

    let storage_path = default_storage_path();
    let gpu_engine = match GpuEngine::new(backend) {
        Ok(engine) => {
            log::info!("Initialized GPU adapter: {:?}", engine.adapter_info());
            Rc::new(RefCell::new(engine))
        }
        Err(err) => {
            log::error!("Failed to initialize wgpu GpuEngine: {err}");
            return;
        }
    };
    // Before the looks, so that they find their patterns.
    let pattern_files = PatternFiles::open(&storage_path, backend, &mut gpu_engine.borrow_mut());
    let mut initial_state = match load_storage_from_path(&storage_path) {
        Ok(state) => state,
        Err(err) => {
            log::warn!("Could not load persisted state ({err}); starting fresh.");
            let mut state = create_starter_state();
            let copy = match err {
                PersistenceError::NotOpened { is_kept: true, .. } => {
                    "A copy of the old file is kept."
                }
                _ => "The old file could not be copied.",
            };
            state.ui.storage_notice = Some(format!(
                "Your saved looks could not be opened, so this is a fresh start. {copy}"
            ));
            state
        }
    };
    if !initial_state.ui.resume_on_startup {
        let notice = initial_state.ui.storage_notice.take();
        initial_state.reset_all();
        initial_state.ui.storage_notice = notice;
    }
    if let Some(off) = pattern_files.off_notice() {
        let notice = &mut initial_state.ui.storage_notice;
        *notice = Some(match notice.take() {
            Some(other) => format!("{other} {off}"),
            None => off,
        });
    }
    let pattern_files = Rc::new(RefCell::new(pattern_files));
    // A picture that stands still at the start looks broken.
    initial_state.ui.global_pause = false;

    let runtime = Rc::new(RefCell::new(EngineRuntime::new(storage_path)));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx: &mut App| {
            init_lumen_ui(cx);
            bind_lumen_keys(cx);
            cx.activate(true);

            let store = cx.new(|_| AppStoreEntity::new(initial_state));
            let gpu = Rc::clone(&gpu_engine);
            let rt = Rc::clone(&runtime);

            // Room for every panel, but never larger than the screen.
            let screen = cx
                .primary_display()
                .map_or(size(px(1280.0), px(800.0)), |d| d.bounds().size);
            let bounds = Bounds::centered(
                None,
                size(
                    px(1440.0).min(screen.width * 0.92),
                    px(900.0).min(screen.height * 0.88),
                ),
                cx,
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Lumen Lab".into()),
                    ..Default::default()
                }),
                window_min_size: Some(size(px(900.0), px(640.0))),
                focus: true,
                show: true,
                kind: WindowKind::Normal,
                ..Default::default()
            };

            cx.open_window(options, move |window, cx| {
                let workspace = cx.new(|cx| {
                    MainWorkspaceView::new(
                        window,
                        Rc::clone(&gpu),
                        Rc::clone(&rt),
                        Rc::clone(&pattern_files),
                        store,
                        cx,
                    )
                });
                cx.new(|cx| Root::new(workspace, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
