//! Dedicated borderless fullscreen projector output window sharing the single
//! `wgpu::Device` / `GpuEngine` with the main control window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::Root;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Render, Styled as _, Task, TitlebarOptions,
    Window, WindowBounds, WindowKind, WindowOptions, div,
};
use lumenlab_gpu::GpuEngine;
use lumenlab_ui::{
    AppStoreEntity, PortalEvent, PortalSurfaceHandle, UiCommand, WgpuPortalController, palette,
};

/// Attaches a `WgpuPortalController`'s platform surface handle to `GpuEngine` under `output_name`.
pub fn attach_portal_to_gpu(
    gpu: &mut GpuEngine,
    output_name: &str,
    handle: PortalSurfaceHandle,
    width: u32,
    height: u32,
) {
    let w = width.max(1);
    let h = height.max(1);

    #[cfg(target_os = "windows")]
    if let Some(ptr) = handle.composition_visual_ptr() {
        if let Err(err) = unsafe { gpu.attach_composition_visual(output_name, ptr, w, h) } {
            log::error!("Failed to attach DirectComposition visual for '{output_name}': {err}");
        }
        return;
    }

    if let Some((raw_window, raw_display)) = handle.raw_window_and_display() {
        if let Err(err) = unsafe {
            gpu.attach_raw_window_handle(output_name, Some(raw_display), raw_window, w, h)
        } {
            log::error!("Failed to attach raw window handle for '{output_name}': {err}");
        }
    } else {
        log::error!("No usable platform surface handle available for '{output_name}'");
    }
}

/// Pure-black zero-chrome GPUI view hosting the fullscreen projector `wgpu` portal.
pub struct ProjectorWindowView {
    portal: WgpuPortalController,
    store: Entity<AppStoreEntity>,
    focus: FocusHandle,
}

impl ProjectorWindowView {
    pub fn new(
        window: &mut Window,
        gpu: Rc<RefCell<GpuEngine>>,
        store: Entity<AppStoreEntity>,
        projector_size: Rc<Cell<[u32; 2]>>,
        projector_handle_slot: Rc<RefCell<Option<AnyWindowHandle>>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let portal = WgpuPortalController::attach(window)
            .expect("failed to attach wgpu portal to projector window");

        let scale = window.scale_factor();
        let vp = window.viewport_size();
        let init_w = ((f32::from(vp.width) * scale).round() as u32).max(1);
        let init_h = ((f32::from(vp.height) * scale).round() as u32).max(1);
        projector_size.set([init_w, init_h]);

        attach_portal_to_gpu(
            &mut gpu.borrow_mut(),
            "projector",
            portal.surface_handle(),
            init_w,
            init_h,
        );
        if let Err(err) = portal.commit_composition() {
            log::warn!("Initial projector composition commit failed: {err:#}");
        }

        let gpu_ev = Rc::clone(&gpu);
        let size_ev = Rc::clone(&projector_size);
        let portal_ev = portal.clone();
        portal.set_on_event(move |event| match event {
            PortalEvent::BoundsChanged(rect) => {
                if !rect.is_empty() {
                    size_ev.set([rect.width, rect.height]);
                    if let Err(err) =
                        gpu_ev
                            .borrow_mut()
                            .resize_output("projector", rect.width, rect.height)
                    {
                        log::warn!("Projector output resize failed: {err}");
                    } else if let Err(err) = portal_ev.commit_composition() {
                        log::warn!("Projector resize composition commit failed: {err:#}");
                    }
                }
            }
            PortalEvent::VisualRecreated(new_handle) => {
                let [w, h] = size_ev.get();
                attach_portal_to_gpu(&mut gpu_ev.borrow_mut(), "projector", new_handle, w, h);
                if let Err(err) = portal_ev.commit_composition() {
                    log::warn!("Projector visual-recreated composition commit failed: {err:#}");
                }
            }
            PortalEvent::VisibilityChanged(_) => {}
        });

        let portal_close = portal.clone();
        let gpu_close = Rc::clone(&gpu);
        let store_close = store.clone();
        let handle_slot_close = Rc::clone(&projector_handle_slot);
        window.on_window_should_close(cx, move |window, cx| {
            gpu_close.borrow_mut().detach_output("projector");
            let _ = portal_close.detach(window);
            *handle_slot_close.borrow_mut() = None;
            store_close.update(cx, |s, cx| {
                s.state.projection.output_window_open = false;
                cx.notify();
            });
            true
        });

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            portal,
            store,
            focus,
        }
    }
}

impl Render for ProjectorWindowView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            // With one screen it covers the controls, so it needs a way out.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.store.update(cx, |s, cx| {
                        s.emit_command(UiCommand::CloseProjectionWindow, cx);
                    });
                }
            }))
            .bg(palette::canvas_black())
            .child(self.portal.element())
    }
}

/// Opens a borderless fullscreen projector output window on `target_display_id`
/// (or the first secondary display, falling back to the primary display).
pub fn open_projector_window(
    target_display_id: Option<u64>,
    gpu: Rc<RefCell<GpuEngine>>,
    store: Entity<AppStoreEntity>,
    projector_size: Rc<Cell<[u32; 2]>>,
    projector_handle_slot: Rc<RefCell<Option<AnyWindowHandle>>>,
    cx: &mut App,
) -> Task<Result<AnyWindowHandle, String>> {
    let displays = cx.displays();
    let chosen = target_display_id
        .and_then(|id| displays.iter().find(|d| u64::from(d.id()) == id).cloned())
        .or_else(|| displays.get(1).cloned())
        .or_else(|| displays.first().cloned());

    let mut options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Lumen Lab — Projector Output".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        focus: false,
        show: true,
        kind: WindowKind::Normal,
        ..Default::default()
    };

    if let Some(display) = chosen {
        options.display_id = Some(display.id());
        options.window_bounds = Some(WindowBounds::Fullscreen(display.bounds()));
    }

    let open_task = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            ProjectorWindowView::new(
                window,
                Rc::clone(&gpu),
                store.clone(),
                Rc::clone(&projector_size),
                Rc::clone(&projector_handle_slot),
                cx,
            )
        });
        cx.new(|cx| Root::new(view, window, cx))
    });

    cx.spawn(async move |_| {
        let handle = open_task.await.map_err(|e| e.to_string())?;
        Ok(handle.into())
    })
}
