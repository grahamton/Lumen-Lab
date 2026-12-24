//! Offscreen 4K PNG still export and non-blocking triple-buffered frame capture tap.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder};

use crate::growth::{Growth, GrowthPace};
use crate::pipeline::{MediaTexturePool, PipelineCache, SourceRenderTarget, StageRenderTarget};
use crate::types::{CapturedFrame, GpuError, GpuSourceFrame, GpuStageConfig, GpuSurfaceQuad};

const CAPTURE_SLOTS: usize = 3;

const SLOT_IDLE: u8 = 0;
const SLOT_COPIED: u8 = 1;
const SLOT_MAPPING: u8 = 2;
const SLOT_READY: u8 = 3;
const SLOT_FAILED: u8 = 4;

/// Computes `bytes_per_row` aligned up to `wgpu::COPY_BYTES_PER_ROW_ALIGNMENT` (256 bytes).
pub(crate) fn aligned_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    unpadded.div_ceil(align) * align
}

/// Strips 256-byte row alignment padding from a mapped `Rgba8Unorm` staging buffer.
pub(crate) fn strip_row_padding(
    mapped: &[u8],
    width: u32,
    height: u32,
    padded_bpr: u32,
) -> Vec<u8> {
    let unpadded_bpr = (width * 4) as usize;
    let padded_bpr = padded_bpr as usize;
    let mut out = Vec::with_capacity(unpadded_bpr * height as usize);
    for row in 0..height as usize {
        let start = row * padded_bpr;
        out.extend_from_slice(&mapped[start..start + unpadded_bpr]);
    }
    out
}

/// Computes aspect-preserving export dimensions where the longer edge equals `long_edge`.
pub fn compute_export_dimensions(aspect: f32, long_edge: u32) -> [u32; 2] {
    let edge = long_edge.max(1) as f32;
    let safe_aspect = if aspect.is_finite() && aspect > 0.01 {
        aspect
    } else {
        16.0 / 9.0
    };
    if safe_aspect >= 1.0 {
        let w = edge.round().max(1.0) as u32;
        let h = (edge / safe_aspect).round().max(1.0) as u32;
        [w, h]
    } else {
        let w = (edge * safe_aspect).round().max(1.0) as u32;
        let h = edge.round().max(1.0) as u32;
        [w, h]
    }
}

