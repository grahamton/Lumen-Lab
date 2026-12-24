//! Zero-copy `wgpu` surface portal powered by `gpui-fast`'s `WindowComposition`,
//! plus Windows display EDID friendly-name enumeration.
//!
//! On Windows (when DirectComposition is enabled), [`WgpuPortalController`] creates a
//! `gpui-fast` managed `IDCompositionVisual` sandwiched *between* GPUI's base swapchain
//! and GPUI's transparent overlay swapchain. Passing the extracted raw `*mut c_void`
//! to `wgpu::Instance::create_surface_unsafe(SurfaceTargetUnsafe::CompositionVisual(..))`
//! gives true 60/120fps zero-copy GPU presentation while letting deferred GPUI overlays
//! (calibration handles, modals, dropdowns, toasts) composite cleanly on top.
//!
//! If `enable_window_composition()` fails (for example when
//! `GPUI_DISABLE_DIRECT_COMPOSITION=1` is set), the controller gracefully falls back to
//! exposing the raw window/display handle descriptor so the application can still render
//! via a child/window `wgpu::Surface`.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use anyhow::{Context as _, Result};
use gpui_kit::{
    Bounds, DevicePixels, DisplayId, IntoElement, Pixels, Styled as _, Window,
    WindowCompositionSurface, canvas,
};

/// Physical device-pixel viewport rectangle of the embedded `wgpu` surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    /// Converts GPUI logical `Bounds<Pixels>` and window `scale_factor` into clamped
    /// physical device pixels.
    pub fn from_logical(bounds: Bounds<Pixels>, scale_factor: f32) -> Self {
        let dev = bounds.to_device_pixels(scale_factor);
        Self {
            x: dev.origin.x.0,
            y: dev.origin.y.0,
            width: dev.size.width.0.max(0) as u32,
            height: dev.size.height.0.max(0) as u32,
        }
    }

    /// Converts back into GPUI `Bounds<DevicePixels>`.
    pub fn to_device_bounds(self) -> Bounds<DevicePixels> {
        Bounds::new(
            gpui_kit::point(DevicePixels(self.x), DevicePixels(self.y)),
            gpui_kit::size(
                DevicePixels(self.width as i32),
                DevicePixels(self.height as i32),
            ),
        )
    }

    /// Returns `true` when either dimension is zero.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// Platform surface descriptor passed from `lumenlab-ui` to `lumenlab-gpu` without
/// coupling `lumenlab-gpu` to `gpui-kit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalSurfaceHandle {
    /// Raw COM pointer (`*mut c_void`) to a Windows `IDCompositionVisual` managed by
    /// `gpui-fast`'s DirectComposition visual tree. Pass directly to
    /// `wgpu::SurfaceTargetUnsafe::CompositionVisual(ptr)`.
    #[cfg(target_os = "windows")]
    CompositionVisual(usize),

    /// Fallback Win32 `HWND` handle used when DirectComposition is disabled
    /// (`GPUI_DISABLE_DIRECT_COMPOSITION=1`).
    #[cfg(target_os = "windows")]
    Win32Hwnd {
        hwnd: isize,
        hinstance: Option<isize>,
        is_child: bool,
    },

    /// Generic `raw-window-handle` fallback (non-Windows platforms or fallback path).
    RawHandle {
        window: raw_window_handle::RawWindowHandle,
        display: raw_window_handle::RawDisplayHandle,
    },
}

impl PortalSurfaceHandle {
    /// Returns the raw `IDCompositionVisual` pointer if this portal uses Windows
    /// DirectComposition.
    #[cfg(target_os = "windows")]
    #[inline]
    pub fn composition_visual_ptr(self) -> Option<*mut c_void> {
        match self {
            Self::CompositionVisual(addr) if addr != 0 => Some(addr as *mut c_void),
            _ => None,
        }
    }

