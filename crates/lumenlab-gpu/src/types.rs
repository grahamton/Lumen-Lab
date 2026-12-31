//! Public POD and configuration types for `lumenlab-gpu`.
//!
//! Kept completely independent of `lumenlab-core` so GPU pipelines can be built,
//! tested, and reused cleanly across desktop and headless targets.

use bytemuck::{Pod, Zeroable};
use thiserror::Error;

/// Maximum number of polygon mask vertices supported per projection surface.
pub const MAX_SURFACE_MASK_POINTS: usize = 64;

/// Errors returned by `lumenlab-gpu` operations.
#[derive(Debug, Error)]
pub enum GpuError {
    #[error("No compatible GPU adapter found for backend preference {0:?}")]
    NoAdapter(GpuBackendPreference),

    #[error("Failed to request GPU device: {0}")]
    DeviceRequest(#[from] wgpu::RequestDeviceError),

    #[error("Failed to create GPU surface: {0}")]
    CreateSurface(#[from] wgpu::CreateSurfaceError),

    #[error("Surface '{0}' is not supported by the active GPU adapter")]
    UnsupportedSurface(String),

    #[error("Named output surface '{0}' not found")]
    OutputNotFound(String),

    #[error("Invalid dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },

    #[error("Invalid media RGBA8 buffer length: expected {expected} bytes, got {actual}")]
    InvalidMediaBuffer { expected: usize, actual: usize },

    #[error("GPU buffer readback failed: {0}")]
    Readback(String),

    #[error("PNG encoding failed: {0}")]
    PngEncode(String),
}

/// Optional graphics backend override (maps to `--force-dx12`, `--force-vulkan`, `--force-gl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GpuBackendPreference {
    #[default]
    Auto,
    Dx12,
    Vulkan,
    Gl,
    Metal,
}

impl GpuBackendPreference {
    /// Converts preference into a `wgpu::Backends` bitmask.
    pub fn to_wgpu_backends(self) -> wgpu::Backends {
        match self {
            Self::Auto => wgpu::Backends::PRIMARY | wgpu::Backends::GL,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Vulkan => wgpu::Backends::VULKAN,
            Self::Gl => wgpu::Backends::GL,
            Self::Metal => wgpu::Backends::METAL,
        }
    }
}

/// Procedural generator mode matching `GEN_MAP` in `CanvasGL.jsx` / `visualizerNode.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u32)]
pub enum GpuGeneratorType {
    #[default]
    None = 0,
    Fibonacci = 1,
    Voronoi = 2,
    Grid = 3,
    Liquid = 4,
    Plasma = 5,
    Fractal = 6,
    Gates = 7,
    LightShow = 8,
    Ferrofluid = 9,
    FerroInk = 10,
    Filament = 11,
    IceDye = 12,
    Bark = 13,
    Poi = 14,
    Whip = 15,
    /// One from a file. Which one is in `gen_file`.
    File = 16,
}

/// The memory of a pattern from a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GpuPatternMemory {
    /// How many cells it is high.
    pub cells: u32,
    /// Steps in a second of the pattern clock.
    pub steps: u32,
    /// Steps before it is shown.
    pub settle: u32,
}

impl GpuPatternMemory {
    pub(crate) fn size(self) -> [u32; 2] {
        [(self.cells * 16).div_ceil(9), self.cells]
    }
}

impl GpuGeneratorType {
    /// Whether one picture takes so long at 4K that a wide color split and Edges have to save time.
    pub(crate) const fn is_heavy(self) -> bool {
        matches!(self, Self::Fractal)
    }
}

/// Symmetry fold mode matching `SYM_TYPE_MAP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuSymmetryType {
    #[default]
    Radial = 0,
    MirrorX = 1,
    MirrorY = 2,
}

/// Coordinate warp mode matching `WARP_MAP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuWarpType {
    #[default]
    None = 0,
    Polar = 1,
    LogPolar = 2,
}

