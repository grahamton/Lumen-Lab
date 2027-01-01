//! Core `GpuEngine` managing a single shared `wgpu::Instance`, `Adapter`, `Device`, and `Queue`
//! across headless rendering, main preview surface, and secondary fullscreen projector surface.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread;

use raw_window_handle::{RawDisplayHandle, RawWindowHandle};

use crate::export::{FrameCaptureTap, readback_texture_rgba8_sync, render_4k_png_bytes};
use crate::growth::{Growth, GrowthPace};
use crate::pipeline::{MediaTexturePool, PipelineCache, SourceRenderTarget, StageRenderTarget};
use crate::still::StillTarget;
use crate::types::{
    CapturedFrame, GpuBackendPreference, GpuError, GpuPatternMemory, GpuSourceFrame,
    GpuStageConfig, GpuSurfaceQuad, PresentStatus,
};

/// Minimal zero-dependency single-threaded `block_on` for wgpu adapter/device futures.
pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    struct ThreadWaker(thread::Thread);
    impl Wake for ThreadWaker {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
        fn wake_by_ref(self: &Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned = pin!(future);

    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => thread::park(),
        }
    }
}

struct WindowOutput {
    surface: wgpu::Surface<'static>,
    /// The size of its buffers. It may be larger than what is shown.
    config: wgpu::SurfaceConfiguration,
    /// The part that is shown, from the top left corner.
    size: [u32; 2],
    /// The window cuts the picture off at its bounds, so the buffers may be larger.
    is_clipped: bool,
}

impl WindowOutput {
    /// Replacing the buffers holds everything up for about 100 ms, also the projector. So they
    /// only ever grow, and in steps.
    fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) {
        self.size = size;
        let [w, h] = size;
        let (had_w, had_h) = (self.config.width, self.config.height);
        let (w, h) = if !self.is_clipped {
            (w, h)
        } else {
            let grown = |had: u32, want: u32| {
                if want > had {
                    want.next_multiple_of(256)
                        .min(device.limits().max_texture_dimension_2d)
                } else {
                    had
                }
            };
            (grown(had_w, w), grown(had_h, h))
        };
        if (w, h) != (had_w, had_h) {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(device, &self.config);
        }
    }
}

/// Shared GPU engine driving all deduplicated visual sources, multi-surface projection
/// compositing, multi-window swapchain presentation, 4K PNG export, and video capture.
pub struct GpuEngine {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) pipelines: PipelineCache,
    pub(crate) media_pool: MediaTexturePool,
    pub(crate) growth: Growth,
    pub(crate) still: Option<StillTarget>,
    source_targets: HashMap<String, SourceRenderTarget>,
    stage_targets: HashMap<String, StageRenderTarget>,
    outputs: HashMap<String, WindowOutput>,
    capture_tap: FrameCaptureTap,
}

/// Microsoft's newer shader compiler. The one in Windows takes about seven times as long for a large
/// pattern. The download has it next to the app, and `build.rs` finds it for builds on this computer.
/// Always with its whole path, as Windows would also take one from other folders.
fn newer_compiler() -> Option<wgpu::Dx12Compiler> {
    let next_to_app =
        (std::env::current_exe().ok()).map(|app| app.with_file_name("dxcompiler.dll"));
    let here = option_env!("LUMENLAB_SHADER_COMPILER").map(PathBuf::from);
    let path = (next_to_app.into_iter().chain(here)).find(|path| path.is_file())?;
    Some(wgpu::Dx12Compiler::DynamicDxc {
        dxc_path: path.to_string_lossy().into_owned(),
    })
}

/// The graphics card to draw with. Old ones can't use what the newer compiler makes, and wgpu leaves
/// them out then. They get the compiler in Windows.
fn find_adapter(
    backends: wgpu::Backends,
    on_processor: bool,
    newer: Option<wgpu::Dx12Compiler>,
) -> Option<(wgpu::Instance, wgpu::Adapter)> {
    let find = |compiler| {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backends;
        descriptor.backend_options.dx12.shader_compiler = compiler;
        let instance = wgpu::Instance::new(descriptor);
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: on_processor,
            compatible_surface: None,
            ..Default::default()
        }));
        Some((instance, adapter.ok()?))
    };
    let is_card = |(_, adapter): &(wgpu::Instance, wgpu::Adapter)| {
        adapter.get_info().device_type != wgpu::DeviceType::Cpu
    };
    let first = newer.and_then(find);
    if first
        .as_ref()
        .is_some_and(|found| on_processor || is_card(found))
    {
        return first;
    }
    let second = find(wgpu::Dx12Compiler::Fxc);
    // Without any card, both are the processor.
    if first.is_some() && !second.as_ref().is_some_and(is_card) {
        return first;
    }
    second
}