    /// Returns `(RawWindowHandle, RawDisplayHandle)` when operating in HWND / raw-handle
    /// fallback mode.
    pub fn raw_window_and_display(
        self,
    ) -> Option<(
        raw_window_handle::RawWindowHandle,
        raw_window_handle::RawDisplayHandle,
    )> {
        match self {
            #[cfg(target_os = "windows")]
            Self::CompositionVisual(_) => None,
            #[cfg(target_os = "windows")]
            Self::Win32Hwnd {
                hwnd, hinstance, ..
            } => {
                let nz_hwnd = std::num::NonZeroIsize::new(hwnd)?;
                let mut handle = raw_window_handle::Win32WindowHandle::new(nz_hwnd);
                handle.hinstance = hinstance.and_then(std::num::NonZeroIsize::new);
                Some((
                    raw_window_handle::RawWindowHandle::Win32(handle),
                    raw_window_handle::RawDisplayHandle::Windows(
                        raw_window_handle::WindowsDisplayHandle::new(),
                    ),
                ))
            }
            Self::RawHandle { window, display } => Some((window, display)),
        }
    }
}

/// Lifecycle and geometry events emitted by [`WgpuPortalController`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortalEvent {
    /// The GPUI layout bounds of the portal changed (a panel closes, window resize, DPI change).
    BoundsChanged(PhysicalRect),
    /// DirectComposition recreated the underlying visual after a GPU TDR / device-lost event.
    /// `lumenlab-gpu` should drop the stale `wgpu::Surface` and attach a new one to this handle.
    VisualRecreated(PortalSurfaceHandle),
    /// The portal visibility changed.
    VisibilityChanged(bool),
}

enum PortalMode {
    Composition { surface: WindowCompositionSurface },
    Fallback,
}

type EventCallback = Box<dyn FnMut(PortalEvent)>;

struct PortalInner {
    mode: PortalMode,
    handle: Cell<PortalSurfaceHandle>,
    last_bounds: Cell<Option<PhysicalRect>>,
    visible: Cell<bool>,
    on_event: RefCell<Option<EventCallback>>,
}

/// Manages a GPUI-hosted zero-copy `wgpu` viewport portal for one window.
///
/// Cloneable cheap handle (`Rc`) so it can be held by the root view and rendered via
/// [`WgpuPortalController::element`].
#[derive(Clone)]
pub struct WgpuPortalController {
    inner: Rc<PortalInner>,
}

impl WgpuPortalController {
    /// Attaches a `wgpu` portal to `window`.
    ///
    /// Attempts `gpui-fast`'s `WindowComposition` first (giving zero-copy
    /// `IDCompositionVisual` embedding on Windows with GPUI overlays on top). If
    /// DirectComposition is unavailable (e.g. `GPUI_DISABLE_DIRECT_COMPOSITION=1`),
    /// logs a warning and falls back to the window's raw `HWND` / `RawWindowHandle`.
    pub fn attach(window: &mut Window) -> Result<Self> {
        match Self::try_attach_composition(window) {
            Ok(controller) => Ok(controller),
            Err(error) => {
                log::warn!(
                    "gpui-fast WindowComposition unavailable ({error:#}); falling back to raw window handle portal"
                );
                Self::attach_fallback(window)
            }
        }
    }

    fn try_attach_composition(window: &mut Window) -> Result<Self> {
        let composition = window
            .enable_window_composition()
            .context("enabling gpui-fast window composition")?;
        let surface = composition
            .create_native_surface()
            .context("creating gpui-fast native composition surface")?;
        let handle = {
            let platform_surface = surface.platform_surface()?;
            let raw_any = platform_surface
                .platform_handle()
                .context("extracting platform composition handle")?;
            extract_composition_handle(raw_any)?
        };

        let inner = Rc::new(PortalInner {
            mode: PortalMode::Composition {
                surface: surface.clone(),
            },
            handle: Cell::new(handle),
            last_bounds: Cell::new(None),
            visible: Cell::new(true),
            on_event: RefCell::new(None),
        });

        // Register TDR / DirectComposition recovery callback so `lumenlab-gpu`
        // immediately rebinds its swapchain to the newly created visual.
        let weak = Rc::downgrade(&inner);
        let _ = surface
            .platform_surface()?
            .set_compositor_recreated_callback(Rc::new(move |new_handle| {
                let extracted = extract_composition_handle(new_handle)?;
                if let Some(inner) = weak.upgrade() {
                    inner.handle.set(extracted);
                    if let Some(cb) = inner.on_event.borrow_mut().as_mut() {
                        cb(PortalEvent::VisualRecreated(extracted));
                    }
                }
                Ok(())
            }));

        Ok(Self { inner })
    }

