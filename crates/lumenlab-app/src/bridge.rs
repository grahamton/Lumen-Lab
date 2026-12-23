//! Bridges `lumenlab_core::AppState` + `lumenlab_io::AudioMeters` into `lumenlab_gpu`
//! per-frame render descriptions (`GpuSourceFrame`, `GpuSurfaceQuad`, `GpuStageConfig`).

use lumenlab_core::{
    AppState, AudioState, BlendMode, CanvasShape, GeneratorType, PatternMode, PatternType, Point2D,
    ProjectionSourceContext, ProjectionSurface, ScanAxis, ScanPlan, ScanStep, SceneStateSnapshot,
    SurfacePulse, SymmetryType, TilingType, WarpType, builtin_presets,
    collect_projection_source_definitions, compute_homography, evaluate_flux_drift,
    get_output_rect, get_projection_source_key, has_valid_projection_surface_source,
    homography_to_f32, invert_3x3, mul_3x3,
};
use lumenlab_gpu::{
    GpuBlendMode, GpuCanvasShape, GpuGeneratorType, GpuPatternMode, GpuPatternType,
    GpuPostFxParams, GpuScanPattern, GpuSourceFrame, GpuStageConfig, GpuSurfaceQuad,
    GpuSymmetryType, GpuTilingType, GpuVisualizerParams, GpuWarpType,
    solve_inv_homography_unit_quad,
};
use lumenlab_io::AudioMeters;

use crate::clocks::{GeneratorClocks, PatternClock};
use crate::pulse::PulseTracker;

/// Complete GPU submission data for a single frame (preview + optional projector output).
#[derive(Debug, Clone)]
pub struct FrameBuildOutput {
    pub sources: Vec<GpuSourceFrame>,
    pub source_size: [u32; 2],
    pub preview_surfaces: Vec<GpuSurfaceQuad>,
    pub preview_stage: GpuStageConfig,
    pub projector_surfaces: Vec<GpuSurfaceQuad>,
    pub projector_stage: GpuStageConfig,
}

/// Builds deduplicated GPU sources, surface quads, and stage configs for both preview and
/// projector windows from the current `AppState` and audio meters.
pub fn build_frame(
    state: &AppState,
    meters: AudioMeters,
    pulse: &PulseTracker,
    time_sec: f32,
    gen_clocks: &GeneratorClocks,
    preview_viewport: [u32; 2],
    projector_viewport: Option<[u32; 2]>,
) -> FrameBuildOutput {
    let preview_vp = [preview_viewport[0].max(1), preview_viewport[1].max(1)];
    let projector_vp = projector_viewport
        .map(|vp| [vp[0].max(1), vp[1].max(1)])
        .unwrap_or(preview_vp);

    let source_size = source_size(state, preview_vp, projector_vp);

    let ctx = ProjectionSourceContext {
        live_state: Some(state.live_scene_snapshot()),
        media_library: &state.media_library,
        scenes: &state.scenes,
        user_presets: &state.user_presets,
        builtin_presets: builtin_presets(),
        active_scene_id: state.active_authored_scene_id(),
        active_scene_draft_state: state.active_authored_scene_draft_state(),
    };

    let mut effective_live = state.effective_authored_scene_state();
    gen_clocks.live_glide().apply(&mut effective_live);
    let mut sources = Vec::new();
    sources.push(build_source_frame(
        "live".to_string(),
        &effective_live,
        state,
        meters,
        time_sec,
        gen_clocks.live,
    ));

    if state.projection.enabled {
        // Once shapes pulse with the music, their looks hold still so they stay on their objects.
        let meters = if state
            .projection
            .surfaces
            .iter()
            .any(|s| s.pulse != SurfacePulse::Off)
        {
            AudioMeters::ZERO
        } else {
            meters
        };
        let extra_defs = collect_projection_source_definitions(&state.projection.surfaces, &ctx);
        for def in extra_defs {
            if let Some(mut override_state) = def.state_override {
                if let Some(glide) = gen_clocks.glide(&def.key) {
                    glide.apply(&mut override_state);
                }
                let gen_clock = gen_clocks.get(&def.key);
                sources.push(build_source_frame(
                    def.key,
                    &override_state,
                    state,
                    meters,
                    time_sec,
                    gen_clock,
                ));
            }
        }
    }

    let surfaces = build_surface_quads(state, &ctx, pulse);

    // Main preview shows unwarped stage while editing surfaces so polygon/corner handles align
    // with the unwarped output_rect; projector window always applies global keystone warp.
    let preview_stage = build_stage_config(
        state,
        preview_vp,
        state.projection.enabled && !state.projection.editing_surfaces,
    );
    let projector_stage = build_stage_config(state, projector_vp, state.projection.enabled);

    FrameBuildOutput {
        sources,
        source_size,
        preview_surfaces: surfaces.clone(),
        preview_stage,
        projector_surfaces: surfaces,
        projector_stage,
    }
}

