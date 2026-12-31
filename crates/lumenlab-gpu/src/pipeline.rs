//! GPU shader pipelines, pooled offscreen source render targets, stage ping-pong
//! buffers, and the media texture pool.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::growth::{Growth, GrowthPace, VISUALIZER_WGSL};
use crate::types::{
    CompositorUniformsRaw, GpuBlendMode, GpuError, GpuPatternMode, GpuScanPattern, GpuSourceFrame,
    GpuStageConfig, GpuSurfaceQuad, PostFxUniformsRaw, SCAN_BACKDROP_KEY, SCAN_DEPTH_KEY,
    VisualizerUniformsRaw, identity_3x3, mul_3x3,
};

pub const BLOOM_MIPS: usize = 5;
pub const BLOOM_THRESHOLD: f32 = 0.6;
pub const BLOOM_SMOOTHING: f32 = 0.9;
pub const BLOOM_RADIUS: f32 = 0.4;
pub const BLOOM_GAIN: f32 = 0.45;

const VIS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const EDGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
pub(crate) const STAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Most pixels that a wide color split draws again for red and for blue of a heavy pattern. More get
/// stretched, as the eye sees less detail in them than in green, which stays sharp.
const HEAVY_SPLIT_PIXELS: f32 = 1920.0 * 1080.0;

/// `pattern_type` value that selects the scan branch of `fs_pattern`.
const SCAN_PATTERN_TYPE: u32 = 10;