/// Wallpaper tiling mode matching `TILE_MAP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuTilingType {
    #[default]
    None = 0,
    P1 = 1,
    P2 = 2,
    P4m = 3,
}

/// Output frame crop shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuCanvasShape {
    #[default]
    Rectangle = 0,
    Circle = 1,
}

/// Per-surface compositing blend mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum GpuBlendMode {
    Normal,
    #[default]
    Screen,
    Add,
    Multiply,
}

/// Calibration / alignment test pattern display mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuPatternMode {
    #[default]
    Off = 0,
    Overlay = 1,
    Replace = 2,
}

/// Calibration / alignment test pattern visual style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum GpuPatternType {
    #[default]
    Grid = 0,
    Crosshair = 1,
    Checker = 2,
}

/// Result of presenting a frame to a window surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentStatus {
    Presented,
    Suboptimal,
    Reconfigured,
    Skipped,
}

/// All parameters driving the two-pass visualizer shader (all 23 uniforms).
///
/// Audio reactivity should be folded into `scale`, `rotation`,
/// and `solarize` on the CPU before submission, matching `CanvasGL.jsx`:
/// - `scale = transforms.scale + bass * r_bass * 0.2`
/// - `rotation = transforms.rotation + mid * r_mid * 0.01`
/// - `solarize = effects.solarize + high * r_high * 50.0`
#[derive(Debug, Clone, PartialEq)]
pub struct GpuVisualizerParams {
    pub shape: GpuCanvasShape,
    pub time: f32,
    pub gen_time: f32,
    /// How far the pattern has moved where a setting sets the pace: that setting, added up over
    /// `gen_time`.
    pub gen_travel: f32,

    // Transforms (reactive scale & rotation already applied)
    pub translate_x: f32,
    pub translate_y: f32,
    pub scale: f32,
    pub rotation: f32,

    // Symmetry
    pub sym_enabled: bool,
    pub sym_slices: f32,
    pub sym_type: GpuSymmetryType,
    /// Where the mirror line is.
    pub sym_offset: f32,
    /// How far the pattern has slid under the mirror line, the same on both halves.
    pub sym_slide: f32,

    // Warp & displacement
    pub warp_type: GpuWarpType,
    pub displacement_amp: f32,
    pub displacement_freq: f32,

    // Tiling
    pub tiling_type: GpuTilingType,
    pub tiling_scale: f32,
    pub tiling_overlap: f32,

    // Color grading
    pub posterize: f32,
    pub hue: f32,
    pub sat: f32,
    pub light: f32,

    // In-visualizer effects (0..100 scale, reactive solarize already applied)
    pub edge_detect: f32,
    pub invert: f32,
    pub solarize: f32,
    pub rgb_shift: f32,
    /// `true` = 8-tap Sobel, `false` = 4-tap Laplacian (`perfCapFx`).
    pub high_quality_edge: bool,

    // Procedural generator
    pub gen_type: GpuGeneratorType,
    pub gen_param1: f32,
    pub gen_param2: f32,
    pub gen_param3: f32,
    /// Seconds of the pattern in each second of the room, for limits that protect people.
    pub gen_pace: f32,
    /// Grain on the pattern, `0.0..=100.0`. Only Gates and Ice Dye have it.
    pub gen_texture: f32,

    /// How strongly the kick, bass, mids and highs hit now, `0.0..=1.0`.
    pub music: [f32; 4],

    /// Where a hand pulls on the pattern, from the top left corner of this picture, `0.0..=1.0`.
    /// Only patterns that remember their last frame follow it.
    pub pointer: Option<[f32; 2]>,
    /// The controls that only this pattern has, 0 to 100. For Ferrofluid: Spikes, Center and Shine.
    pub gen_own: [f32; 4],
    /// Which file a pattern of the kind `File` comes from, and the faders that the file has, 0 to 100.
    pub gen_file: u64,
    pub gen_faders: [f32; 16],
}