/// Size to draw the looks at: the shape of the canvas, which they are stretched to, and enough
/// pixels for both outputs.
fn source_size(state: &AppState, preview: [u32; 2], projector: [u32; 2]) -> [u32; 2] {
    let canvas = &state.canvas;
    let [preview, projector] = [preview, projector].map(|[w, h]| {
        let (cw, ch) = (f64::from(canvas.width), f64::from(canvas.height));
        get_output_rect(f64::from(w), f64::from(h), cw, ch, &canvas.aspect)
    });
    // A free canvas has the shape of each output. The projector's counts.
    let (w, h) = (projector.width.max(1.0), projector.height.max(1.0));
    let mut scale = (preview.width / w).max(preview.height / h).max(1.0);
    if state.ui.low_res_preview {
        scale *= 0.75;
    }
    [w, h].map(|v| ((v * scale).round() as u32).max(1))
}

/// Builds a single-source `GpuSourceFrame` for 4K PNG still export.
pub fn build_export_frame(
    state: &AppState,
    meters: AudioMeters,
    time_sec: f32,
    gen_clock: PatternClock,
) -> (Vec<GpuSourceFrame>, Vec<GpuSurfaceQuad>, GpuStageConfig) {
    let effective = state.effective_authored_scene_state();
    let src = build_source_frame(
        "live".to_string(),
        &effective,
        state,
        meters,
        time_sec,
        gen_clock,
    );
    let stage =
        GpuStageConfig::full_viewport(state.canvas.width.max(1), state.canvas.height.max(1));
    (vec![src], vec![GpuSurfaceQuad::full_stage("live")], stage)
}

/// Opacity of the shapes in the preview while the scanned scene shows behind them.
const OPACITY_OVER_SCAN: f32 = 0.5;

/// Puts the scanned scene behind the preview, lined up so that whatever sits on an object in the
/// preview lands on that object in the room.
pub fn show_scan_backdrop(frame: &mut FrameBuildOutput) {
    // Preview UV -> stage UV -> projector UV. The scan picture covers the whole projector output.
    let Some(stage_to_projector) = invert_3x3(to_f64(frame.projector_stage.stage_inv_homography))
    else {
        return;
    };
    frame.preview_stage.backdrop_inv_homography = Some(homography_to_f32(mul_3x3(
        stage_to_projector,
        to_f64(frame.preview_stage.stage_inv_homography),
    )));
    for surface in &mut frame.preview_surfaces {
        surface.opacity *= OPACITY_OVER_SCAN;
    }
}

/// Shows where `surface` is lit, in one flat color.
pub fn mask_highlight(
    frame: &FrameBuildOutput,
    surface: &ProjectionSurface,
) -> Option<GpuSurfaceQuad> {
    let source = frame.sources.first()?;
    let points = surface.points.map(|p| p.to_f32_array());
    Some(GpuSurfaceQuad {
        source_key: source.source_key.clone(),
        opacity: 0.6,
        blend_mode: GpuBlendMode::Normal,
        points,
        mask_points: surface
            .mask_points
            .iter()
            .map(|p| p.to_f32_array())
            .collect(),
        inv_homography: solve_inv_homography_unit_quad(points),
        mask_key: surface.mask.as_ref().map(|_| mask_key(&surface.id)),
        highlight: true,
    })
}

