//! `wgpu` rendering pipeline, WGSL visualizer shaders, post-processing bloom/CA/grain,
//! projection mapping compositor, 4K PNG export, and triple-buffered capture tap for Lumen Lab.

mod bark;
pub mod check_file;
pub mod context;
pub mod export;
mod filament;
mod filament_threads;
mod file_pattern;
pub mod flashes;
pub mod growth;
mod hits;
mod ink;
mod light_toys;
mod lightshow;
pub mod pipeline;
mod poi;
pub mod still;
pub mod types;
mod whip;

pub use check_file::{FileReport, check_file_pattern};
pub use context::GpuEngine;
pub use export::{FrameCaptureTap, compute_export_dimensions};
pub use file_pattern::{PATTERN_FILE_MEMORY_WGSL, PATTERN_FILE_WGSL};
pub use pipeline::{
    BLOOM_GAIN, BLOOM_MIPS, BLOOM_RADIUS, BLOOM_SMOOTHING, BLOOM_THRESHOLD, MediaTexturePool,
};
pub use still::{STILL_KEY, STILL_SIZE};
pub use types::{
    CapturedFrame, GpuBackendPreference, GpuBlendMode, GpuCanvasShape, GpuError, GpuGeneratorType,
    GpuPatternMemory, GpuPatternMode, GpuPatternType, GpuPostFxParams, GpuScanPattern,
    GpuSourceFrame, GpuStageConfig, GpuSurfaceQuad, GpuSymmetryType, GpuTilingType,
    GpuVisualizerParams, GpuWarpType, MAX_SURFACE_MASK_POINTS, PresentStatus, SCAN_BACKDROP_KEY,
    SCAN_DEPTH_KEY, identity_3x3, mul_3x3, solve_inv_homography_unit_quad,
};