impl GpuEngine {
    /// Initializes a shared `wgpu::Instance`, high-performance `Adapter`, `Device`, and `Queue`.
    /// Works both for windowed surfaces (`attach_composition_visual` / `attach_raw_window_handle`)
    /// and purely headless rendering / tests.
    pub fn new(backend_pref: GpuBackendPreference) -> Result<Self, GpuError> {
        Self::open(backend_pref, false)
    }

    /// Draws with the processor, which Windows can always do. It is slow, but a shader that never ends
    /// can't stop the graphics card this way.
    pub(crate) fn on_processor() -> Result<Self, GpuError> {
        let backend = if cfg!(target_os = "windows") {
            GpuBackendPreference::Dx12
        } else {
            GpuBackendPreference::Auto
        };
        Self::open(backend, true)
    }

    fn open(backend_pref: GpuBackendPreference, on_processor: bool) -> Result<Self, GpuError> {
        let backends = backend_pref.to_wgpu_backends();
        let (instance, adapter) = find_adapter(backends, on_processor, newer_compiler())
            .ok_or(GpuError::NoAdapter(backend_pref))?;

        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("lumenlab_shared_device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            ..Default::default()
        }))?;

        let pipelines = PipelineCache::new(&device);
        let media_pool = MediaTexturePool::new(&device, &queue);
        let growth = Growth::new(&device);

        log::info!(
            "lumenlab-gpu initialized on adapter '{}' ({:?})",
            adapter.get_info().name,
            adapter.get_info().backend
        );

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            pipelines,
            media_pool,
            growth,
            still: None,
            source_targets: HashMap::new(),
            stage_targets: HashMap::new(),
            outputs: HashMap::new(),
            capture_tap: FrameCaptureTap::new(),
        })
    }

    /// Returns metadata about the active GPU adapter (name, backend, vendor).
    pub fn adapter_info(&self) -> wgpu::AdapterInfo {
        self.adapter.get_info()
    }

    /// False where the processor draws the picture, which is many times slower.
    pub fn has_graphics_card(&self) -> bool {
        self.adapter_info().device_type != wgpu::DeviceType::Cpu
    }

    /// Exposes the shared `wgpu::Device`.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Exposes the shared `wgpu::Queue`.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Picks a surface configuration preferring non-sRGB `Bgra8Unorm`/`Rgba8Unorm` (since shaders
    /// already output display-sRGB) and non-blocking `Mailbox` / `AutoNoVsync` presentation to
    /// eliminate the dual-window 60Hz -> 30fps sequential VSync stall.
    fn build_surface_config(
        &self,
        name: &str,
        surface: &wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<wgpu::SurfaceConfiguration, GpuError> {
        let caps = surface.get_capabilities(&self.adapter);
        if caps.formats.is_empty() {
            return Err(GpuError::UnsupportedSurface(name.to_string()));
        }

        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm
                )
            })
            .unwrap_or(caps.formats[0]);

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else if caps.present_modes.contains(&wgpu::PresentMode::Immediate) {
            wgpu::PresentMode::Immediate
        } else if caps.present_modes.contains(&wgpu::PresentMode::FifoRelaxed) {
            wgpu::PresentMode::FifoRelaxed
        } else {
            wgpu::PresentMode::AutoNoVsync
        };

        let alpha_mode = if caps
            .alpha_modes
            .contains(&wgpu::CompositeAlphaMode::PreMultiplied)
        {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            caps.alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto)
        };

        Ok(wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        })
    }

    /// Attaches a named window output (`"main"`, `"projector"`, etc.) to a Windows
    /// `IDCompositionVisual` pointer (`gpui-fast` `WindowComposition` zero-copy surface).
    ///
    /// # Safety
    /// `visual_ptr` must be a valid, non-null `IDCompositionVisual` COM pointer. `wgpu` internally
    /// increments its COM refcount and keeps it alive until the output is detached or dropped.
    #[cfg(target_os = "windows")]
    pub unsafe fn attach_composition_visual(
        &mut self,
        name: &str,
        visual_ptr: *mut std::ffi::c_void,
        width: u32,
        height: u32,
    ) -> Result<(), GpuError> {
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(visual_ptr))?
        };
        let config = self.build_surface_config(name, &surface, width, height)?;
        surface.configure(&self.device, &config);
        self.outputs.insert(
            name.to_string(),
            WindowOutput {
                size: [config.width, config.height],
                surface,
                config,
                is_clipped: true,
            },
        );
        Ok(())
    }

    /// Attaches a named window output using raw platform window/display handles (`HWND` fallback,
    /// macOS `NSView`, Linux X11/Wayland).
    ///
    /// # Safety
    /// The underlying window and display referenced by `raw_window_handle` and `raw_display_handle`
    /// must remain valid until `detach_output(name)` is called or `GpuEngine` is dropped.
    pub unsafe fn attach_raw_window_handle(
        &mut self,
        name: &str,
        raw_display_handle: Option<RawDisplayHandle>,
        raw_window_handle: RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<(), GpuError> {
        let surface = unsafe {
            self.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle,
                    raw_window_handle,
                })?
        };
        let config = self.build_surface_config(name, &surface, width, height)?;
        surface.configure(&self.device, &config);
        self.outputs.insert(
            name.to_string(),
            WindowOutput {
                size: [config.width, config.height],
                surface,
                config,
                is_clipped: false,
            },
        );
        Ok(())
    }

    /// Detaches and releases a named window output and its stage render target.
    pub fn detach_output(&mut self, name: &str) {
        self.outputs.remove(name);
        self.stage_targets.remove(name);
    }

    /// Returns `true` if a named window output is currently attached.
    pub fn has_output(&self, name: &str) -> bool {
        self.outputs.contains_key(name)
    }

    /// Reconfigures a named window output swapchain when its physical pixel bounds change.
    pub fn resize_output(&mut self, name: &str, width: u32, height: u32) -> Result<(), GpuError> {
        let Some(output) = self.outputs.get_mut(name) else {
            return Err(GpuError::OutputNotFound(name.to_string()));
        };
        output.resize(&self.device, [width.max(1), height.max(1)]);
        Ok(())
    }

    /// Uploads or updates an RGBA8 image or video frame in the shared `MediaTexturePool`.
    pub fn upload_media_rgba8(
        &mut self,
        key: &str,
        width: u32,
        height: u32,
        rgba8: &[u8],
    ) -> Result<(), GpuError> {
        self.media_pool
            .upload_media_rgba8(&self.device, &self.queue, key, width, height, rgba8)
    }

    /// Removes a media texture from GPU memory.
    pub fn remove_media(&mut self, key: &str) -> bool {
        self.media_pool.remove_media(key)
    }

    /// Renders every unique active source in `sources` **once per frame** into pooled offscreen
    /// `SourceRenderTarget`s at `source_size`, pruning any unused stale targets.
    pub fn render_sources(&mut self, sources: &[GpuSourceFrame], source_size: [u32; 2]) {
        self.render_sources_at(sources, source_size, GrowthPace::Live);
    }

    /// Adds a pattern from a file, or changes the one with this id. It is prepared when it is first
    /// shown. Only for files that passed [`crate::check_file_pattern`].
    pub fn set_file_pattern(&mut self, id: u64, source: &str, memory: Option<GpuPatternMemory>) {
        self.growth.files.set(id, source, memory);
    }

    /// The patterns from files that are on screen now, or will be in the next frame.
    pub fn file_patterns_on(&self) -> Vec<u64> {
        self.growth.files.on()
    }

    pub fn remove_file_pattern(&mut self, id: u64) {
        self.growth.files.remove(id);
    }

    /// Lets every pattern that remembers its last frame start anew.
    pub fn forget_growth(&mut self) {
        self.growth.forget();
    }

    fn render_sources_at(
        &mut self,
        sources: &[GpuSourceFrame],
        source_size: [u32; 2],
        pace: GrowthPace,
    ) {
        let w = source_size[0].max(1);
        let h = source_size[1].max(1);

        let active_keys: HashSet<&str> = sources.iter().map(|s| s.source_key.as_str()).collect();
        self.source_targets
            .retain(|k, _| active_keys.contains(k.as_str()));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_render_sources_enc"),
            });

        self.growth.begin_frame();
        for src in sources {
            self.pipelines.grow(
                &self.device,
                &self.queue,
                &mut self.growth,
                &self.media_pool,
                src,
                [w, h],
                pace,
            );
            let needs_alloc = match self.source_targets.get(&src.source_key) {
                Some(rt) => rt.width != w || rt.height != h,
                None => true,
            };
            if needs_alloc {
                self.source_targets.insert(
                    src.source_key.clone(),
                    SourceRenderTarget::new(&self.device, w, h),
                );
            }
            let rt = self
                .source_targets
                .get_mut(&src.source_key)
                .expect("source target exists");
            self.pipelines.encode_source(
                &self.device,
                &self.queue,
                &mut encoder,
                &self.media_pool,
                &self.growth,
                src,
                rt,
            );
        }

        self.queue.submit(std::iter::once(encoder.finish()));
    }

    /// Composites `surfaces` + `stage` (patterns/blackout/warp) and presents to the named window
    /// output (`"main"` or `"projector"`). Automatically recovers from `Lost` / `Outdated` surfaces.
    ///
    /// When `capture_frame` is `true`, copies the composited stage texture into the non-blocking
    /// triple-buffered `FrameCaptureTap` for video recording.
    pub fn composite_stage_to_output(
        &mut self,
        output_name: &str,
        surfaces: &[GpuSurfaceQuad],
        stage: &GpuStageConfig,
        capture_frame: bool,
    ) -> Result<PresentStatus, GpuError> {
        let Some(output) = self.outputs.get_mut(output_name) else {
            return Err(GpuError::OutputNotFound(output_name.to_string()));
        };

        let [surf_w, surf_h] = output.size;
        let surf_format = output.config.format;

        let (frame, was_suboptimal) = match output.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex) => (tex, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => (tex, true),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                output.surface.configure(&self.device, &output.config);
                return Ok(PresentStatus::Reconfigured);
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => {
                return Ok(PresentStatus::Skipped);
            }
        };

        let needs_stage = match self.stage_targets.get(output_name) {
            Some(st) => st.width != surf_w || st.height != surf_h,
            None => true,
        };
        if needs_stage {
            self.stage_targets.insert(
                output_name.to_string(),
                StageRenderTarget::new(&self.device, surf_w, surf_h),
            );
        }
        let stage_target = self
            .stage_targets
            .get_mut(output_name)
            .expect("stage target exists");

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_composite_output_enc"),
            });

        self.pipelines.encode_stage_composite(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.source_targets,
            &self.media_pool,
            surfaces,
            stage,
            stage_target,
        );

        let copied = if capture_frame {
            self.capture_tap.enqueue_copy(
                &self.device,
                &mut encoder,
                stage_target.active_texture(),
                surf_w,
                surf_h,
            )
        } else {
            false
        };

        let swap_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.pipelines.encode_blit_to_surface(
            &self.device,
            &self.queue,
            &mut encoder,
            stage_target,
            &swap_view,
            surf_format,
        );

        self.queue.submit(std::iter::once(encoder.finish()));
        self.queue.present(frame);

        if copied {
            self.capture_tap.start_pending_maps();
        }

        if was_suboptimal {
            if let Some(out) = self.outputs.get(output_name) {
                out.surface.configure(&self.device, &out.config);
            }
            Ok(PresentStatus::Suboptimal)
        } else {
            Ok(PresentStatus::Presented)
        }
    }

    /// Convenience fast-path when multi-surface mode is off: composites a single full-stage
    /// source (`source_key`) with global stage keystone, patterns, and blackout.
    pub fn render_single_source_to_output(
        &mut self,
        output_name: &str,
        source_key: &str,
        stage: &GpuStageConfig,
        capture_frame: bool,
    ) -> Result<PresentStatus, GpuError> {
        let single = [GpuSurfaceQuad::full_stage(source_key)];
        self.composite_stage_to_output(output_name, &single, stage, capture_frame)
    }

    /// Polls the non-blocking triple-buffered `FrameCaptureTap` for the next completed RGBA8 frame.
    pub fn poll_captured_rgba_frame(&mut self) -> Option<CapturedFrame> {
        self.capture_tap.poll_captured_rgba_frame(&self.device)
    }

    /// Renders `sources` + `surfaces` + `stage` completely offscreen and returns tightly packed
    /// `Rgba8Unorm` pixels (`viewport_size[0] * viewport_size[1] * 4` bytes).
    /// Also optionally feeds `FrameCaptureTap` when `enqueue_capture` is true.
    pub fn render_headless_rgba8(
        &mut self,
        sources: &[GpuSourceFrame],
        source_size: [u32; 2],
        surfaces: &[GpuSurfaceQuad],
        stage: &GpuStageConfig,
    ) -> Result<Vec<u8>, GpuError> {
        let vw = stage.viewport_size[0];
        let vh = stage.viewport_size[1];
        if vw == 0 || vh == 0 {
            return Err(GpuError::InvalidDimensions {
                width: vw,
                height: vh,
            });
        }

        self.render_sources_at(sources, source_size, GrowthPace::AtOnce);

        let mut stage_rt = StageRenderTarget::new(&self.device, vw, vh);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_headless_stage_enc"),
            });
        self.pipelines.encode_stage_composite(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.source_targets,
            &self.media_pool,
            surfaces,
            stage,
            &mut stage_rt,
        );
        self.queue.submit(std::iter::once(encoder.finish()));

        readback_texture_rgba8_sync(&self.device, &self.queue, stage_rt.active_texture(), vw, vh)
    }

    /// Composites `surfaces` + `stage` without a window. The picture stays on the graphics card.
    pub fn composite_offscreen(&mut self, surfaces: &[GpuSurfaceQuad], stage: &GpuStageConfig) {
        const KEY: &str = "offscreen";
        let [w, h] = stage.viewport_size;
        let target = self
            .stage_targets
            .remove(KEY)
            .filter(|target| target.width == w && target.height == h);
        let mut target = target.unwrap_or_else(|| StageRenderTarget::new(&self.device, w, h));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_offscreen_stage_enc"),
            });
        self.pipelines.encode_stage_composite(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.source_targets,
            &self.media_pool,
            surfaces,
            stage,
            &mut target,
        );
        self.queue.submit(std::iter::once(encoder.finish()));
        self.stage_targets.insert(KEY.to_string(), target);
    }

    /// Waits until the graphics card has drawn everything it was given.
    pub fn wait_idle(&self) {
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// Renders a headless frame and schedules a non-blocking copy into `FrameCaptureTap`
    /// (useful for testing the capture ring without a live window).
    pub fn render_headless_into_capture_tap(
        &mut self,
        sources: &[GpuSourceFrame],
        source_size: [u32; 2],
        surfaces: &[GpuSurfaceQuad],
        stage: &GpuStageConfig,
    ) -> Result<bool, GpuError> {
        let vw = stage.viewport_size[0];
        let vh = stage.viewport_size[1];
        if vw == 0 || vh == 0 {
            return Err(GpuError::InvalidDimensions {
                width: vw,
                height: vh,
            });
        }

        self.render_sources_at(sources, source_size, GrowthPace::AtOnce);

        let mut stage_rt = StageRenderTarget::new(&self.device, vw, vh);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_headless_capture_enc"),
            });
        self.pipelines.encode_stage_composite(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.source_targets,
            &self.media_pool,
            surfaces,
            stage,
            &mut stage_rt,
        );
        let copied = self.capture_tap.enqueue_copy(
            &self.device,
            &mut encoder,
            stage_rt.active_texture(),
            vw,
            vh,
        );
        self.queue.submit(std::iter::once(encoder.finish()));
        if copied {
            self.capture_tap.start_pending_maps();
        }
        Ok(copied)
    }

    /// Renders an offscreen full-FX still image at `long_edge` (default 4K = `3840`) without
    /// altering any live swapchain, returning encoded PNG bytes.
    pub fn render_4k_png_bytes(
        &mut self,
        sources: &[GpuSourceFrame],
        surfaces: &[GpuSurfaceQuad],
        stage: &GpuStageConfig,
        long_edge: u32,
    ) -> Result<Vec<u8>, GpuError> {
        render_4k_png_bytes(
            &self.device,
            &self.queue,
            &mut self.pipelines,
            &self.media_pool,
            &mut self.growth,
            sources,
            surfaces,
            stage,
            long_edge,
        )
    }
}