/// Marks in the preview what `surface` lights, on the scan if there is one. The projector keeps
/// showing the real thing.
pub fn show_mask_editing(frame: &mut FrameBuildOutput, surface: &ProjectionSurface, on_scan: bool) {
    let highlight = mask_highlight(frame, surface);
    if on_scan {
        frame.preview_surfaces.clear();
    }
    frame.preview_surfaces.extend(highlight);
}

/// Seconds a depth sweep takes from the back of the scene to the front.
const SWEEP_SECS: f32 = 5.0;

/// Where the sweep is at `time_sec`. It starts and ends just outside the scene.
pub fn depth_sweep_position(time_sec: f32) -> f32 {
    (time_sec / SWEEP_SECS).fract() * 1.5 - 0.25
}

fn to_f64(m: [[f32; 3]; 3]) -> [[f64; 3]; 3] {
    m.map(|row| row.map(f64::from))
}

/// Translates a scan step into the image the GPU draws.
pub fn scan_pattern(plan: ScanPlan, step: ScanStep) -> GpuScanPattern {
    match step {
        ScanStep::White => GpuScanPattern::White,
        ScanStep::Black => GpuScanPattern::Black,
        ScanStep::Stripes {
            axis,
            bit,
            inverted,
        } => GpuScanPattern::Stripes {
            rows: axis == ScanAxis::Rows,
            cell_shift: plan.cell_shift,
            bit,
            inverted,
        },
    }
}

fn build_source_frame(
    source_key: String,
    scene: &SceneStateSnapshot,
    state: &AppState,
    meters: AudioMeters,
    time_sec: f32,
    gen_clock: PatternClock,
) -> GpuSourceFrame {
    let flux_drift = evaluate_flux_drift(time_sec as f64, state.flux.enabled, state.flux.amount);

    let (bass, mid, high) = if state.audio.enabled {
        let sens = state.audio.sensitivity as f32;
        (meters.low * sens, meters.mid * sens, meters.high * sens)
    } else {
        (0.0, 0.0, 0.0)
    };

    let r_bass = state.audio.reactivity.bass as f32;
    let r_mid = state.audio.reactivity.mid as f32;
    let r_high = state.audio.reactivity.high as f32;

    let reactive_scale = scene.transforms.scale as f32
        + (bass * r_bass * AudioState::ZOOM_PUSH as f32)
        + flux_drift.scale as f32;
    let reactive_rotation = scene.transforms.rotation as f32
        + (mid * r_mid * AudioState::TURN_PUSH as f32)
        + flux_drift.rotation as f32;
    let reactive_solarize = scene.effects.solarize as f32 + (high * r_high * 50.0);

    let perf_cap = state.ui.perf_cap_fx;
    let capped_edge = if perf_cap {
        (scene.effects.edge_detect as f32).min(30.0)
    } else {
        scene.effects.edge_detect as f32
    };

    let visualizer = GpuVisualizerParams {
        shape: map_canvas_shape(state.canvas.shape),
        time: time_sec,
        gen_time: gen_clock.time,
        gen_travel: gen_clock.travel,
        translate_x: scene.transforms.x as f32,
        translate_y: scene.transforms.y as f32,
        scale: reactive_scale,
        rotation: reactive_rotation,
        sym_enabled: scene.symmetry.enabled,
        sym_slices: scene.symmetry.slices as f32,
        sym_type: map_symmetry_type(scene.symmetry.symmetry_type),
        sym_offset: scene.symmetry.offset as f32,
        warp_type: map_warp_type(scene.warp.warp_type),
        displacement_amp: scene.displacement.amp as f32,
        displacement_freq: scene.displacement.freq as f32,
        tiling_type: map_tiling_type(scene.tiling.tiling_type),
        tiling_scale: scene.tiling.scale as f32,
        tiling_overlap: 0.0,
        posterize: scene.color.posterize as f32,
        hue: scene.color.hue as f32,
        sat: scene.color.sat as f32,
        light: scene.color.light as f32,
        edge_detect: capped_edge,
        invert: scene.effects.invert as f32,
        solarize: reactive_solarize,
        rgb_shift: scene.effects.shift as f32,
        high_quality_edge: !perf_cap,
        gen_type: map_generator_type(scene.generator.generator_type),
        gen_param1: scene.generator.param1 as f32,
        gen_param2: scene.generator.param2 as f32,
        gen_param3: scene.generator.param3 as f32,
    };

    let post_fx = GpuPostFxParams {
        bloom: scene.effects.bloom as f32,
        chromatic_aberration: scene.effects.chromatic_aberration as f32,
        noise: scene.effects.noise as f32,
        perf_cap_fx: perf_cap,
    };

    let media_key = if scene.generator.generator_type == GeneratorType::None {
        scene
            .media
            .as_ref()
            .map(|m| m.id.clone())
            .or_else(|| scene.active_media_id.clone())
    } else {
        None
    };

    GpuSourceFrame {
        source_key,
        visualizer,
        post_fx,
        media_key,
    }
}

