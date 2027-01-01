//! Bridges `lumenlab_core::AppState` into `lumenlab_gpu`
//! per-frame render descriptions (`GpuSourceFrame`, `GpuSurfaceQuad`, `GpuStageConfig`).

use lumenlab_core::{
    AppState, BlendMode, CanvasShape, GeneratorState, GeneratorType, PatternMode, PatternType,
    PixelMask, Point2D, ProjectionSourceContext, ProjectionSurface, ScanAxis, ScanPlan, ScanStep,
    SceneStateSnapshot, SymmetryType, TilingType, WarpType, apply_homography, builtin_presets,
    collect_projection_source_definitions, compute_homography, get_output_rect,
    get_projection_source_key, has_valid_projection_surface_source, homography_to_f32, invert_3x3,
    mul_3x3, point_in_polygon,
};
use lumenlab_gpu::{
    GpuBlendMode, GpuCanvasShape, GpuGeneratorType, GpuPatternMode, GpuPatternType,
    GpuPostFxParams, GpuScanPattern, GpuSourceFrame, GpuStageConfig, GpuSurfaceQuad,
    GpuSymmetryType, GpuTilingType, GpuVisualizerParams, GpuWarpType,
    solve_inv_homography_unit_quad,
};

use crate::clocks::{GeneratorClocks, Motion};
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
/// projector windows from the current `AppState` and what moves in it.
pub fn build_frame(
    state: &AppState,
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

    let effective_live = state.effective_authored_scene_state();
    let mut sources = Vec::new();
    sources.push(build_source_frame(
        "live".to_string(),
        effective_live,
        state,
        time_sec,
        &gen_clocks.live,
    ));

    if state.projection.is_on() {
        let extra_defs = collect_projection_source_definitions(&state.projection.surfaces, &ctx);
        for def in extra_defs {
            if let Some(look) = def.state_override {
                let motion = gen_clocks.get(&def.key);
                sources.push(build_source_frame(def.key, look, state, time_sec, motion));
            }
        }
    }

    let surfaces = build_surface_quads(state, &ctx, pulse);

    // Main preview shows unwarped stage while editing surfaces so polygon/corner handles align
    // with the unwarped output_rect; projector window always applies global keystone warp.
    let preview_stage = build_stage_config(
        state,
        preview_vp,
        state.projection.is_on() && !state.projection.editing_surfaces,
    );
    let projector_stage = build_stage_config(state, projector_vp, state.projection.is_on());

    FrameBuildOutput {
        sources,
        source_size,
        preview_surfaces: surfaces.clone(),
        preview_stage,
        projector_surfaces: surfaces,
        projector_stage,
    }
}