    fn attach_fallback(window: &Window) -> Result<Self> {
        let raw_window = raw_window_handle::HasWindowHandle::window_handle(window)
            .map_err(|e| anyhow::anyhow!("failed to borrow window handle: {e}"))?
            .as_raw();
        let raw_display = raw_window_handle::HasDisplayHandle::display_handle(window)
            .map_err(|e| anyhow::anyhow!("failed to borrow display handle: {e}"))?
            .as_raw();

        #[cfg(target_os = "windows")]
        let handle = match raw_window {
            raw_window_handle::RawWindowHandle::Win32(win32) => PortalSurfaceHandle::Win32Hwnd {
                hwnd: win32.hwnd.get(),
                hinstance: win32.hinstance.map(std::num::NonZeroIsize::get),
                is_child: false,
            },
            other => PortalSurfaceHandle::RawHandle {
                window: other,
                display: raw_display,
            },
        };

        #[cfg(not(target_os = "windows"))]
        let handle = PortalSurfaceHandle::RawHandle {
            window: raw_window,
            display: raw_display,
        };

        Ok(Self {
            inner: Rc::new(PortalInner {
                mode: PortalMode::Fallback,
                handle: Cell::new(handle),
                last_bounds: Cell::new(None),
                visible: Cell::new(true),
                on_event: RefCell::new(None),
            }),
        })
    }

    /// Returns the current platform surface handle for `lumenlab-gpu`.
    #[inline]
    pub fn surface_handle(&self) -> PortalSurfaceHandle {
        self.inner.handle.get()
    }

    /// Returns `true` when backed by `gpui-fast`'s `WindowComposition` visual tree.
    #[inline]
    pub fn is_composition(&self) -> bool {
        matches!(self.inner.mode, PortalMode::Composition { .. })
    }

    /// Returns the last synchronized physical device-pixel viewport rectangle.
    #[inline]
    pub fn last_bounds(&self) -> Option<PhysicalRect> {
        self.inner.last_bounds.get()
    }

    /// Registers a callback invoked on bounds changes, visibility changes, or
    /// DirectComposition TDR recreation.
    pub fn set_on_event(&self, cb: impl FnMut(PortalEvent) + 'static) {
        *self.inner.on_event.borrow_mut() = Some(Box::new(cb));
    }

    /// Shows or hides the underlying composition visual.
    pub fn set_visible(&self, visible: bool) -> Result<()> {
        if self.inner.visible.replace(visible) == visible {
            return Ok(());
        }
        if let PortalMode::Composition { surface } = &self.inner.mode {
            surface.platform_surface()?.set_visible(visible)?;
        }
        if let Some(cb) = self.inner.on_event.borrow_mut().as_mut() {
            cb(PortalEvent::VisibilityChanged(visible));
        }
        Ok(())
    }

    /// Forces `IDCompositionDevice::Commit()` on the managed DirectComposition visual
    /// even when its bounds have not changed.
    ///
    /// Call immediately after `wgpu::Surface::configure` (initial attach, `VisualRecreated`,
    /// or `resize_output`) so the newly bound `IDXGISwapChain` from `SetContent` becomes
    /// visible in DWM.
    pub fn commit_composition(&self) -> Result<()> {
        if let PortalMode::Composition { surface } = &self.inner.mode {
            // `ManagedPlatformSurface::set_bounds` short-circuits when bounds are unchanged,
            // whereas `set_parent_origin` forwards unconditionally to `Portal::set_parent_origin`,
            // which calls `Portal::set_bounds` -> `state.comp_device.Commit()?`.
            surface
                .platform_surface()?
                .set_parent_origin(gpui_kit::Point::default())?;
        }
        Ok(())
    }