/// Media pool key of the pixel mask of a shape.
pub fn mask_key(surface_id: &str) -> String {
    format!("__mask__{surface_id}")
}

fn build_surface_quads(
    state: &AppState,
    ctx: &ProjectionSourceContext<'_>,
    pulse: &PulseTracker,
) -> Vec<GpuSurfaceQuad> {
    if !state.projection.enabled || state.projection.surfaces.is_empty() {
        return vec![GpuSurfaceQuad::full_stage("live")];
    }

    let mut quads = Vec::new();
    for surface in &state.projection.surfaces {
        if !has_valid_projection_surface_source(surface, ctx) {
            continue;
        }
        let points = [
            surface.points[0].to_f32_array(),
            surface.points[1].to_f32_array(),
            surface.points[2].to_f32_array(),
            surface.points[3].to_f32_array(),
        ];
        let inv_homography = solve_inv_homography_unit_quad(points);
        let mask_points: Vec<[f32; 2]> = surface
            .mask_points
            .iter()
            .map(|p| p.to_f32_array())
            .collect();

        let pulse_brightness = if state.audio.enabled {
            pulse.brightness(surface.pulse, state.audio.sensitivity as f32)
        } else {
            1.0
        };

        quads.push(GpuSurfaceQuad {
            source_key: get_projection_source_key(surface),
            opacity: surface.opacity.clamp(0.0, 1.0) as f32 * pulse_brightness,
            blend_mode: map_blend_mode(surface.blend_mode),
            points,
            mask_points,
            inv_homography,
            mask_key: surface.mask.as_ref().map(|_| mask_key(&surface.id)),
            highlight: false,
        });
    }

    quads
}

fn build_stage_config(
    state: &AppState,
    viewport_size: [u32; 2],
    apply_global_warp: bool,
) -> GpuStageConfig {
    let rect = get_output_rect(
        viewport_size[0] as f64,
        viewport_size[1] as f64,
        state.canvas.width as f64,
        state.canvas.height as f64,
        &state.canvas.aspect,
    );
    let output_rect = rect.to_f32_array();

    let stage_inv_homography = if apply_global_warp && let Some(target_uv) = state.projection.points
    {
        // Map normalized viewport UV [0, 1]^2 (at target_uv corners) -> stage UV [0, 1]^2.
        let unit_quad = [
            Point2D::new(0.0, 0.0),
            Point2D::new(1.0, 0.0),
            Point2D::new(1.0, 1.0),
            Point2D::new(0.0, 1.0),
        ];
        homography_to_f32(compute_homography(target_uv, unit_quad))
    } else {
        GpuStageConfig::unwarped_rect_inv_homography(viewport_size, output_rect)
    };

    GpuStageConfig {
        viewport_size,
        output_rect,
        stage_inv_homography,
        blackout: state.projection.blackout,
        pattern_mode: map_pattern_mode(state.projection.pattern_mode),
        pattern_type: map_pattern_type(state.projection.pattern_type),
        scan: None,
        backdrop_inv_homography: None,
        backdrop_shows_depth: false,
        depth_sweep: None,
    }
}