impl Default for GpuVisualizerParams {
    fn default() -> Self {
        Self {
            shape: GpuCanvasShape::Rectangle,
            time: 0.0,
            gen_time: 0.0,
            gen_travel: 0.0,
            translate_x: 0.0,
            translate_y: 0.0,
            scale: 1.0,
            rotation: 0.0,
            sym_enabled: false,
            sym_slices: 6.0,
            sym_type: GpuSymmetryType::Radial,
            sym_offset: 0.0,
            sym_slide: 0.0,
            warp_type: GpuWarpType::None,
            displacement_amp: 0.0,
            displacement_freq: 10.0,
            tiling_type: GpuTilingType::None,
            tiling_scale: 1.0,
            tiling_overlap: 0.0,
            posterize: 256.0,
            hue: 0.0,
            sat: 1.0,
            light: 1.0,
            edge_detect: 0.0,
            invert: 0.0,
            solarize: 0.0,
            rgb_shift: 0.0,
            high_quality_edge: true,
            gen_type: GpuGeneratorType::None,
            gen_param1: 50.0,
            gen_param2: 50.0,
            gen_param3: 50.0,
            gen_pace: 1.0,
            gen_texture: 0.0,
            music: [0.0; 4],
            pointer: None,
            gen_own: [50.0; 4],
            gen_file: 0,
            gen_faders: [50.0; 16],
        }
    }
}

/// Post-processing parameters matching `effectsPipeline.js`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GpuPostFxParams {
    pub bloom: f32,
    pub chromatic_aberration: f32,
    pub noise: f32,
    pub perf_cap_fx: bool,
}

impl GpuPostFxParams {
    /// Returns effective chromatic aberration after optional `perf_cap_fx` clamp.
    pub fn effective_ca(&self) -> f32 {
        if self.perf_cap_fx {
            self.chromatic_aberration.min(0.5)
        } else {
            self.chromatic_aberration
        }
    }

    /// Returns effective film grain opacity after optional `perf_cap_fx` clamp.
    pub fn effective_noise(&self) -> f32 {
        if self.perf_cap_fx {
            self.noise.min(0.5)
        } else {
            self.noise
        }
    }
}

/// One deduplicated visual source rendered once per frame into an offscreen target.
#[derive(Debug, Clone)]
pub struct GpuSourceFrame {
    pub source_key: String,
    pub visualizer: GpuVisualizerParams,
    pub post_fx: GpuPostFxParams,
    /// Optional key in `MediaTexturePool` when `gen_type == GpuGeneratorType::None`.
    pub media_key: Option<String>,
}

/// One projection-mapped quad surface composited onto the stage.
///
/// Coordinate conventions:
/// - `points`: 4 target corners `[TL, TR, BR, BL]` normalized `[0, 1]^2` within the stage `output_rect`.
/// - `mask_points`: arbitrary simple polygon (`N >= 3`, up to 64 vertices) in surface-local `[0, 1]^2`.
/// - `inv_homography`: row-major 3x3 matrix mapping normalized stage UV `[0, 1]^2` -> surface-local `[0, 1]^2`.
#[derive(Debug, Clone)]
pub struct GpuSurfaceQuad {
    pub source_key: String,
    pub opacity: f32,
    pub blend_mode: GpuBlendMode,
    pub points: [[f32; 2]; 4],
    pub mask_points: Vec<[f32; 2]>,
    pub inv_homography: [[f32; 3]; 3],
    /// Media pool key of a picture covering the surface: lit where it is white. Nothing is lit
    /// until that picture is loaded.
    pub mask_key: Option<String>,
    /// Shows where the surface is lit in one flat color, for editing.
    pub highlight: bool,
}

impl GpuSurfaceQuad {
    /// Constructs a full-stage unwarped quad backed by `source_key`.
    pub fn full_stage(source_key: impl Into<String>) -> Self {
        Self {
            source_key: source_key.into(),
            opacity: 1.0,
            blend_mode: GpuBlendMode::Normal,
            points: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            mask_points: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            inv_homography: identity_3x3(),
            mask_key: None,
            highlight: false,
        }
    }
}