/// Synchronously reads an `Rgba8Unorm` texture back into a tightly packed CPU RGBA8 buffer.
pub(crate) fn readback_texture_rgba8_sync(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, GpuError> {
    let padded_bpr = aligned_bytes_per_row(width);
    let buffer_size = u64::from(padded_bpr) * u64::from(height);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lumenlab_sync_readback"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("lumenlab_sync_readback_enc"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let state = Arc::new(AtomicU8::new(SLOT_MAPPING));
    let state_cb = Arc::clone(&state);
    slice.map_async(wgpu::MapMode::Read, move |res| {
        state_cb.store(
            if res.is_ok() { SLOT_READY } else { SLOT_FAILED },
            Ordering::Release,
        );
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    if state.load(Ordering::Acquire) != SLOT_READY {
        return Err(GpuError::Readback("staging buffer map_async failed".into()));
    }

    let rgba8 = {
        let view = slice
            .get_mapped_range()
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        strip_row_padding(&view, width, height, padded_bpr)
    };
    staging.unmap();
    Ok(rgba8)
}

/// Renders the full visualizer + post-FX + projection compositor offscreen at `long_edge`
/// (e.g. `3840` for 4K) without touching any window swapchain, returning encoded PNG bytes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_4k_png_bytes(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipelines: &mut PipelineCache,
    media_pool: &MediaTexturePool,
    growth: &mut Growth,
    sources: &[GpuSourceFrame],
    surfaces: &[GpuSurfaceQuad],
    stage: &GpuStageConfig,
    long_edge: u32,
) -> Result<Vec<u8>, GpuError> {
    let stage_aspect = if stage.viewport_size[1] > 0 {
        stage.viewport_size[0] as f32 / stage.viewport_size[1] as f32
    } else {
        16.0 / 9.0
    };
    let [export_w, export_h] = compute_export_dimensions(stage_aspect, long_edge);

    // Scale output_rect proportionally into export pixel space.
    let scale_x = export_w as f32 / stage.viewport_size[0].max(1) as f32;
    let scale_y = export_h as f32 / stage.viewport_size[1].max(1) as f32;
    let export_stage = GpuStageConfig {
        viewport_size: [export_w, export_h],
        output_rect: [
            stage.output_rect[0] * scale_x,
            stage.output_rect[1] * scale_y,
            stage.output_rect[2] * scale_x,
            stage.output_rect[3] * scale_y,
        ],
        ..*stage
    };

    let src_w = (export_stage.output_rect[2].round() as u32).max(1);
    let src_h = (export_stage.output_rect[3].round() as u32).max(1);

    let mut temp_sources: HashMap<String, SourceRenderTarget> = HashMap::new();
    let mut temp_stage = StageRenderTarget::new(device, export_w, export_h);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("lumenlab_4k_export_enc"),
    });

    for src in sources {
        let rt = temp_sources
            .entry(src.source_key.clone())
            .or_insert_with(|| SourceRenderTarget::new(device, src_w, src_h));
        rt.best_quality = true;
        let size = [src_w, src_h];
        pipelines.grow(
            device,
            queue,
            growth,
            media_pool,
            src,
            size,
            GrowthPace::Still,
        );
        pipelines.encode_source(device, queue, &mut encoder, media_pool, growth, src, rt);
    }

    pipelines.encode_stage_composite(
        device,
        queue,
        &mut encoder,
        &temp_sources,
        media_pool,
        surfaces,
        &export_stage,
        &mut temp_stage,
    );

    let padded_bpr = aligned_bytes_per_row(export_w);
    let buffer_size = u64::from(padded_bpr) * u64::from(export_h);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("lumenlab_4k_staging"),
        size: buffer_size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: temp_stage.active_texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(export_h),
            },
        },
        wgpu::Extent3d {
            width: export_w,
            height: export_h,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(std::iter::once(encoder.finish()));

    let slice = staging.slice(..);
    let map_state = Arc::new(AtomicU8::new(SLOT_MAPPING));
    let cb_state = Arc::clone(&map_state);
    slice.map_async(wgpu::MapMode::Read, move |res| {
        cb_state.store(
            if res.is_ok() { SLOT_READY } else { SLOT_FAILED },
            Ordering::Release,
        );
    });
    let _ = device.poll(wgpu::PollType::wait_indefinitely());

    if map_state.load(Ordering::Acquire) != SLOT_READY {
        return Err(GpuError::Readback(
            "4K export staging buffer failed to map".into(),
        ));
    }

    let rgba8 = {
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| GpuError::Readback(e.to_string()))?;
        strip_row_padding(&mapped, export_w, export_h, padded_bpr)
    };
    staging.unmap();

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(&rgba8, export_w, export_h, ExtendedColorType::Rgba8)
        .map_err(|e| GpuError::PngEncode(e.to_string()))?;

    Ok(png_bytes)
}

struct CaptureSlot {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    padded_bpr: u32,
    state: Arc<AtomicU8>,
    frame_seq: u64,
}

/// Non-blocking triple-buffered GPU -> CPU staging ring for 60fps video recording.
///
/// Captures the true GPU-composited projection stage without stalling render frames.
pub struct FrameCaptureTap {
    slots: Vec<CaptureSlot>,
    next_seq: u64,
}

impl Default for FrameCaptureTap {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameCaptureTap {
    pub fn new() -> Self {
        Self {
            slots: Vec::with_capacity(CAPTURE_SLOTS),
            next_seq: 1,
        }
    }