const fn map_generator_type(v: GeneratorType) -> GpuGeneratorType {
    match v {
        GeneratorType::None => GpuGeneratorType::None,
        GeneratorType::Fibonacci => GpuGeneratorType::Fibonacci,
        GeneratorType::Voronoi => GpuGeneratorType::Voronoi,
        GeneratorType::Grid => GpuGeneratorType::Grid,
        GeneratorType::Liquid => GpuGeneratorType::Liquid,
        GeneratorType::Plasma => GpuGeneratorType::Plasma,
        GeneratorType::Fractal => GpuGeneratorType::Fractal,
    }
}

const fn map_symmetry_type(v: SymmetryType) -> GpuSymmetryType {
    match v {
        SymmetryType::Radial => GpuSymmetryType::Radial,
        SymmetryType::MirrorX => GpuSymmetryType::MirrorX,
        SymmetryType::MirrorY => GpuSymmetryType::MirrorY,
    }
}

const fn map_warp_type(v: WarpType) -> GpuWarpType {
    match v {
        WarpType::None => GpuWarpType::None,
        WarpType::Polar => GpuWarpType::Polar,
        WarpType::LogPolar => GpuWarpType::LogPolar,
    }
}

const fn map_tiling_type(v: TilingType) -> GpuTilingType {
    match v {
        TilingType::None => GpuTilingType::None,
        TilingType::P1 => GpuTilingType::P1,
        TilingType::P2 => GpuTilingType::P2,
        TilingType::P4m => GpuTilingType::P4m,
    }
}

const fn map_canvas_shape(v: CanvasShape) -> GpuCanvasShape {
    match v {
        CanvasShape::Rectangle => GpuCanvasShape::Rectangle,
        CanvasShape::Circle => GpuCanvasShape::Circle,
    }
}

const fn map_blend_mode(v: BlendMode) -> GpuBlendMode {
    match v {
        BlendMode::Normal => GpuBlendMode::Normal,
        BlendMode::Screen => GpuBlendMode::Screen,
        BlendMode::Add => GpuBlendMode::Add,
        BlendMode::Multiply => GpuBlendMode::Multiply,
    }
}

const fn map_pattern_mode(v: PatternMode) -> GpuPatternMode {
    match v {
        PatternMode::Off => GpuPatternMode::Off,
        PatternMode::Overlay => GpuPatternMode::Overlay,
        PatternMode::Replace => GpuPatternMode::Replace,
    }
}

const fn map_pattern_type(v: PatternType) -> GpuPatternType {
    match v {
        PatternType::Grid => GpuPatternType::Grid,
        PatternType::Crosshair => GpuPatternType::Crosshair,
        PatternType::Checker => GpuPatternType::Checker,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_are_drawn_in_the_shape_of_the_canvas() {
        let mut state = AppState::default();
        state.ui.low_res_preview = false;
        state.canvas.aspect = "1:1".to_string();
        (state.canvas.width, state.canvas.height) = (1080, 1080);
        assert_eq!(source_size(&state, [1600, 900], [1600, 900]), [900, 900]);
        // Enough pixels for the larger output.
        assert_eq!(source_size(&state, [800, 900], [1920, 1080]), [1080, 1080]);
        assert_eq!(source_size(&state, [2000, 1500], [1280, 720]), [1500, 1500]);

        state.canvas.aspect = "free".to_string();
        assert_eq!(source_size(&state, [800, 900], [1920, 1080]), [1920, 1080]);
        assert_eq!(source_size(&state, [800, 900], [800, 900]), [800, 900]);
    }
}