/// Media pool key of the scanned scene picture shown behind the shapes.
pub const SCAN_BACKDROP_KEY: &str = "__scan_backdrop__";

/// Media pool key of the scanned scene's depth: black far, white near, transparent unknown.
/// Covers the whole projector output.
pub const SCAN_DEPTH_KEY: &str = "__scan_depth__";

/// One structured-light image. Drawn in raw output pixels, ignoring every warp, because the
/// scan has to learn the projector itself and not the user's line-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuScanPattern {
    White,
    Black,
    Stripes {
        rows: bool,
        cell_shift: u32,
        bit: u32,
        inverted: bool,
    },
}

/// Global stage framing, keystone homography, blackout, and test-pattern settings.
///
/// Coordinate convention:
/// - `viewport_size`: `[width, height]` of the output viewport in physical pixels.
/// - `output_rect`: `[left, top, width, height]` of the centered aspect-fitted stage in physical pixels.
/// - `stage_inv_homography`: row-major 3x3 matrix mapping **normalized viewport UV** `[0, 1]^2`
///   to **normalized stage UV** `[0, 1]^2`. For an unwarped viewport-filling stage, pass `identity_3x3()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuStageConfig {
    pub viewport_size: [u32; 2],
    pub output_rect: [f32; 4],
    pub stage_inv_homography: [[f32; 3]; 3],
    pub blackout: bool,
    pub pattern_mode: GpuPatternMode,
    pub pattern_type: GpuPatternType,
    /// Replaces everything else on this output while a scan runs.
    pub scan: Option<GpuScanPattern>,
    /// Maps viewport UV to [`SCAN_BACKDROP_KEY`] UV. Draws that picture under the surfaces.
    pub backdrop_inv_homography: Option<[[f32; 3]; 3]>,
    /// Shows [`SCAN_DEPTH_KEY`] as the backdrop instead.
    pub backdrop_shows_depth: bool,
    /// Lights only what is about this near, from 0 (far) to 1 (near). Projector output only.
    pub depth_sweep: Option<f32>,
}

impl GpuStageConfig {
    /// Full-viewport identity stage with blackout off and patterns off.
    pub fn full_viewport(width: u32, height: u32) -> Self {
        Self {
            viewport_size: [width, height],
            output_rect: [0.0, 0.0, width as f32, height as f32],
            stage_inv_homography: identity_3x3(),
            blackout: false,
            pattern_mode: GpuPatternMode::Off,
            pattern_type: GpuPatternType::Grid,
            scan: None,
            backdrop_inv_homography: None,
            backdrop_shows_depth: false,
            depth_sweep: None,
        }
    }

    /// Builds an unwarped `stage_inv_homography` that maps viewport UV `[0,1]^2`
    /// to `output_rect` (`[left, top, width, height]`) in `[0,1]^2` stage UV.
    pub fn unwarped_rect_inv_homography(
        viewport_size: [u32; 2],
        output_rect: [f32; 4],
    ) -> [[f32; 3]; 3] {
        let vw = (viewport_size[0].max(1)) as f32;
        let vh = (viewport_size[1].max(1)) as f32;
        let left = output_rect[0];
        let top = output_rect[1];
        let rw = output_rect[2].max(1.0);
        let rh = output_rect[3].max(1.0);
        [
            [vw / rw, 0.0, -left / rw],
            [0.0, vh / rh, -top / rh],
            [0.0, 0.0, 1.0],
        ]
    }
}

/// Captured RGBA8 frame from `FrameCaptureTap`.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