    /// Synchronizes GPUI layout bounds with the DirectComposition visual and emits
    /// [`PortalEvent::BoundsChanged`] whenever the physical rect changes.
    ///
    /// Emits `BoundsChanged` **before** `set_bounds` so `wgpu::Surface::configure`
    /// (`visual.SetContent(new_swapchain)`) executes before `IDCompositionDevice::Commit()`.
    pub fn sync_bounds(&self, bounds: Bounds<Pixels>, scale_factor: f32) -> Result<PhysicalRect> {
        let rect = PhysicalRect::from_logical(bounds, scale_factor);
        let bounds_changed = self.inner.last_bounds.get() != Some(rect);
        if bounds_changed {
            self.inner.last_bounds.set(Some(rect));
            if let Some(cb) = self.inner.on_event.borrow_mut().as_mut() {
                cb(PortalEvent::BoundsChanged(rect));
            }
        }
        let device_bounds = rect.to_device_bounds();
        if let PortalMode::Composition { surface } = &self.inner.mode {
            surface.platform_surface()?.set_bounds(device_bounds)?;
            if bounds_changed {
                // Guarantee `IDCompositionDevice::Commit()` even if `ManagedPlatformSurface`
                // already cached identical bounds before `wgpu` re-ran `SetContent`.
                self.commit_composition()?;
            }
        }
        Ok(rect)
    }

    /// Removes the composition surface from `window` (call before dropping the window's
    /// GPU surface on teardown).
    pub fn detach(&self, window: &mut Window) -> Result<()> {
        if let PortalMode::Composition { surface } = &self.inner.mode {
            window
                .enable_window_composition()?
                .remove_surface(surface.id())?;
        }
        Ok(())
    }

    /// Returns a full-size GPUI element that keeps the portal's physical bounds
    /// synchronized during `prepaint` every frame.
    pub fn element(&self) -> impl IntoElement {
        let controller = self.clone();
        canvas(
            move |bounds, window, _| {
                if let Err(error) = controller.sync_bounds(bounds, window.scale_factor()) {
                    log::warn!("failed to synchronize wgpu portal bounds: {error:#}");
                }
            },
            |_, _, _, _| {},
        )
        .size_full()
    }
}

#[cfg(target_os = "windows")]
fn extract_composition_handle(handle: Box<dyn Any>) -> Result<PortalSurfaceHandle> {
    use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;
    use windows::core::{IUnknown, Interface as _};

    let unknown = handle.downcast::<IUnknown>().map_err(|_| {
        anyhow::anyhow!(
            "composition handle did not match windows::core::IUnknown (verify windows 0.62 crate alignment)"
        )
    })?;
    let visual = unknown
        .cast::<IDCompositionVisual>()
        .context("casting composition IUnknown to IDCompositionVisual")?;
    let raw_ptr = visual.as_raw() as usize;
    anyhow::ensure!(raw_ptr != 0, "IDCompositionVisual pointer was null");
    Ok(PortalSurfaceHandle::CompositionVisual(raw_ptr))
}

#[cfg(not(target_os = "windows"))]
fn extract_composition_handle(_handle: Box<dyn Any>) -> Result<PortalSurfaceHandle> {
    anyhow::bail!("DirectComposition visual extraction is Windows-only")
}

/// Friendly EDID monitor information paired with its Win32 GDI device name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayFriendlyInfo {
    /// Win32 GDI device name, e.g. `\\.\DISPLAY1`.
    pub gdi_device_name: String,
    /// Human-readable EDID monitor/projector marketing name, e.g. `"EPSON PJ"`.
    pub friendly_name: String,
}