fn create_rt_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    extra_usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | extra_usage,
        texture_binding_view_dimension: None,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_uniform_buffer(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Manages decoded static image and streaming video textures uploaded as `Rgba8Unorm`.
pub struct MediaTexturePool {
    _placeholder_tex: wgpu::Texture,
    placeholder_view: wgpu::TextureView,
    entries: HashMap<String, MediaTextureEntry>,
}

struct MediaTextureEntry {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    aspect: f32,
}

impl MediaTexturePool {
    pub(crate) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let placeholder_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lumenlab_media_placeholder"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            texture_binding_view_dimension: None,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &placeholder_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[0u8, 0, 0, 0],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let placeholder_view = placeholder_tex.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _placeholder_tex: placeholder_tex,
            placeholder_view,
            entries: HashMap::new(),
        }
    }

    /// Uploads or updates an RGBA8 image/video frame under `key`.
    /// Reuses the existing GPU texture when dimensions match (zero allocation for 60fps video).
    pub fn upload_media_rgba8(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        width: u32,
        height: u32,
        rgba8: &[u8],
    ) -> Result<(), GpuError> {
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidDimensions { width, height });
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or(GpuError::InvalidDimensions { width, height })?;
        if rgba8.len() != expected {
            return Err(GpuError::InvalidMediaBuffer {
                expected,
                actual: rgba8.len(),
            });
        }

        let needs_alloc = match self.entries.get(key) {
            Some(entry) => entry.width != width || entry.height != height,
            None => true,
        };

        if needs_alloc {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("lumenlab_media_texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                texture_binding_view_dimension: None,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            self.entries.insert(
                key.to_string(),
                MediaTextureEntry {
                    texture,
                    view,
                    width,
                    height,
                    aspect: width as f32 / height as f32,
                },
            );
        }

        let entry = self
            .entries
            .get(key)
            .expect("media entry was just inserted");
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &entry.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba8,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );

        Ok(())
    }

    /// Removes a media texture from GPU memory.
    pub fn remove_media(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Returns whether a media texture exists for `key`.
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns `(view, image_aspect)` for `key`, falling back to the 1x1 transparent placeholder.
    pub(crate) fn get_or_placeholder(&self, key: Option<&str>) -> (&wgpu::TextureView, f32) {
        if let Some(k) = key
            && let Some(entry) = self.entries.get(k)
        {
            return (&entry.view, entry.aspect);
        }
        (&self.placeholder_view, 1.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceOutputSlot {
    Graded,
    Post,
    Final,
}

/// The content drawn once more to each side, for the red and blue of a wide color split.
struct SplitTarget {
    size: [u32; 2],
    red: SplitSide,
    blue: SplitSide,
}

struct SplitSide {
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    uniform: wgpu::Buffer,
}

impl SplitTarget {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let side = || {
            let (_tex, view) = create_rt_texture(
                device,
                "lumenlab_src_split",
                size[0],
                size[1],
                VIS_FORMAT,
                wgpu::TextureUsages::empty(),
            );
            let bytes = std::mem::size_of::<VisualizerUniformsRaw>() as u64;
            let uniform = create_uniform_buffer(device, "lumenlab_split_uniform", bytes);
            SplitSide {
                _tex,
                view,
                uniform,
            }
        };
        Self {
            size,
            red: side(),
            blue: side(),
        }
    }
}

/// Offscreen render target pyramid for a single unique visual source.
pub(crate) struct SourceRenderTarget {
    pub width: u32,
    pub height: u32,

    _content_tex: wgpu::Texture,
    content_view: wgpu::TextureView,
    _graded_tex: wgpu::Texture,
    graded_view: wgpu::TextureView,
    _post_tex: wgpu::Texture,
    post_view: wgpu::TextureView,
    _final_tex: wgpu::Texture,
    final_view: wgpu::TextureView,

    _bloom_bright_tex: wgpu::Texture,
    bloom_bright_view: wgpu::TextureView,
    bloom_h: Vec<(wgpu::Texture, wgpu::TextureView, [u32; 2])>,
    bloom_v: Vec<(wgpu::Texture, wgpu::TextureView, [u32; 2])>,

    vis_uniform: wgpu::Buffer,
    bloom_hp_uniform: wgpu::Buffer,
    bloom_h_uniforms: Vec<wgpu::Buffer>,
    bloom_v_uniforms: Vec<wgpu::Buffer>,
    bloom_comp_uniform: wgpu::Buffer,
    final_post_uniform: wgpu::Buffer,

    /// For a still picture, which may take as long as it needs.
    pub best_quality: bool,
    /// Made when a wide color split is first used.
    split: Option<SplitTarget>,
    /// Made when Edges is first used.
    edges: Option<wgpu::TextureView>,

    output_slot: SourceOutputSlot,
}

impl SourceRenderTarget {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let (_content_tex, content_view) = create_rt_texture(
            device,
            "lumenlab_src_content",
            w,
            h,
            VIS_FORMAT,
            wgpu::TextureUsages::empty(),
        );
        let (_graded_tex, graded_view) = create_rt_texture(
            device,
            "lumenlab_src_graded",
            w,
            h,
            VIS_FORMAT,
            wgpu::TextureUsages::empty(),
        );
        let (_post_tex, post_view) = create_rt_texture(
            device,
            "lumenlab_src_post",
            w,
            h,
            VIS_FORMAT,
            wgpu::TextureUsages::empty(),
        );
        let (_final_tex, final_view) = create_rt_texture(
            device,
            "lumenlab_src_final",
            w,
            h,
            VIS_FORMAT,
            wgpu::TextureUsages::empty(),
        );

        let mut rx = (w / 2).max(1);
        let mut ry = (h / 2).max(1);
        let (_bloom_bright_tex, bloom_bright_view) = create_rt_texture(
            device,
            "lumenlab_bloom_bright",
            rx,
            ry,
            VIS_FORMAT,
            wgpu::TextureUsages::empty(),
        );

        let mut bloom_h = Vec::with_capacity(BLOOM_MIPS);
        let mut bloom_v = Vec::with_capacity(BLOOM_MIPS);
        let mut bloom_h_uniforms = Vec::with_capacity(BLOOM_MIPS);
        let mut bloom_v_uniforms = Vec::with_capacity(BLOOM_MIPS);
        let post_size = std::mem::size_of::<PostFxUniformsRaw>() as u64;

        for i in 0..BLOOM_MIPS {
            let (th, vh) = create_rt_texture(
                device,
                &format!("lumenlab_bloom_h_{i}"),
                rx,
                ry,
                VIS_FORMAT,
                wgpu::TextureUsages::empty(),
            );
            let (tv, vv) = create_rt_texture(
                device,
                &format!("lumenlab_bloom_v_{i}"),
                rx,
                ry,
                VIS_FORMAT,
                wgpu::TextureUsages::empty(),
            );
            bloom_h.push((th, vh, [rx, ry]));
            bloom_v.push((tv, vv, [rx, ry]));
            bloom_h_uniforms.push(create_uniform_buffer(
                device,
                &format!("lumenlab_bloom_h_u_{i}"),
                post_size,
            ));
            bloom_v_uniforms.push(create_uniform_buffer(
                device,
                &format!("lumenlab_bloom_v_u_{i}"),
                post_size,
            ));
            rx = (rx / 2).max(1);
            ry = (ry / 2).max(1);
        }

        let vis_uniform = create_uniform_buffer(
            device,
            "lumenlab_vis_uniform",
            std::mem::size_of::<VisualizerUniformsRaw>() as u64,
        );
        let bloom_hp_uniform = create_uniform_buffer(device, "lumenlab_bloom_hp_u", post_size);
        let bloom_comp_uniform = create_uniform_buffer(device, "lumenlab_bloom_comp_u", post_size);
        let final_post_uniform = create_uniform_buffer(device, "lumenlab_final_post_u", post_size);

        Self {
            width: w,
            height: h,
            _content_tex,
            content_view,
            _graded_tex,
            graded_view,
            _post_tex,
            post_view,
            _final_tex,
            final_view,
            _bloom_bright_tex,
            bloom_bright_view,
            bloom_h,
            bloom_v,
            vis_uniform,
            bloom_hp_uniform,
            bloom_h_uniforms,
            bloom_v_uniforms,
            bloom_comp_uniform,
            final_post_uniform,
            best_quality: false,
            split: None,
            edges: None,
            output_slot: SourceOutputSlot::Graded,
        }
    }

    pub fn output_view(&self) -> &wgpu::TextureView {
        match self.output_slot {
            SourceOutputSlot::Graded => &self.graded_view,
            SourceOutputSlot::Post => &self.post_view,
            SourceOutputSlot::Final => &self.final_view,
        }
    }
}

/// Ping-pong stage compositing target (`Rgba8Unorm`, readable for `Multiply` and capture).
pub(crate) struct StageRenderTarget {
    pub width: u32,
    pub height: u32,
    ping_tex: wgpu::Texture,
    ping_view: wgpu::TextureView,
    pong_tex: wgpu::Texture,
    pong_view: wgpu::TextureView,
    active_is_ping: bool,
    surface_uniforms: Vec<wgpu::Buffer>,
    pattern_uniform: wgpu::Buffer,
    scan_layer_uniform: wgpu::Buffer,
    blit_uniform: wgpu::Buffer,
}

impl StageRenderTarget {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let (ping_tex, ping_view) = create_rt_texture(
            device,
            "lumenlab_stage_ping",
            w,
            h,
            STAGE_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
        );
        let (pong_tex, pong_view) = create_rt_texture(
            device,
            "lumenlab_stage_pong",
            w,
            h,
            STAGE_FORMAT,
            wgpu::TextureUsages::COPY_SRC,
        );
        let u_size = std::mem::size_of::<CompositorUniformsRaw>() as u64;
        Self {
            width: w,
            height: h,
            ping_tex,
            ping_view,
            pong_tex,
            pong_view,
            active_is_ping: true,
            surface_uniforms: Vec::new(),
            pattern_uniform: create_uniform_buffer(device, "lumenlab_pattern_u", u_size),
            scan_layer_uniform: create_uniform_buffer(device, "lumenlab_scan_layer_u", u_size),
            blit_uniform: create_uniform_buffer(device, "lumenlab_blit_u", u_size),
        }
    }

    pub fn active_texture(&self) -> &wgpu::Texture {
        if self.active_is_ping {
            &self.ping_tex
        } else {
            &self.pong_tex
        }
    }

    pub fn active_view(&self) -> &wgpu::TextureView {
        if self.active_is_ping {
            &self.ping_view
        } else {
            &self.pong_view
        }
    }

    fn ensure_surface_uniform_count(&mut self, device: &wgpu::Device, count: usize) {
        let u_size = std::mem::size_of::<CompositorUniformsRaw>() as u64;
        while self.surface_uniforms.len() < count {
            let idx = self.surface_uniforms.len();
            self.surface_uniforms.push(create_uniform_buffer(
                device,
                &format!("lumenlab_surface_u_{idx}"),
                u_size,
            ));
        }
    }
}