/// 16-byte aligned uniform block matching `VisualizerUniforms` in `visualizer.wgsl` (208 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct VisualizerUniformsRaw {
    pub resolution: [f32; 2],
    pub aspect: f32,
    pub image_aspect: f32,

    pub time: f32,
    pub gen_time: f32,
    pub shape: u32,
    pub sym_enabled: u32,

    pub transforms: [f32; 4],

    pub sym_slices: f32,
    pub sym_type: u32,
    pub sym_offset: f32,
    pub warp_type: u32,

    pub displacement: [f32; 2],
    pub tiling_type: u32,
    pub tiling_scale: f32,

    pub tiling_overlap: f32,
    pub posterize: f32,
    pub edge_quality: u32,
    pub gen_type: u32,

    pub color_hsl: [f32; 3],
    pub grain_opacity: f32,

    pub effects: [f32; 4],

    pub gen_params: [f32; 3],
    pub gen_travel: f32,

    pub music: [f32; 4],

    pub split: f32,
    pub gen_texture: f32,
    pub sym_slide: f32,
    pub _pad: f32,

    pub pointer: [f32; 4],
    pub gen_own: [f32; 4],
}

impl GpuVisualizerParams {
    pub(crate) fn to_raw(
        &self,
        width: u32,
        height: u32,
        image_aspect: f32,
        perf_cap_fx: bool,
        fused_grain_opacity: f32,
    ) -> VisualizerUniformsRaw {
        let w = (width.max(1)) as f32;
        let h = (height.max(1)) as f32;
        let capped_edge = if perf_cap_fx {
            self.edge_detect.min(30.0)
        } else {
            self.edge_detect
        };
        let high_quality = !perf_cap_fx && self.high_quality_edge;

        VisualizerUniformsRaw {
            resolution: [w, h],
            aspect: w / h,
            image_aspect: if image_aspect > 0.0 {
                image_aspect
            } else {
                1.0
            },
            time: self.time,
            gen_time: self.gen_time,
            shape: self.shape as u32,
            sym_enabled: u32::from(self.sym_enabled),
            transforms: [
                self.translate_x,
                self.translate_y,
                if self.scale.abs() < 1e-6 {
                    1e-6
                } else {
                    self.scale
                },
                self.rotation,
            ],
            sym_slices: self.sym_slices.max(1.0),
            sym_type: self.sym_type as u32,
            sym_offset: self.sym_offset,
            warp_type: self.warp_type as u32,
            displacement: [self.displacement_amp, self.displacement_freq],
            tiling_type: self.tiling_type as u32,
            tiling_scale: self.tiling_scale,
            tiling_overlap: self.tiling_overlap,
            posterize: self.posterize,
            edge_quality: u32::from(high_quality),
            gen_type: self.gen_type as u32,
            color_hsl: [self.hue, self.sat, self.light],
            grain_opacity: fused_grain_opacity,
            effects: [capped_edge, self.invert, self.solarize, self.rgb_shift],
            gen_params: [self.gen_param1, self.gen_param2, self.gen_param3],
            gen_travel: self.gen_travel,
            music: self.music,
            split: 0.0,
            gen_texture: self.gen_texture,
            sym_slide: self.sym_slide,
            _pad: 0.0,
            pointer: [0.0; 4],
            gen_own: self.gen_own,
        }
    }
}

/// 16-byte aligned uniform block for `bloom_post.wgsl` (64 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct PostFxUniformsRaw {
    pub inv_size: [f32; 2],
    pub direction: [f32; 2],

    pub threshold: f32,
    pub smooth_width: f32,
    pub radius: f32,
    pub strength: f32,

    pub ca_offset: [f32; 2],
    pub grain_opacity: f32,
    pub time: f32,

    pub flags: u32,
    pub _pad0: u32,
    pub _pad1: u32,
    pub _pad2: u32,
}

/// 16-byte aligned uniform block for `compositor.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct CompositorUniformsRaw {
    pub h_row0: [f32; 4],
    pub h_row1: [f32; 4],
    pub h_row2: [f32; 4],

    pub opacity: f32,
    pub mask_count: u32,
    pub pattern_type: u32,
    pub pattern_mode: u32,

    pub viewport_size: [f32; 2],
    pub blackout: u32,
    pub linearize_srgb: u32,

    /// Packs 2 vertices `(p0.x, p0.y, p1.x, p1.y)` per `vec4` = 64 vertices max.
    pub mask_points: [[f32; 4]; MAX_SURFACE_MASK_POINTS / 2],
}