/// Queries Windows DisplayConfig (`QueryDisplayConfig` + `DisplayConfigGetDeviceInfo`)
/// for active monitor/projector EDID friendly names keyed by GDI device name.
///
/// Returns an empty `Vec` on non-Windows platforms or if DisplayConfig is unavailable.
#[cfg(target_os = "windows")]
pub fn enumerate_display_friendly_names() -> Vec<DisplayFriendlyInfo> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    use windows::Win32::Foundation::ERROR_SUCCESS;

    let mut path_count = 0u32;
    let mut mode_count = 0u32;
    let size_status = unsafe {
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count)
    };
    if size_status != ERROR_SUCCESS || path_count == 0 {
        return Vec::new();
    }

    let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
    let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
    let query_status = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
    };
    if query_status != ERROR_SUCCESS {
        return Vec::new();
    }
    paths.truncate(path_count as usize);

    let mut results = Vec::with_capacity(paths.len());
    for path in &paths {
        let mut source_name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        let src_ok = unsafe { DisplayConfigGetDeviceInfo(&mut source_name.header) }
            == ERROR_SUCCESS.0 as i32;
        if !src_ok {
            continue;
        }
        let gdi_device_name = utf16_nul_to_string(&source_name.viewGdiDeviceName);
        if gdi_device_name.is_empty() {
            continue;
        }

        let mut target_name = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: std::mem::size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                adapterId: path.targetInfo.adapterId,
                id: path.targetInfo.id,
            },
            ..Default::default()
        };
        let tgt_ok = unsafe { DisplayConfigGetDeviceInfo(&mut target_name.header) }
            == ERROR_SUCCESS.0 as i32;
        let friendly_name = if tgt_ok {
            let raw = utf16_nul_to_string(&target_name.monitorFriendlyDeviceName);
            if raw.is_empty() {
                gdi_device_name.clone()
            } else {
                raw
            }
        } else {
            gdi_device_name.clone()
        };

        results.push(DisplayFriendlyInfo {
            gdi_device_name,
            friendly_name,
        });
    }
    results
}

#[cfg(not(target_os = "windows"))]
pub fn enumerate_display_friendly_names() -> Vec<DisplayFriendlyInfo> {
    Vec::new()
}

/// Resolves the human-readable EDID monitor/projector name for a GPUI [`DisplayId`]
/// by mapping `HMONITOR` -> `GetMonitorInfoW` (`szDevice`) -> `DisplayConfigGetDeviceInfo`.
#[cfg(target_os = "windows")]
pub fn friendly_name_for_display_id(display_id: DisplayId) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW};

    let hmonitor = HMONITOR(u64::from(display_id) as *mut c_void);
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            hmonitor,
            (&mut info as *mut MONITORINFOEXW).cast::<MONITORINFO>(),
        )
    };
    if !ok.as_bool() {
        return None;
    }
    let gdi_name = utf16_nul_to_string(&info.szDevice);
    if gdi_name.is_empty() {
        return None;
    }

    enumerate_display_friendly_names()
        .into_iter()
        .find(|entry| entry.gdi_device_name.eq_ignore_ascii_case(&gdi_name))
        .map(|entry| entry.friendly_name)
}

#[cfg(not(target_os = "windows"))]
pub fn friendly_name_for_display_id(_display_id: DisplayId) -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
fn utf16_nul_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    #[test]
    fn physical_rect_scales_and_clamps_negative_sizes() {
        let bounds = Bounds::new(point(px(256.0), px(12.0)), size(px(1024.0), px(720.0)));
        let rect = PhysicalRect::from_logical(bounds, 1.5);
        assert_eq!(rect.x, 384);
        assert_eq!(rect.y, 18);
        assert_eq!(rect.width, 1536);
        assert_eq!(rect.height, 1080);
        assert!(!rect.is_empty());

        let zero = PhysicalRect::from_logical(
            Bounds::new(point(px(0.0), px(0.0)), size(px(-4.0), px(10.0))),
            1.0,
        );
        assert!(zero.is_empty());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn display_friendly_names_query_does_not_panic() {
        let _displays = enumerate_display_friendly_names();
    }
}