    fn ensure_slots(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let padded_bpr = aligned_bytes_per_row(width);
        let needed_size = u64::from(padded_bpr) * u64::from(height);

        let mismatch = self.slots.len() != CAPTURE_SLOTS
            || self
                .slots
                .iter()
                .any(|s| s.width != width || s.height != height);
        if !mismatch {
            return;
        }

        // Unmap any ready slots before reallocating.
        for slot in &self.slots {
            if slot.state.load(Ordering::Acquire) == SLOT_READY {
                slot.buffer.unmap();
            }
        }
        self.slots.clear();

        for i in 0..CAPTURE_SLOTS {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&format!("lumenlab_capture_slot_{i}")),
                size: needed_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            self.slots.push(CaptureSlot {
                buffer,
                width,
                height,
                padded_bpr,
                state: Arc::new(AtomicU8::new(SLOT_IDLE)),
                frame_seq: 0,
            });
        }
    }

    /// Encodes a copy from `src_texture` (`Rgba8Unorm`) into an idle ring slot.
    /// Returns `true` if a copy was scheduled, or `false` if all 3 slots are busy (drops frame rather than stalling).
    pub(crate) fn enqueue_copy(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        src_texture: &wgpu::Texture,
        width: u32,
        height: u32,
    ) -> bool {
        if width == 0 || height == 0 {
            return false;
        }
        self.ensure_slots(device, width, height);

        let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.state.load(Ordering::Acquire) == SLOT_IDLE)
        else {
            return false;
        };

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: src_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &slot.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(slot.padded_bpr),
                    rows_per_image: Some(slot.height),
                },
            },
            wgpu::Extent3d {
                width: slot.width,
                height: slot.height,
                depth_or_array_layers: 1,
            },
        );

        slot.frame_seq = self.next_seq;
        self.next_seq += 1;
        slot.state.store(SLOT_COPIED, Ordering::Release);
        true
    }

    /// Initiates async buffer mapping on any slot whose GPU copy was just submitted.
    pub(crate) fn start_pending_maps(&mut self) {
        for slot in &mut self.slots {
            if slot.state.load(Ordering::Acquire) == SLOT_COPIED {
                slot.state.store(SLOT_MAPPING, Ordering::Release);
                let state_cb = Arc::clone(&slot.state);
                slot.buffer
                    .slice(..)
                    .map_async(wgpu::MapMode::Read, move |res| {
                        state_cb.store(
                            if res.is_ok() { SLOT_READY } else { SLOT_FAILED },
                            Ordering::Release,
                        );
                    });
            }
        }
    }

    /// Non-blocking poll: returns the oldest completed RGBA8 frame if ready.
    pub fn poll_captured_rgba_frame(&mut self, device: &wgpu::Device) -> Option<CapturedFrame> {
        let _ = device.poll(wgpu::PollType::Poll);

        // Reset any failed slots back to idle.
        for slot in &self.slots {
            if slot.state.load(Ordering::Acquire) == SLOT_FAILED {
                slot.state.store(SLOT_IDLE, Ordering::Release);
            }
        }

        // Pick oldest ready slot by frame_seq.
        let ready_idx = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.state.load(Ordering::Acquire) == SLOT_READY)
            .min_by_key(|(_, s)| s.frame_seq)
            .map(|(i, _)| i)?;

        let slot = &self.slots[ready_idx];
        let rgba8 = {
            let Ok(mapped) = slot.buffer.slice(..).get_mapped_range() else {
                slot.buffer.unmap();
                slot.state.store(SLOT_IDLE, Ordering::Release);
                return None;
            };
            strip_row_padding(&mapped, slot.width, slot.height, slot.padded_bpr)
        };
        slot.buffer.unmap();
        slot.state.store(SLOT_IDLE, Ordering::Release);

        Some(CapturedFrame {
            width: slot.width,
            height: slot.height,
            rgba8,
        })
    }
}