impl CompositorUniformsRaw {
    pub(crate) fn from_homography(inv_h: [[f32; 3]; 3], viewport_size: [u32; 2]) -> Self {
        Self {
            h_row0: [inv_h[0][0], inv_h[0][1], inv_h[0][2], 0.0],
            h_row1: [inv_h[1][0], inv_h[1][1], inv_h[1][2], 0.0],
            h_row2: [inv_h[2][0], inv_h[2][1], inv_h[2][2], 0.0],
            opacity: 1.0,
            mask_count: 0,
            pattern_type: 0,
            pattern_mode: 0,
            viewport_size: [
                viewport_size[0].max(1) as f32,
                viewport_size[1].max(1) as f32,
            ],
            blackout: 0,
            linearize_srgb: 0,
            mask_points: [[0.0; 4]; MAX_SURFACE_MASK_POINTS / 2],
        }
    }

    pub(crate) fn set_mask_points(&mut self, points: &[[f32; 2]]) {
        let count = points.len().min(MAX_SURFACE_MASK_POINTS);
        self.mask_count = count as u32;
        for (i, pt) in points.iter().take(count).enumerate() {
            let slot = i / 2;
            if i % 2 == 0 {
                self.mask_points[slot][0] = pt[0];
                self.mask_points[slot][1] = pt[1];
            } else {
                self.mask_points[slot][2] = pt[0];
                self.mask_points[slot][3] = pt[1];
            }
        }
    }
}

/// Returns the 3x3 identity matrix.
pub const fn identity_3x3() -> [[f32; 3]; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
}

/// Multiplies two row-major 3x3 matrices `a * b`.
pub fn mul_3x3(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0f32; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

/// Solves a 3x3 row-major projective homography mapping `target_corners` (`[TL, TR, BR, BL]` in
/// destination normalized space) back to the unit square `[(0,0), (1,0), (1,1), (0,1)]` in source
/// normalized space.
///
/// Uses `f64` 8x8 Gaussian elimination with partial pivoting (falling back to identity if singular).
pub fn solve_inv_homography_unit_quad(target_corners: [[f32; 2]; 4]) -> [[f32; 3]; 3] {
    let unit = [[0.0f64, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let mut aug = [[0.0f64; 9]; 8];

    for i in 0..4 {
        let x = f64::from(target_corners[i][0]);
        let y = f64::from(target_corners[i][1]);
        let u = unit[i][0];
        let v = unit[i][1];

        let r0 = i * 2;
        aug[r0] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
        let r1 = r0 + 1;
        aug[r1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
    }

    for col in 0..8 {
        let mut pivot_row = col;
        for row in (col + 1)..8 {
            if aug[row][col].abs() > aug[pivot_row][col].abs() {
                pivot_row = row;
            }
        }
        if aug[pivot_row][col].abs() < 1e-10 {
            return identity_3x3();
        }
        if pivot_row != col {
            aug.swap(col, pivot_row);
        }
        let pivot = aug[col][col];
        for cell in aug[col].iter_mut().skip(col) {
            *cell /= pivot;
        }
        for row in 0..8 {
            if row == col {
                continue;
            }
            let factor = aug[row][col];
            if factor.abs() < 1e-12 {
                continue;
            }
            for c in col..9 {
                aug[row][c] -= factor * aug[col][c];
            }
        }
    }

    let h = [
        aug[0][8] as f32,
        aug[1][8] as f32,
        aug[2][8] as f32,
        aug[3][8] as f32,
        aug[4][8] as f32,
        aug[5][8] as f32,
        aug[6][8] as f32,
        aug[7][8] as f32,
    ];

    [[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1.0]]
}
