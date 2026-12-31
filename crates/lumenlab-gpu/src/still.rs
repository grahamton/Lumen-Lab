//! Small still pictures of looks, drawn between two frames of the live picture. Nothing here waits
//! for the graphics card: a still is asked for in one frame and picked up in a later one.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::context::GpuEngine;
use crate::export::{aligned_bytes_per_row, strip_row_padding};
use crate::growth::GrowthPace;
use crate::pipeline::{SourceRenderTarget, StageRenderTarget};
use crate::types::{GpuSourceFrame, GpuStageConfig, GpuSurfaceQuad};

/// Size that stills are drawn at. Twice what is kept, as shrinking them smooths fine lines.
pub const STILL_SIZE: [u32; 2] = [640, 360];

/// The source key of a still of a look that is not on screen.
pub const STILL_KEY: &str = "__still__";

const IDLE: u8 = 0;
const DRAWING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;

/// What stills are drawn on. Made once, so that a later still makes nothing new.
pub(crate) struct StillTarget {
    /// The one source of the still, in the form that the compositor asks for.
    sources: HashMap<String, SourceRenderTarget>,
    stage: StageRenderTarget,
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
}

impl StillTarget {
    fn new(device: &wgpu::Device) -> Self {
        let [width, height] = STILL_SIZE;
        let mut source = SourceRenderTarget::new(device, width, height);
        source.best_quality = true;
        Self {
            sources: HashMap::from([(STILL_KEY.to_string(), source)]),
            stage: StageRenderTarget::new(device, width, height),
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lumenlab_still"),
                size: u64::from(aligned_bytes_per_row(width)) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            state: Arc::new(AtomicU8::new(IDLE)),
        }
    }
}

impl GpuEngine {
    /// Makes what stills need, so that the first one takes no longer than the others.
    pub fn prepare_stills(&mut self) {
        if self.still.is_none() {
            self.still = Some(StillTarget::new(&self.device));
        }
    }

    /// Draws a still of `source`. Call it once a frame, after `render_sources`, until it returns
    /// `true`, and then `take_still`.
    ///
    /// A pattern that remembers has to grow first. The source key says from where: with that of a
    /// look on screen the still shows the pattern as it is there, and with [`STILL_KEY`] it grows a
    /// new one, a little in each frame. `is_first` starts that anew.
    pub fn draw_still(&mut self, source: &GpuSourceFrame, is_first: bool) -> bool {
        self.prepare_stills();
        let is_new = source.source_key == STILL_KEY;
        if is_new && is_first {
            self.growth.forget_source(STILL_KEY);
        }
        let Some(target) = &mut self.still else {
            return false;
        };
        if target.state.load(Ordering::Acquire) != IDLE {
            return false;
        }
        let (pattern, file) = (source.visualizer.gen_type, source.visualizer.gen_file);
        if is_new {
            self.pipelines.grow(
                &self.device,
                &self.queue,
                &mut self.growth,
                &self.media_pool,
                source,
                STILL_SIZE,
                GrowthPace::Background,
            );
        }
        if !self.growth.is_grown(&source.source_key, pattern, file) {
            return false;
        }

        let Some(picture) = target.sources.get_mut(STILL_KEY) else {
            return false;
        };
        let [width, height] = STILL_SIZE;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_still_enc"),
            });
        self.pipelines.encode_source(
            &self.device,
            &self.queue,
            &mut encoder,
            &self.media_pool,
            &self.growth,
            source,
            picture,
        );
        self.pipelines.encode_stage_composite(
            &self.device,
            &self.queue,
            &mut encoder,
            &target.sources,
            &self.media_pool,
            &[GpuSurfaceQuad::full_stage(STILL_KEY)],
            &GpuStageConfig::full_viewport(width, height),
            &mut target.stage,
        );
        encoder.copy_texture_to_buffer(
            target.stage.active_texture().as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(aligned_bytes_per_row(width)),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);

        target.state.store(DRAWING, Ordering::Release);
        let state = Arc::clone(&target.state);
        target
            .buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let now = if result.is_ok() { READY } else { FAILED };
                state.store(now, Ordering::Release);
            });
        if is_new {
            self.growth.forget_source(STILL_KEY);
        }
        true
    }

    /// The still that was drawn, as RGBA pixels of [`STILL_SIZE`], or `None` while the graphics card
    /// is still busy with it. The pixels are empty if it failed.
    pub fn take_still(&mut self) -> Option<Vec<u8>> {
        let target = self.still.as_mut()?;
        if target.state.load(Ordering::Acquire) == DRAWING {
            let _ = self.device.poll(wgpu::PollType::Poll);
        }
        let pixels = match target.state.load(Ordering::Acquire) {
            READY => {
                let [width, height] = STILL_SIZE;
                let bytes_per_row = aligned_bytes_per_row(width);
                let pixels = match target.buffer.slice(..).get_mapped_range() {
                    Ok(mapped) => strip_row_padding(&mapped, width, height, bytes_per_row),
                    Err(_) => Vec::new(),
                };
                target.buffer.unmap();
                pixels
            }
            FAILED => Vec::new(),
            _ => return None,
        };
        target.state.store(IDLE, Ordering::Release);
        Some(pixels)
    }
}