/// All compiled WGSL shader modules, bind group layouts, and render pipelines.
pub(crate) struct PipelineCache {
    pub linear_sampler: wgpu::Sampler,

    comp_shader: wgpu::ShaderModule,

    bgl_vis_content: wgpu::BindGroupLayout,
    bgl_vis_edges: wgpu::BindGroupLayout,
    bgl_vis_grade: wgpu::BindGroupLayout,
    bgl_post_single: wgpu::BindGroupLayout,
    bgl_bloom_comp: wgpu::BindGroupLayout,
    bgl_comp_surface: wgpu::BindGroupLayout,
    bgl_comp_multiply: wgpu::BindGroupLayout,
    bgl_comp_pattern: wgpu::BindGroupLayout,

    blit_layout: wgpu::PipelineLayout,

    vis_content_pipeline: wgpu::RenderPipeline,
    vis_edges_pipeline: wgpu::RenderPipeline,
    vis_pointer_pipeline: wgpu::RenderPipeline,
    /// Holds every pattern, so it takes long to build. Until it is there, the other one is used.
    vis_exact_edges_pipeline: Arc<OnceLock<wgpu::RenderPipeline>>,
    vis_grade_pipelines: HashMap<(bool, bool, bool), wgpu::RenderPipeline>,

    bloom_highpass_pipeline: wgpu::RenderPipeline,
    bloom_blur_pipelines: Vec<wgpu::RenderPipeline>,
    bloom_composite_pipeline: wgpu::RenderPipeline,
    final_post_pipeline: wgpu::RenderPipeline,

    surface_normal_pipeline: wgpu::RenderPipeline,
    surface_screen_pipeline: wgpu::RenderPipeline,
    surface_add_pipeline: wgpu::RenderPipeline,
    surface_multiply_pipeline: wgpu::RenderPipeline,
    depth_sweep_pipeline: wgpu::RenderPipeline,

    pattern_replace_pipeline: wgpu::RenderPipeline,
    pattern_overlay_pipeline: wgpu::RenderPipeline,