/// Holds the magnet over the topmost shape at `at`, a part of the preview, and there over the same
/// part of its look. So the fluid moves under the mouse, wherever the look is shown.
pub fn hold_magnet(frame: &mut FrameBuildOutput, state: &AppState, at: [f64; 2]) {
    let unit = 0.0..=1.0;
    let on_stage = apply_homography(
        to_f64(frame.preview_stage.stage_inv_homography),
        at[0],
        at[1],
    );
    let hit = frame.preview_surfaces.iter().rev().find_map(|quad| {
        let p = apply_homography(to_f64(quad.inv_homography), on_stage.x, on_stage.y);
        let outline: Vec<_> = (quad.mask_points.iter())
            .map(|p| Point2D::new(f64::from(p[0]), f64::from(p[1])))
            .collect();
        let mask = quad.mask_key.as_ref().and_then(|key| {
            let surfaces = &state.projection.surfaces;
            let surface = surfaces.iter().find(|s| mask_key(&s.id) == *key);
            surface.and_then(|s| s.mask.as_ref())
        });
        let shows = quad.opacity > 0.0
            && unit.contains(&p.x)
            && unit.contains(&p.y)
            && (outline.len() < 3 || point_in_polygon(&outline, p))
            && mask.is_none_or(|mask| mask.is_lit(p));
        shows.then_some((&quad.source_key, p))
    });
    if let Some((key, p)) = hit
        && let Some(source) = frame.sources.iter_mut().find(|s| s.source_key == *key)
    {
        source.visualizer.pointer = Some([p.x as f32, p.y as f32]);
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
    time_sec: f32,
    motion: &Motion,
) -> (Vec<GpuSourceFrame>, Vec<GpuSurfaceQuad>, GpuStageConfig) {
    let effective = state.effective_authored_scene_state();
    let src = build_source_frame("live".to_string(), effective, state, time_sec, motion);
    let stage =
        GpuStageConfig::full_viewport(state.canvas.width.max(1), state.canvas.height.max(1));
    (vec![src], vec![GpuSurfaceQuad::full_stage("live")], stage)
}

/// Builds the source of the small still picture of a look, as a whole and in full quality.
pub fn build_still_frame(
    source_key: &str,
    look: SceneStateSnapshot,
    motion: &Motion,
) -> GpuSourceFrame {
    let time_sec = motion.clock.time;
    build_source_frame(
        source_key.to_string(),
        look,
        &AppState::default(),
        time_sec,
        motion,
    )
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
    mut scene: SceneStateSnapshot,
    state: &AppState,
    time_sec: f32,
    motion: &Motion,
) -> GpuSourceFrame {
    motion.glide(&mut scene);
    // Movers leave the mirror line where it is and slide the pattern under it. A line that moves
    // pushes one half of the picture and leaves the other.
    let mirror_line = scene.symmetry.offset;
    motion.move_settings(&mut scene);

    let perf_cap = state.ui.perf_cap_fx;
    let capped_edge = if perf_cap {
        (scene.effects.edge_detect as f32).min(30.0)
    } else {
        scene.effects.edge_detect as f32
    };

    let visualizer = GpuVisualizerParams {
        shape: map_canvas_shape(state.canvas.shape),
        time: time_sec,
        gen_time: motion.clock.time,
        gen_travel: motion.clock.travel,
        translate_x: scene.transforms.x as f32,
        translate_y: scene.transforms.y as f32,
        scale: scene.transforms.scale as f32,
        rotation: scene.transforms.rotation as f32,
        sym_enabled: scene.symmetry.enabled,
        sym_slices: scene.symmetry.slices as f32,
        sym_type: map_symmetry_type(scene.symmetry.symmetry_type),
        sym_offset: mirror_line as f32,
        sym_slide: (scene.symmetry.offset - mirror_line) as f32,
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
        solarize: scene.effects.solarize as f32,
        rgb_shift: scene.effects.wide_split() as f32,
        high_quality_edge: !perf_cap,
        gen_type: map_generator_type(scene.generator.generator_type),
        gen_param1: scene.generator.param1 as f32,
        gen_param2: scene.generator.param2 as f32,
        gen_param3: scene.generator.param3 as f32,
        gen_pace: motion.pace.max(1.0),
        gen_texture: scene.generator.texture as f32,
        gen_own: match scene.generator.generator_type {
            GeneratorType::Ferrofluid => {
                let GeneratorState {
                    spikes,
                    center,
                    shine,
                    ..
                } = scene.generator;
                [spikes as f32, center as f32, shine as f32, 0.0]
            }
            GeneratorType::FerroInk | GeneratorType::IceDye => {
                [scene.generator.palette as f32, 0.0, 0.0, 0.0]
            }
            GeneratorType::Poi => [
                scene.generator.orbit as f32,
                scene.generator.light as f32,
                0.0,
                0.0,
            ],
            GeneratorType::Whip => [
                scene.generator.walls as f32,
                scene.generator.room as f32,
                0.0,
                0.0,
            ],
            _ => [0.0; 4],
        },
        gen_file: match scene.generator.generator_type {
            GeneratorType::File(id) => id.0,
            _ => 0,
        },
        gen_faders: scene.generator.own.map(|value| value as f32),
        // Patterns hear low end through `music[1]` (bass), so combine kick + bass there
        // while keeping `music[0]` as pure kick.
        music: [
            motion.music[0] as f32,
            motion.music[0].max(motion.music[1]) as f32,
            motion.music[2] as f32,
            motion.music[3] as f32,
        ],
        pointer: None,
    };

    let post_fx = GpuPostFxParams {
        bloom: scene.effects.bloom as f32,
        chromatic_aberration: scene.effects.chromatic_aberration as f32,
        noise: scene.effects.noise as f32,
        perf_cap_fx: perf_cap,
    };

    let media_key = if scene.generator.generator_type == GeneratorType::None {
        scene.media.map(|m| m.id).or(scene.active_media_id)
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
    // A mask nobody painted on yet must not leave the picture black, except while painting it.
    let projection = &state.projection;
    let is_unpainted = |s: &ProjectionSurface| s.mask.as_ref().is_some_and(PixelMask::is_empty);
    // Shapes that are all hidden on purpose do stay black.
    let nothing_to_map = !projection.editing_surfaces
        && projection.surfaces.iter().all(is_unpainted)
        && projection.surfaces.iter().any(|s| s.visible);
    if !projection.is_on() || projection.surfaces.is_empty() || nothing_to_map {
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

        let pulse_brightness = pulse.brightness(surface.pulse, &state.audio);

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
    let rect = state.output_rect(viewport_size[0] as f64, viewport_size[1] as f64);
    let output_rect = rect.to_f32_array();

    let stage_inv_homography = if apply_global_warp && state.projection.corners.is_some() {
        let target_uv = state.corners_on_output(viewport_size);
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
        GeneratorType::Gates => GpuGeneratorType::Gates,
        GeneratorType::LightShow => GpuGeneratorType::LightShow,
        GeneratorType::Ferrofluid => GpuGeneratorType::Ferrofluid,
        GeneratorType::FerroInk => GpuGeneratorType::FerroInk,
        GeneratorType::Filament => GpuGeneratorType::Filament,
        GeneratorType::IceDye => GpuGeneratorType::IceDye,
        GeneratorType::Bark => GpuGeneratorType::Bark,
        GeneratorType::Poi => GpuGeneratorType::Poi,
        GeneratorType::Whip => GpuGeneratorType::Whip,
        GeneratorType::File(_) => GpuGeneratorType::File,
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
    use lumenlab_core::{MASK_HEIGHT, MASK_WIDTH, SurfacePulse};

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

    #[test]
    fn a_played_hit_reaches_the_shapes_with_the_music_off() {
        let mut state = AppState::default();
        assert!(!state.audio.enabled);
        let id = state.add_projection_surface(None);
        state.update_projection_surface(&id, |s| s.pulse = SurfacePulse::Bass);
        let mut pulse = PulseTracker::default();
        let opacity = |pulse: &PulseTracker| {
            build_surface_quads(&state, &state.source_context(), pulse)[0].opacity
        };
        let lit = opacity(&pulse);
        pulse.play_hit();
        assert_eq!(opacity(&pulse), lit);
        pulse.update(lumenlab_io::AudioMeters::ZERO, 0.4);
        assert!(opacity(&pulse) < 0.6 * lit);
        // The next hit lights it up again.
        pulse.play_hit();
        assert_eq!(opacity(&pulse), lit);
    }

    #[test]
    fn a_mask_without_paint_hides_nothing() {
        let mut state = AppState::default();
        // Whether each shape that is drawn has a mask. The whole picture has none.
        let masked = |state: &AppState| -> Vec<bool> {
            let ctx = state.source_context();
            (build_surface_quads(state, &ctx, &PulseTracker::default()).iter())
                .map(|quad| quad.mask_key.is_some())
                .collect()
        };
        let id = state.add_projection_surface(None);
        let set = |state: &mut AppState, mask| {
            state.update_projection_surface(&id, |s| s.mask = Some(mask));
        };
        // Any single pixel counts as paint, also the very last one.
        let one_pixel = PixelMask::from_fn(|p| p.x > 0.9995 && p.y > 0.9994);
        let pixels = (MASK_WIDTH * MASK_HEIGHT) as f64;
        assert_eq!((one_pixel.coverage() * pixels).round(), 1.0);

        for window_open in [false, true] {
            state.projection.output_window_open = window_open;
            // Adding a shape also opens the tools to edit it, so this is set each time.
            for (mask, editing, expected) in [
                (PixelMask::empty(), false, false),
                // While painting, only the strokes show, from the first one on.
                (PixelMask::empty(), true, true),
                (one_pixel.clone(), true, true),
                (one_pixel.clone(), false, true),
                // Everything erased again.
                (PixelMask::empty(), false, false),
            ] {
                let case = format!("{mask:?}, editing {editing}, window {window_open}");
                set(&mut state, mask);
                state.projection.editing_surfaces = editing;
                assert_eq!(masked(&state), [expected], "{case}");
            }
        }

        // Next to a shape without a mask, both go on as before.
        state.add_projection_surface(None);
        state.projection.editing_surfaces = false;
        assert_eq!(masked(&state), [true, false]);
        // Shapes that are hidden on purpose stay hidden, with or without an empty mask.
        for mask in [None, Some(PixelMask::empty())] {
            for surface in &mut state.projection.surfaces {
                (surface.visible, surface.mask) = (false, mask.clone());
            }
            assert!(masked(&state).is_empty());
        }
    }

    #[test]
    fn the_magnet_lands_on_the_shape_under_the_mouse() {
        let mut state = AppState::default();
        state.canvas.aspect = "free".to_string();
        let pointers = |state: &AppState, at| {
            let clocks = GeneratorClocks::default();
            let pulse = PulseTracker::default();
            let mut frame = build_frame(state, &pulse, 0.0, &clocks, [1000, 500], None);
            hold_magnet(&mut frame, state, at);
            let source = &frame.sources[0];
            assert_eq!(source.source_key, "live");
            source.visualizer.pointer
        };
        let is_near = |pointer: Option<[f32; 2]>, x: f32, y: f32| {
            let [px, py] = pointer.expect("on the shape");
            assert!((px - x).abs() < 1e-3 && (py - y).abs() < 1e-3, "{px} {py}");
        };
        // Without shapes: the whole picture, and nothing next to it.
        is_near(pointers(&state, [0.25, 0.6]), 0.25, 0.6);
        assert_eq!(pointers(&state, [1.2, 0.6]), None);

        // A shape on the right half that shows the same look.
        let id = state.add_projection_surface(None);
        state.projection.editing_surfaces = false;
        state.projection.output_window_open = true;
        let half = [(0.5, 0.0), (1.0, 0.0), (1.0, 1.0), (0.5, 1.0)];
        state.update_projection_surface(&id, |s| {
            s.points = half.map(|(x, y)| Point2D::new(x, y));
            s.mask_points = Vec::new();
        });
        is_near(pointers(&state, [0.75, 0.4]), 0.5, 0.4);
        assert_eq!(pointers(&state, [0.25, 0.4]), None);
        // Only where its mask is lit.
        let mask = PixelMask::from_fn(|p| p.x < 0.4);
        state.update_projection_surface(&id, |s| s.mask = Some(mask.clone()));
        assert_eq!(pointers(&state, [0.75, 0.4]), None);
        is_near(pointers(&state, [0.6, 0.4]), 0.2, 0.4);
    }

    #[test]
    fn the_picture_lands_where_picking_from_a_scan_expects_it() {
        use lumenlab_core::{apply_homography, stage_to_projector};
        let mut state = AppState::default();
        state.canvas.aspect = "1:1".to_string();
        (state.canvas.width, state.canvas.height) = (1080, 1080);
        let corners = [(0.1, -0.05), (0.9, 0.1), (1.1, 0.95), (0.05, 0.9)];
        for corners in [None, Some(corners.map(|(x, y)| Point2D { x, y }))] {
            state.set_projection_corners(corners);
            for size in [[1920, 1080], [1024, 768], [1920, 1200], [700, 900]] {
                let stage = build_stage_config(&state, size, true);
                let to_projector = stage_to_projector(&state, size);
                for (x, y) in [(0.0, 0.0), (0.3, 0.7), (1.0, 0.2), (1.0, 1.0)] {
                    let p = apply_homography(to_projector, x, y);
                    let back = apply_homography(to_f64(stage.stage_inv_homography), p.x, p.y);
                    assert!((back.x - x).abs() < 1e-4, "{size:?} {back:?}");
                    assert!((back.y - y).abs() < 1e-4, "{size:?} {back:?}");
                }
            }
        }
    }
}