    blit_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

fn uniform_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn sampler_bgl_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    fs_entry: &str,
    constants: &[(&str, f64)],
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_fullscreen"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs_entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn blend_premultiplied_normal() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

fn blend_premultiplied_screen() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrc,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

fn blend_add() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

impl PipelineCache {
    pub fn new(device: &wgpu::Device) -> Self {
        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lumenlab_linear_clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let vis_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_visualizer_wgsl"),
            source: wgpu::ShaderSource::Wgsl(VISUALIZER_WGSL.into()),
        });
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_bloom_post_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bloom_post.wgsl").into()),
        });
        let comp_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_compositor_wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/compositor.wgsl").into()),
        });

        let bgl_vis_content = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_vis_content"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
                texture_bgl_entry(7),
            ],
        });
        let bgl_vis_edges = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_vis_edges"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
                texture_bgl_entry(3),
                texture_bgl_entry(7),
            ],
        });
        let bgl_vis_grade = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_vis_grade"),
            entries: &[
                uniform_bgl_entry(0),
                sampler_bgl_entry(2),
                texture_bgl_entry(3),
                texture_bgl_entry(4),
                texture_bgl_entry(5),
                texture_bgl_entry(6),
            ],
        });
        let bgl_post_single = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_post_single"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
            ],
        });
        let bgl_bloom_comp = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_bloom_comp"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
                texture_bgl_entry(3),
                texture_bgl_entry(4),
                texture_bgl_entry(5),
                texture_bgl_entry(6),
                texture_bgl_entry(7),
            ],
        });
        let bgl_comp_surface = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_comp_surface"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
                texture_bgl_entry(4),
            ],
        });
        let bgl_comp_multiply = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_comp_multiply"),
            entries: &[
                uniform_bgl_entry(0),
                texture_bgl_entry(1),
                sampler_bgl_entry(2),
                texture_bgl_entry(3),
                texture_bgl_entry(4),
            ],
        });
        let bgl_comp_pattern = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_comp_pattern"),
            entries: &[uniform_bgl_entry(0)],
        });

        let vis_content_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_vis_content"),
            bind_group_layouts: &[Some(&bgl_vis_content)],
            immediate_size: 0,
        });
        let vis_edges_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_vis_edges"),
            bind_group_layouts: &[Some(&bgl_vis_edges)],
            immediate_size: 0,
        });
        let vis_grade_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_vis_grade"),
            bind_group_layouts: &[Some(&bgl_vis_grade)],
            immediate_size: 0,
        });
        let post_single_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_post_single"),
            bind_group_layouts: &[Some(&bgl_post_single)],
            immediate_size: 0,
        });
        let bloom_comp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_bloom_comp"),
            bind_group_layouts: &[Some(&bgl_bloom_comp)],
            immediate_size: 0,
        });
        let comp_surface_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_comp_surface"),
            bind_group_layouts: &[Some(&bgl_comp_surface)],
            immediate_size: 0,
        });
        let comp_multiply_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_comp_multiply"),
            bind_group_layouts: &[Some(&bgl_comp_multiply)],
            immediate_size: 0,
        });
        let comp_pattern_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_comp_pattern"),
            bind_group_layouts: &[Some(&bgl_comp_pattern)],
            immediate_size: 0,
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_blit"),
            bind_group_layouts: &[Some(&bgl_comp_surface)],
            immediate_size: 0,
        });

        let vis_content_pipeline = fullscreen_pipeline(
            device,
            "pipe_vis_content",
            &vis_content_layout,
            &vis_shader,
            "fs_content",
            &[],
            VIS_FORMAT,
            None,
        );

        let vis_pointer_pipeline = fullscreen_pipeline(
            device,
            "pipe_vis_pointer",
            &vis_content_layout,
            &vis_shader,
            "fs_pointer",
            &[],
            wgpu::TextureFormat::Rgba32Float,
            None,
        );

        let edges_pipeline = {
            let (device, shader) = (device.clone(), vis_shader.clone());
            move |exact: bool| {
                fullscreen_pipeline(
                    &device,
                    "pipe_vis_edges",
                    &vis_edges_layout,
                    &shader,
                    "fs_edges",
                    &[("EXACT_EDGES", f64::from(exact))],
                    EDGE_FORMAT,
                    None,
                )
            }
        };
        let vis_edges_pipeline = edges_pipeline(false);
        let vis_exact_edges_pipeline = Arc::new(OnceLock::new());
        let built = vis_exact_edges_pipeline.clone();
        std::thread::spawn(move || built.set(edges_pipeline(true)));

        // All of them now, so that turning an effect on never has to wait.
        let mut vis_grade_pipelines = HashMap::new();
        for key in 0..8 {
            let [edge, shift, grain] = [1, 2, 4].map(|bit| key & bit != 0);
            let pipeline = fullscreen_pipeline(
                device,
                &format!("pipe_vis_grade_{edge}_{shift}_{grain}"),
                &vis_grade_layout,
                &vis_shader,
                "fs_grade_effects",
                &[
                    ("USE_EDGE", f64::from(edge)),
                    ("USE_SHIFT", f64::from(shift)),
                    ("USE_FUSED_GRAIN", f64::from(grain)),
                ],
                VIS_FORMAT,
                None,
            );
            vis_grade_pipelines.insert((edge, shift, grain), pipeline);
        }

        let bloom_highpass_pipeline = fullscreen_pipeline(
            device,
            "pipe_bloom_highpass",
            &post_single_layout,
            &post_shader,
            "fs_bloom_highpass",
            &[],
            VIS_FORMAT,
            None,
        );

        let mut bloom_blur_pipelines = Vec::with_capacity(BLOOM_MIPS);
        for i in 0..BLOOM_MIPS {
            bloom_blur_pipelines.push(fullscreen_pipeline(
                device,
                &format!("pipe_bloom_blur_{i}"),
                &post_single_layout,
                &post_shader,
                "fs_bloom_blur",
                &[("KERNEL_IDX", i as f64)],
                VIS_FORMAT,
                None,
            ));
        }

        let bloom_composite_pipeline = fullscreen_pipeline(
            device,
            "pipe_bloom_composite",
            &bloom_comp_layout,
            &post_shader,
            "fs_bloom_composite",
            &[],
            VIS_FORMAT,
            None,
        );

        let final_post_pipeline = fullscreen_pipeline(
            device,
            "pipe_final_post",
            &post_single_layout,
            &post_shader,
            "fs_final_post",
            &[],
            VIS_FORMAT,
            None,
        );

        let surface_normal_pipeline = fullscreen_pipeline(
            device,
            "pipe_surface_normal",
            &comp_surface_layout,
            &comp_shader,
            "fs_surface",
            &[],
            STAGE_FORMAT,
            Some(blend_premultiplied_normal()),
        );
        let depth_sweep_pipeline = fullscreen_pipeline(
            device,
            "pipe_depth_sweep",
            &comp_surface_layout,
            &comp_shader,
            "fs_depth_sweep",
            &[],
            STAGE_FORMAT,
            Some(blend_premultiplied_normal()),
        );
        let surface_screen_pipeline = fullscreen_pipeline(
            device,
            "pipe_surface_screen",
            &comp_surface_layout,
            &comp_shader,
            "fs_surface",
            &[],
            STAGE_FORMAT,
            Some(blend_premultiplied_screen()),
        );
        let surface_add_pipeline = fullscreen_pipeline(
            device,
            "pipe_surface_add",
            &comp_surface_layout,
            &comp_shader,
            "fs_surface",
            &[],
            STAGE_FORMAT,
            Some(blend_add()),
        );
        let surface_multiply_pipeline = fullscreen_pipeline(
            device,
            "pipe_surface_multiply",
            &comp_multiply_layout,
            &comp_shader,
            "fs_surface_multiply",
            &[],
            STAGE_FORMAT,
            None,
        );

        let pattern_replace_pipeline = fullscreen_pipeline(
            device,
            "pipe_pattern_replace",
            &comp_pattern_layout,
            &comp_shader,
            "fs_pattern",
            &[],
            STAGE_FORMAT,
            Some(blend_premultiplied_normal()),
        );
        let pattern_overlay_pipeline = fullscreen_pipeline(
            device,
            "pipe_pattern_overlay",
            &comp_pattern_layout,
            &comp_shader,
            "fs_pattern",
            &[],
            STAGE_FORMAT,
            Some(blend_premultiplied_screen()),
        );

        Self {
            linear_sampler,
            comp_shader,
            bgl_vis_content,
            bgl_vis_edges,
            bgl_vis_grade,
            bgl_post_single,
            bgl_bloom_comp,
            bgl_comp_surface,
            bgl_comp_multiply,
            bgl_comp_pattern,
            blit_layout,
            vis_content_pipeline,
            vis_edges_pipeline,
            vis_pointer_pipeline,
            vis_exact_edges_pipeline,
            vis_grade_pipelines,
            bloom_highpass_pipeline,
            bloom_blur_pipelines,
            bloom_composite_pipeline,
            final_post_pipeline,
            surface_normal_pipeline,
            surface_screen_pipeline,
            surface_add_pipeline,
            surface_multiply_pipeline,
            depth_sweep_pipeline,
            pattern_replace_pipeline,
            pattern_overlay_pipeline,
            blit_pipelines: HashMap::new(),
        }
    }

    fn get_blit_pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.blit_pipelines.entry(format).or_insert_with(|| {
            fullscreen_pipeline(
                device,
                &format!("pipe_blit_{format:?}"),
                &self.blit_layout,
                &self.comp_shader,
                "fs_blit",
                &[],
                format,
                None,
            )
        })
    }

    /// Lets a pattern that remembers its last frame grow, before `encode_source` draws it. See
    /// `Growth::advance`.
    #[allow(clippy::too_many_arguments)]
    pub fn grow(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        growth: &mut Growth,
        media_pool: &MediaTexturePool,
        source: &GpuSourceFrame,
        size: [u32; 2],
        pace: GrowthPace,
    ) {
        let (media_view, image_aspect) = media_pool.get_or_placeholder(source.media_key.as_deref());
        let raw = (source.visualizer).to_raw(size[0], size[1], image_aspect, false, 0.0);
        let draw_pointer = |encoder: &mut wgpu::CommandEncoder,
                            uniform: &wgpu::Buffer,
                            view: &wgpu::TextureView| {
            let bind_group = self.content_bind_group(device, uniform, media_view, media_view);
            encode_fullscreen_pass(
                encoder,
                "pass_vis_pointer",
                view,
                &self.vis_pointer_pipeline,
                &bind_group,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );
        };
        growth.advance(
            device,
            queue,
            &source.source_key,
            &source.visualizer,
            &raw,
            pace,
            &draw_pointer,
        );
    }

    fn content_bind_group(
        &self,
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        media_view: &wgpu::TextureView,
        grown_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_vis_content"),
            layout: &self.bgl_vis_content,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(media_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(grown_view),
                },
            ],
        })
    }

    /// Encodes all visualizer + bloom + post-FX passes for a single source into `encoder`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_source(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        media_pool: &MediaTexturePool,
        growth: &Growth,
        source: &GpuSourceFrame,
        target: &mut SourceRenderTarget,
    ) {
        let (media_view, image_aspect) = media_pool.get_or_placeholder(source.media_key.as_deref());
        let eff_ca = source.post_fx.effective_ca();
        let eff_noise = source.post_fx.effective_noise();
        let use_bloom = source.post_fx.bloom > 0.0;
        let use_ca = eff_ca > 0.0;
        let use_grain = eff_noise > 0.0;
        let use_fused_grain = use_grain && !use_bloom && !use_ca;

        let mut raw_vis = source.visualizer.to_raw(
            target.width,
            target.height,
            image_aspect,
            source.post_fx.perf_cap_fx,
            if use_fused_grain { eff_noise } else { 0.0 },
        );
        // A pattern that remembers goes by the clock of its stored picture, as it can skip time.
        let grown = growth.picture(
            &source.source_key,
            source.visualizer.gen_type,
            source.visualizer.gen_file,
        );
        let grown_view = grown.map_or(media_view, |(view, _)| view);
        if let Some((_, secs)) = grown {
            raw_vis.gen_time = secs;
        }
        // Such a pattern gets its zoom in place of Complexity.
        if let Some(zoom) = growth.zoom(&source.source_key, source.visualizer.gen_type) {
            raw_vis.gen_params[0] = zoom;
        }
        let use_edge = raw_vis.effects[0] > 0.0;
        let use_shift = raw_vis.effects[3] > 0.0;

        queue.write_buffer(&target.vis_uniform, 0, bytemuck::bytes_of(&raw_vis));

        let saves_time = source.visualizer.gen_type.is_heavy() && !target.best_quality;

        // --- PASS 1: CONTENT ---
        let mut draw_content = |uniform: &wgpu::Buffer, view: &wgpu::TextureView| {
            let bg_content = self.content_bind_group(device, uniform, media_view, grown_view);
            encode_fullscreen_pass(
                encoder,
                "pass_vis_content",
                view,
                &self.vis_content_pipeline,
                &bg_content,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );
        };
        draw_content(&target.vis_uniform, &target.content_view);

        if use_shift {
            let full = [target.width, target.height];
            let scale = (HEAVY_SPLIT_PIXELS / (full[0] as f32 * full[1] as f32)).sqrt();
            let size = if saves_time && scale < 1.0 {
                full.map(|side| (side as f32 * scale).ceil() as u32)
            } else {
                full
            };
            if target.split.as_ref().is_none_or(|split| split.size != size) {
                target.split = Some(SplitTarget::new(device, size));
            }
            if let Some(split) = &target.split {
                let offset = raw_vis.effects[3] * 0.01;
                for (side, offset) in [(&split.red, -offset), (&split.blue, offset)] {
                    let raw = VisualizerUniformsRaw {
                        resolution: size.map(|side| side as f32),
                        split: offset,
                        ..raw_vis
                    };
                    queue.write_buffer(&side.uniform, 0, bytemuck::bytes_of(&raw));
                    draw_content(&side.uniform, &side.view);
                }
            }
        }
        if use_edge {
            let view = target.edges.get_or_insert_with(|| {
                let none = wgpu::TextureUsages::empty();
                let (w, h) = (target.width, target.height);
                create_rt_texture(device, "lumenlab_src_edges", w, h, EDGE_FORMAT, none).1
            });
            let bg_edges = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_vis_edges"),
                layout: &self.bgl_vis_edges,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: target.vis_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(media_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&target.content_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(grown_view),
                    },
                ],
            });
            // Wobble bends the picture so much that few neighbors of a pixel are in it.
            let wobbles = raw_vis.displacement[0] > 0.0;
            let exact = (self.vis_exact_edges_pipeline.get()).filter(|_| wobbles || !saves_time);
            encode_fullscreen_pass(
                encoder,
                "pass_vis_edges",
                view,
                exact.unwrap_or(&self.vis_edges_pipeline),
                &bg_edges,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );
        }
        // Without a wide color split or Edges these are not read.
        let edge_view = target.edges.as_ref().unwrap_or(&target.content_view);
        let [red_view, blue_view] = match &target.split {
            Some(split) if use_shift => [&split.red.view, &split.blue.view],
            _ => [&target.content_view; 2],
        };

        // --- PASS 2: GRADING & IN-VISUALIZER EFFECTS ---
        let bg_grade = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_vis_grade"),
            layout: &self.bgl_vis_grade,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: target.vis_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&target.content_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(red_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(blue_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(edge_view),
                },
            ],
        });
        encode_fullscreen_pass(
            encoder,
            "pass_vis_grade",
            &target.graded_view,
            &self.vis_grade_pipelines[&(use_edge, use_shift, use_fused_grain)],
            &bg_grade,
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            None,
        );

        target.output_slot = SourceOutputSlot::Graded;

        // --- OPTIONAL 12-PASS UNREAL BLOOM PYRAMID ---
        if use_bloom {
            let hp_u = PostFxUniformsRaw {
                inv_size: [1.0 / target.width as f32, 1.0 / target.height as f32],
                direction: [0.0, 0.0],
                threshold: BLOOM_THRESHOLD,
                smooth_width: BLOOM_SMOOTHING,
                radius: BLOOM_RADIUS,
                strength: source.post_fx.bloom * BLOOM_GAIN,
                ca_offset: [0.0, 0.0],
                grain_opacity: 0.0,
                time: source.visualizer.time,
                flags: 0,
                _pad0: 0,
                _pad1: 0,
                _pad2: 0,
            };
            queue.write_buffer(&target.bloom_hp_uniform, 0, bytemuck::bytes_of(&hp_u));

            // 1. High-pass
            let bg_hp = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_bloom_hp"),
                layout: &self.bgl_post_single,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: target.bloom_hp_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&target.graded_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                ],
            });
            encode_fullscreen_pass(
                encoder,
                "pass_bloom_highpass",
                &target.bloom_bright_view,
                &self.bloom_highpass_pipeline,
                &bg_hp,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );

            // 2..11. Progressive separable H + V Gaussian blur
            for i in 0..BLOOM_MIPS {
                let [mw, mh] = target.bloom_h[i].2;
                let inv = [1.0 / mw.max(1) as f32, 1.0 / mh.max(1) as f32];
                let h_u = PostFxUniformsRaw {
                    inv_size: inv,
                    direction: [1.0, 0.0],
                    ..hp_u
                };
                let v_u = PostFxUniformsRaw {
                    inv_size: inv,
                    direction: [0.0, 1.0],
                    ..hp_u
                };
                queue.write_buffer(&target.bloom_h_uniforms[i], 0, bytemuck::bytes_of(&h_u));
                queue.write_buffer(&target.bloom_v_uniforms[i], 0, bytemuck::bytes_of(&v_u));

                let input_view = if i == 0 {
                    &target.bloom_bright_view
                } else {
                    &target.bloom_v[i - 1].1
                };
                let bg_h = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bg_bloom_h"),
                    layout: &self.bgl_post_single,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: target.bloom_h_uniforms[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(input_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                        },
                    ],
                });
                encode_fullscreen_pass(
                    encoder,
                    "pass_bloom_h",
                    &target.bloom_h[i].1,
                    &self.bloom_blur_pipelines[i],
                    &bg_h,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    None,
                );

                let bg_v = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bg_bloom_v"),
                    layout: &self.bgl_post_single,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: target.bloom_v_uniforms[i].as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&target.bloom_h[i].1),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                        },
                    ],
                });
                encode_fullscreen_pass(
                    encoder,
                    "pass_bloom_v",
                    &target.bloom_v[i].1,
                    &self.bloom_blur_pipelines[i],
                    &bg_v,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    None,
                );
            }

            // 12. Composite all 5 bloom mips + add onto graded -> post_view
            queue.write_buffer(&target.bloom_comp_uniform, 0, bytemuck::bytes_of(&hp_u));
            let bg_comp = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_bloom_comp"),
                layout: &self.bgl_bloom_comp,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: target.bloom_comp_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&target.bloom_v[0].1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&target.bloom_v[1].1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&target.bloom_v[2].1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(&target.bloom_v[3].1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(&target.bloom_v[4].1),
                    },
                    wgpu::BindGroupEntry {
                        binding: 7,
                        resource: wgpu::BindingResource::TextureView(&target.graded_view),
                    },
                ],
            });
            encode_fullscreen_pass(
                encoder,
                "pass_bloom_composite",
                &target.post_view,
                &self.bloom_composite_pipeline,
                &bg_comp,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );
            target.output_slot = SourceOutputSlot::Post;
        }

        // --- OPTIONAL FINAL POST PASS (CA and/or non-fused Grain) ---
        if use_ca || (use_grain && !use_fused_grain) {
            let aspect = target.width as f32 / target.height.max(1) as f32;
            let ca_shift = eff_ca * 0.01;
            let mut flags = 0u32;
            if use_ca {
                flags |= 1;
            }
            if use_grain {
                flags |= 2;
            }
            let final_u = PostFxUniformsRaw {
                inv_size: [1.0 / target.width as f32, 1.0 / target.height as f32],
                direction: [0.0, 0.0],
                threshold: BLOOM_THRESHOLD,
                smooth_width: BLOOM_SMOOTHING,
                radius: BLOOM_RADIUS,
                strength: 0.0,
                ca_offset: [ca_shift, -ca_shift * aspect],
                grain_opacity: eff_noise,
                time: source.visualizer.time,
                flags,
                _pad0: 0,
                _pad1: 0,
                _pad2: 0,
            };
            queue.write_buffer(&target.final_post_uniform, 0, bytemuck::bytes_of(&final_u));
            let input_view = match target.output_slot {
                SourceOutputSlot::Post => &target.post_view,
                _ => &target.graded_view,
            };
            let bg_final = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_final_post"),
                layout: &self.bgl_post_single,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: target.final_post_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(input_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                    },
                ],
            });
            encode_fullscreen_pass(
                encoder,
                "pass_final_post",
                &target.final_view,
                &self.final_post_pipeline,
                &bg_final,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                None,
            );
            target.output_slot = SourceOutputSlot::Final;
        }
    }

    /// Composites all projection surfaces, test patterns, and blackout into `stage_target`.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_stage_composite(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        source_targets: &HashMap<String, SourceRenderTarget>,
        media_pool: &MediaTexturePool,
        surfaces: &[GpuSurfaceQuad],
        stage: &GpuStageConfig,
        stage_target: &mut StageRenderTarget,
    ) {
        stage_target.active_is_ping = true;

        // Clear active stage buffer to opaque black.
        {
            let _rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pass_stage_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &stage_target.ping_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }

        if let Some(scan) = stage.scan {
            let mut raw =
                CompositorUniformsRaw::from_homography(identity_3x3(), stage.viewport_size);
            raw.pattern_type = SCAN_PATTERN_TYPE;
            raw.mask_points[0] = match scan {
                GpuScanPattern::Black => [0.0; 4],
                GpuScanPattern::White => [1.0, 0.0, 0.0, 0.0],
                GpuScanPattern::Stripes {
                    rows,
                    cell_shift,
                    bit,
                    inverted,
                } => [
                    if rows { 3.0 } else { 2.0 },
                    cell_shift as f32,
                    bit as f32,
                    f32::from(u8::from(inverted)),
                ],
            };
            self.encode_pattern(
                device,
                queue,
                encoder,
                stage_target,
                &raw,
                &self.pattern_replace_pipeline,
            );
            return;
        }

        // Skip drawing surfaces if blackout or replace pattern hides them completely.
        let draw_surfaces = !stage.blackout && stage.pattern_mode != GpuPatternMode::Replace;
        if draw_surfaces && let Some(inv_homography) = stage.backdrop_inv_homography {
            let key = if stage.backdrop_shows_depth {
                SCAN_DEPTH_KEY
            } else {
                SCAN_BACKDROP_KEY
            };
            let raw = CompositorUniformsRaw::from_homography(inv_homography, stage.viewport_size);
            self.encode_scan_layer(
                device,
                queue,
                encoder,
                stage_target,
                media_pool,
                key,
                &raw,
                &self.surface_normal_pipeline,
            );
        }
        if draw_surfaces {
            stage_target.ensure_surface_uniform_count(device, surfaces.len());

            for (idx, surf) in surfaces.iter().enumerate() {
                let Some(src_rt) = source_targets.get(&surf.source_key) else {
                    continue;
                };

                // Compose total inverse homography: viewport UV -> stage UV -> surface UV
                let total_inv = mul_3x3(surf.inv_homography, stage.stage_inv_homography);
                let mut raw =
                    CompositorUniformsRaw::from_homography(total_inv, stage.viewport_size);
                raw.opacity = surf.opacity.clamp(0.0, 1.0);
                raw.set_mask_points(&surf.mask_points);
                raw.h_row0[3] = f32::from(u8::from(surf.mask_key.is_some()));
                raw.h_row1[3] = f32::from(u8::from(surf.highlight));
                let (mask_view, _) = media_pool.get_or_placeholder(surf.mask_key.as_deref());

                queue.write_buffer(
                    &stage_target.surface_uniforms[idx],
                    0,
                    bytemuck::bytes_of(&raw),
                );

                if surf.blend_mode == GpuBlendMode::Multiply {
                    let (dst_read_view, dst_write_view) = if stage_target.active_is_ping {
                        (&stage_target.ping_view, &stage_target.pong_view)
                    } else {
                        (&stage_target.pong_view, &stage_target.ping_view)
                    };
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("bg_surface_multiply"),
                        layout: &self.bgl_comp_multiply,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: stage_target.surface_uniforms[idx].as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(src_rt.output_view()),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(dst_read_view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(mask_view),
                            },
                        ],
                    });
                    encode_fullscreen_pass(
                        encoder,
                        "pass_surface_multiply",
                        dst_write_view,
                        &self.surface_multiply_pipeline,
                        &bg,
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        None,
                    );
                    stage_target.active_is_ping = !stage_target.active_is_ping;
                } else {
                    let target_view = if stage_target.active_is_ping {
                        &stage_target.ping_view
                    } else {
                        &stage_target.pong_view
                    };
                    let pipeline = match surf.blend_mode {
                        GpuBlendMode::Normal => &self.surface_normal_pipeline,
                        GpuBlendMode::Screen => &self.surface_screen_pipeline,
                        GpuBlendMode::Add => &self.surface_add_pipeline,
                        GpuBlendMode::Multiply => unreachable!(),
                    };
                    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("bg_surface_blend"),
                        layout: &self.bgl_comp_surface,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: stage_target.surface_uniforms[idx].as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(src_rt.output_view()),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(mask_view),
                            },
                        ],
                    });
                    encode_fullscreen_pass(
                        encoder,
                        "pass_surface_blend",
                        target_view,
                        pipeline,
                        &bg,
                        wgpu::LoadOp::Load,
                        None,
                    );
                }
            }
        }

        if draw_surfaces && let Some(position) = stage.depth_sweep {
            let mut raw =
                CompositorUniformsRaw::from_homography(identity_3x3(), stage.viewport_size);
            raw.mask_points[0] = [position, 0.0, 0.0, 0.0];
            self.encode_scan_layer(
                device,
                queue,
                encoder,
                stage_target,
                media_pool,
                SCAN_DEPTH_KEY,
                &raw,
                &self.depth_sweep_pipeline,
            );
        }

        // Calibration test patterns & blackout overlay (warped by stage_inv_homography).
        if stage.blackout || stage.pattern_mode != GpuPatternMode::Off {
            let mut pat_raw = CompositorUniformsRaw::from_homography(
                stage.stage_inv_homography,
                stage.viewport_size,
            );
            pat_raw.blackout = u32::from(stage.blackout);
            pat_raw.pattern_mode = stage.pattern_mode as u32;
            pat_raw.pattern_type = stage.pattern_type as u32;
            let pipe = if stage.blackout || stage.pattern_mode == GpuPatternMode::Replace {
                &self.pattern_replace_pipeline
            } else {
                &self.pattern_overlay_pipeline
            };
            self.encode_pattern(device, queue, encoder, stage_target, &pat_raw, pipe);
        }
    }

    /// Draws one of the scan's pictures over the stage. A stage uses at most one of them.
    #[allow(clippy::too_many_arguments)]
    fn encode_scan_layer(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        stage_target: &StageRenderTarget,
        media_pool: &MediaTexturePool,
        key: &str,
        raw: &CompositorUniformsRaw,
        pipeline: &wgpu::RenderPipeline,
    ) {
        if !media_pool.contains(key) {
            return;
        }
        queue.write_buffer(&stage_target.scan_layer_uniform, 0, bytemuck::bytes_of(raw));
        let (view, _) = media_pool.get_or_placeholder(Some(key));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_scan_layer"),
            layout: &self.bgl_comp_surface,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: stage_target.scan_layer_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(view),
                },
            ],
        });
        encode_fullscreen_pass(
            encoder,
            "pass_scan_layer",
            stage_target.active_view(),
            pipeline,
            &bind_group,
            wgpu::LoadOp::Load,
            None,
        );
    }

    fn encode_pattern(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        stage_target: &StageRenderTarget,
        raw: &CompositorUniformsRaw,
        pipeline: &wgpu::RenderPipeline,
    ) {
        queue.write_buffer(&stage_target.pattern_uniform, 0, bytemuck::bytes_of(raw));
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_pattern"),
            layout: &self.bgl_comp_pattern,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: stage_target.pattern_uniform.as_entire_binding(),
            }],
        });
        encode_fullscreen_pass(
            encoder,
            "pass_pattern",
            stage_target.active_view(),
            pipeline,
            &bind_group,
            wgpu::LoadOp::Load,
            None,
        );
    }

    /// Blits the composited stage texture into a presentation swapchain texture view.
    pub fn encode_blit_to_surface(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        stage_target: &StageRenderTarget,
        surface_view: &wgpu::TextureView,
        surface_format: wgpu::TextureFormat,
    ) {
        let mut blit_raw = CompositorUniformsRaw::from_homography(
            identity_3x3(),
            [stage_target.width, stage_target.height],
        );
        // Shader output is already display-sRGB (matching Three `outputColorTransform = false`).
        // If a surface requires an sRGB swapchain format, linearize in shader so hardware
        // sRGB encoding produces the exact intended display value.
        blit_raw.linearize_srgb = u32::from(matches!(
            surface_format,
            wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
        ));
        queue.write_buffer(&stage_target.blit_uniform, 0, bytemuck::bytes_of(&blit_raw));

        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bg_blit"),
            layout: &self.bgl_comp_surface,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: stage_target.blit_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(stage_target.active_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.linear_sampler),
                },
                // The layout is shared with surfaces. A blit has no mask, so this is not read.
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(stage_target.active_view()),
                },
            ],
        });
        let pipe = self.get_blit_pipeline(device, surface_format);
        encode_fullscreen_pass(
            encoder,
            "pass_blit_to_surface",
            surface_view,
            pipe,
            &bg,
            wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            // The window shows only this part of the buffer.
            Some([stage_target.width, stage_target.height]),
        );
    }
}

fn encode_fullscreen_pass(
    encoder: &mut wgpu::CommandEncoder,
    label: &str,
    target: &wgpu::TextureView,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    load: wgpu::LoadOp<wgpu::Color>,
    part: Option<[u32; 2]>,
) {
    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    rpass.set_pipeline(pipeline);
    rpass.set_bind_group(0, bind_group, &[]);
    if let Some([w, h]) = part {
        rpass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
    }
    rpass.draw(0..3, 0..1);
}
