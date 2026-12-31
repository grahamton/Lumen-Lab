use lumenlab_gpu::{
    GpuBackendPreference, GpuBlendMode, GpuCanvasShape, GpuEngine, GpuGeneratorType,
    GpuPatternMemory, GpuPatternMode, GpuPatternType, GpuPostFxParams, GpuSourceFrame,
    GpuStageConfig, GpuSurfaceQuad, GpuSymmetryType, GpuTilingType, GpuVisualizerParams,
    GpuWarpType, SCAN_DEPTH_KEY, STILL_KEY, STILL_SIZE, check_file_pattern,
    compute_export_dimensions, solve_inv_homography_unit_quad,
};

fn luma_stats(rgba: &[u8]) -> (f64, u8, u8) {
    let mut sum = 0.0f64;
    let mut min_v = 255u8;
    let mut max_v = 0u8;
    for px in rgba.as_chunks::<4>().0 {
        let l = (0.299 * f64::from(px[0]) + 0.587 * f64::from(px[1]) + 0.114 * f64::from(px[2]))
            .round() as u8;
        sum += f64::from(l);
        min_v = min_v.min(l);
        max_v = max_v.max(l);
    }
    let avg = sum / (rgba.len() / 4) as f64;
    (avg, min_v, max_v)
}

fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
}

#[test]
fn validate_all_wgsl_shaders_with_diagnostics() {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: GpuBackendPreference::Auto.to_wgpu_backends(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = std::future::IntoFuture::into_future(instance.request_adapter(
        &wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        },
    ));
    fn rt<F: std::future::Future>(fut: F) -> F::Output {
        let mut f = std::pin::pin!(fut);
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        loop {
            if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
            std::thread::yield_now();
        }
    }
    let adapter = rt(adapter).expect("adapter");
    let (device, _queue) =
        rt(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");

    let growing = lumenlab_gpu::growth::growth_wgsl().map(|(_, src)| ("growth", src));
    for (name, src) in [
        ("visualizer.wgsl", lumenlab_gpu::growth::VISUALIZER_WGSL),
        (
            "bloom_post.wgsl",
            include_str!("../src/shaders/bloom_post.wgsl"),
        ),
        (
            "compositor.wgsl",
            include_str!("../src/shaders/compositor.wgsl"),
        ),
    ]
    .into_iter()
    .chain(growing)
    {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(name),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let info = rt(module.get_compilation_info());
        let err = rt(scope.pop());
        for msg in &info.messages {
            eprintln!(
                "[{name}] {:?}: {} (loc={:?})",
                msg.message_type, msg.message, msg.location
            );
        }
        assert!(err.is_none(), "Shader {name} failed validation: {err:?}");
    }
}

#[test]
fn render_all_generators_headless() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    let mut generators = vec![
        GpuGeneratorType::Fibonacci,
        GpuGeneratorType::Voronoi,
        GpuGeneratorType::Grid,
        GpuGeneratorType::Liquid,
        GpuGeneratorType::Plasma,
        GpuGeneratorType::Fractal,
        GpuGeneratorType::Gates,
        GpuGeneratorType::LightShow,
        GpuGeneratorType::Ferrofluid,
        GpuGeneratorType::FerroInk,
        GpuGeneratorType::Filament,
        GpuGeneratorType::IceDye,
        GpuGeneratorType::Bark,
        GpuGeneratorType::Poi,
        GpuGeneratorType::Whip,
    ];
    // Their first picture takes hundreds of steps, which are minutes without a graphics card.
    if !engine.has_graphics_card() {
        generators.retain(|pattern| {
            !matches!(
                pattern,
                GpuGeneratorType::FerroInk
                    | GpuGeneratorType::LightShow
                    | GpuGeneratorType::Filament
                    | GpuGeneratorType::Bark
                    | GpuGeneratorType::Poi
                    | GpuGeneratorType::Whip
            )
        });
    }

    let stage = GpuStageConfig::full_viewport(128, 128);
    let surfaces = [GpuSurfaceQuad::full_stage("live")];

    for gen_type in generators {
        let vis = GpuVisualizerParams {
            gen_type,
            gen_time: 1.75,
            gen_travel: 90.0,
            time: 1.75,
            gen_param1: 45.0,
            gen_param2: 55.0,
            gen_param3: 50.0,
            ..Default::default()
        };
        let sources = [GpuSourceFrame {
            source_key: "live".into(),
            visualizer: vis,
            post_fx: GpuPostFxParams::default(),
            media_key: None,
        }];

        let rgba = engine
            .render_headless_rgba8(&sources, [128, 128], &surfaces, &stage)
            .expect("headless render");
        assert_eq!(rgba.len(), 128 * 128 * 4);
        let (avg, _min_v, max_v) = luma_stats(&rgba);
        assert!(
            max_v > 20 && avg > 2.0,
            "Generator {gen_type:?} rendered nearly black (avg={avg:.2}, max={max_v})"
        );
    }
}

#[test]
fn media_texture_upload_and_orientation_check() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");

    // 4x4 texture: top 2 rows pure red, bottom 2 rows pure blue.
    let mut img = vec![0u8; 4 * 4 * 4];
    for y in 0..4 {
        for x in 0..4 {
            let idx = (y * 4 + x) * 4;
            if y < 2 {
                img[idx] = 255;
                img[idx + 3] = 255;
            } else {
                img[idx + 2] = 255;
                img[idx + 3] = 255;
            }
        }
    }
    engine
        .upload_media_rgba8("test_img", 4, 4, &img)
        .expect("upload media");

    let sources = [GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::None,
            ..Default::default()
        },
        post_fx: GpuPostFxParams::default(),
        media_key: Some("test_img".into()),
    }];
    let stage = GpuStageConfig::full_viewport(64, 64);
    let surfaces = [GpuSurfaceQuad::full_stage("live")];

    let rgba = engine
        .render_headless_rgba8(&sources, [64, 64], &surfaces, &stage)
        .expect("render media");

    let top_px = pixel_at(&rgba, 64, 32, 8);
    let bot_px = pixel_at(&rgba, 64, 32, 56);
    assert!(
        top_px[0] > 220 && top_px[2] < 20,
        "Top should be red, got {top_px:?}"
    );
    assert!(
        bot_px[2] > 220 && bot_px[0] < 20,
        "Bottom should be blue, got {bot_px:?}"
    );

    assert!(engine.remove_media("test_img"));
}

#[test]
fn effects_edge_shift_circle_crop_bloom_ca_grain() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    let stage = GpuStageConfig::full_viewport(128, 128);
    let surfaces = [GpuSurfaceQuad::full_stage("live")];

    // Full effects stack: symmetry + warp + tiling + displacement + Sobel edge + a wide color split +
    // invert + solarize + posterize + circle crop + bloom + chromatic aberration + film grain.
    let sources = [GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::Plasma,
            gen_time: 2.0,
            time: 2.0,
            sym_enabled: true,
            sym_type: GpuSymmetryType::Radial,
            sym_slices: 6.0,
            warp_type: GpuWarpType::Polar,
            displacement_amp: 25.0,
            displacement_freq: 12.0,
            tiling_type: GpuTilingType::P4m,
            tiling_scale: 2.0,
            tiling_overlap: 0.15,
            edge_detect: 40.0,
            rgb_shift: 15.0,
            invert: 20.0,
            solarize: 15.0,
            posterize: 8.0,
            high_quality_edge: true,
            shape: GpuCanvasShape::Circle,
            ..Default::default()
        },
        post_fx: GpuPostFxParams {
            bloom: 1.0,
            chromatic_aberration: 0.4,
            noise: 0.25,
            perf_cap_fx: false,
        },
        media_key: None,
    }];

    let rgba = engine
        .render_headless_rgba8(&sources, [128, 128], &surfaces, &stage)
        .expect("full FX render");
    let (_avg, _min_v, max_v) = luma_stats(&rgba);
    assert!(max_v > 30, "Full FX pipeline produced dark frame");

    // Verify fast Laplacian path + fused grain fast path (no bloom, no CA)
    let fused_sources = [GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::Grid,
            edge_detect: 50.0,
            high_quality_edge: false,
            shape: GpuCanvasShape::Circle,
            ..Default::default()
        },
        post_fx: GpuPostFxParams {
            bloom: 0.0,
            chromatic_aberration: 0.0,
            noise: 0.3,
            perf_cap_fx: true,
        },
        media_key: None,
    }];
    let fused_rgba = engine
        .render_headless_rgba8(&fused_sources, [128, 128], &surfaces, &stage)
        .expect("fused grain + Laplacian render");
    // Outside circle crop corner pixel (1,1) should be black (alpha=0 -> premult rgb=0, grain over 0)
    let corner = pixel_at(&fused_rgba, 128, 1, 1);
    assert!(
        corner[0] < 10 && corner[1] < 10 && corner[2] < 10,
        "Circle corner not masked: {corner:?}"
    );
}

#[test]
fn multi_surface_homography_polygon_mask_blend_modes_and_patterns() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");

    // Two solid-color media sources so we can assert exact compositor math.
    let red_px = [255u8, 0, 0, 255].repeat(4);
    let blue_px = [0u8, 0, 255, 255].repeat(4);
    engine.upload_media_rgba8("red", 2, 2, &red_px).unwrap();
    engine.upload_media_rgba8("blue", 2, 2, &blue_px).unwrap();

    let sources = [
        GpuSourceFrame {
            source_key: "src_red".into(),
            visualizer: GpuVisualizerParams::default(),
            post_fx: GpuPostFxParams::default(),
            media_key: Some("red".into()),
        },
        GpuSourceFrame {
            source_key: "src_blue".into(),
            visualizer: GpuVisualizerParams::default(),
            post_fx: GpuPostFxParams::default(),
            media_key: Some("blue".into()),
        },
    ];

    // Left quad (red) occupies x in [0.0, 0.5], y in [0.0, 1.0]
    let left_pts = [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]];
    let left_surface = GpuSurfaceQuad {
        source_key: "src_red".into(),
        opacity: 1.0,
        blend_mode: GpuBlendMode::Normal,
        points: left_pts,
        // Triangle mask (3 vertices: top-left, top-right, bottom-left) -> bottom-right of left half is masked out!
        mask_points: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        inv_homography: solve_inv_homography_unit_quad(left_pts),
        mask_key: None,
        highlight: false,
    };

    // Right quad (blue) occupies x in [0.25, 1.0], y in [0.0, 1.0], blended with Screen over left quad
    let right_pts = [[0.25, 0.0], [1.0, 0.0], [1.0, 1.0], [0.25, 1.0]];
    let right_surface = GpuSurfaceQuad {
        source_key: "src_blue".into(),
        opacity: 1.0,
        blend_mode: GpuBlendMode::Screen,
        points: right_pts,
        mask_points: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        inv_homography: solve_inv_homography_unit_quad(right_pts),
        mask_key: None,
        highlight: false,
    };

    // Third surface exercising Multiply ping-pong path over the far right corner
    let mult_pts = [[0.75, 0.75], [1.0, 0.75], [1.0, 1.0], [0.75, 1.0]];
    let mult_surface = GpuSurfaceQuad {
        source_key: "src_red".into(),
        opacity: 1.0,
        blend_mode: GpuBlendMode::Multiply,
        points: mult_pts,
        mask_points: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        inv_homography: solve_inv_homography_unit_quad(mult_pts),
        mask_key: None,
        highlight: false,
    };

    let stage = GpuStageConfig::full_viewport(128, 128);
    let rgba = engine
        .render_headless_rgba8(
            &sources,
            [64, 64],
            &[left_surface.clone(), right_surface.clone(), mult_surface],
            &stage,
        )
        .expect("multi-surface composite");

    // (10, 10): inside left triangle mask only -> red
    let px_red_only = pixel_at(&rgba, 128, 10, 10);
    assert!(
        px_red_only[0] > 230 && px_red_only[2] < 15,
        "Expected red, got {px_red_only:?}"
    );

    // (40, 16): inside BOTH left triangle mask (x=40/64=0.625, y=16/128=0.125 -> u+v=0.75 < 1) AND right screen quad -> magenta!
    let px_overlap = pixel_at(&rgba, 128, 40, 16);
    assert!(
        px_overlap[0] > 220 && px_overlap[2] > 220,
        "Expected screen-blended magenta, got {px_overlap:?}"
    );

    // (100, 32): right quad only -> blue
    let px_blue_only = pixel_at(&rgba, 128, 100, 32);
    assert!(
        px_blue_only[2] > 230 && px_blue_only[0] < 15,
        "Expected blue, got {px_blue_only:?}"
    );

    // (112, 112): blue multiplied by red -> black (0 * 1 = 0)
    let px_mult = pixel_at(&rgba, 128, 112, 112);
    assert!(
        px_mult[0] < 15 && px_mult[2] < 15,
        "Expected multiply black, got {px_mult:?}"
    );

    // A pixel mask lights only its white half, on top of the outline
    let mut masked = right_surface.clone();
    masked.mask_key = Some("mask".into());
    let not_loaded = engine
        .render_headless_rgba8(&sources, [64, 64], std::slice::from_ref(&masked), &stage)
        .expect("mask not loaded");
    assert_eq!(luma_stats(&not_loaded).2, 0, "Unloaded mask must hide all");
    engine
        .upload_media_rgba8("mask", 2, 1, &[0, 0, 0, 0, 255, 255, 255, 255])
        .expect("mask upload");
    let half = engine
        .render_headless_rgba8(&sources, [64, 64], std::slice::from_ref(&masked), &stage)
        .expect("mask");
    assert!(pixel_at(&half, 128, 40, 64)[2] < 15);
    assert!(pixel_at(&half, 128, 120, 64)[2] > 230);
    masked.highlight = true;
    let marked = engine
        .render_headless_rgba8(&sources, [64, 64], std::slice::from_ref(&masked), &stage)
        .expect("highlight");
    assert!(pixel_at(&marked, 128, 40, 64)[1] < 15);
    assert!(pixel_at(&marked, 128, 120, 64)[1] > 200);

    // Test Checker replace pattern
    let pattern_stage = GpuStageConfig {
        pattern_mode: GpuPatternMode::Replace,
        pattern_type: GpuPatternType::Checker,
        ..stage
    };
    let pat_rgba = engine
        .render_headless_rgba8(
            &sources,
            [64, 64],
            std::slice::from_ref(&left_surface),
            &pattern_stage,
        )
        .expect("checker pattern");
    let cell_00 = pixel_at(&pat_rgba, 128, 4, 4);
    let cell_10 = pixel_at(&pat_rgba, 128, 20, 4);
    assert!(
        cell_00[0] > 180 && cell_10[0] < 20,
        "Checker cells mismatch: {cell_00:?} vs {cell_10:?}"
    );

    // Test Blackout
    let blackout_stage = GpuStageConfig {
        blackout: true,
        ..stage
    };
    let blk_rgba = engine
        .render_headless_rgba8(
            &sources,
            [64, 64],
            &[left_surface, right_surface],
            &blackout_stage,
        )
        .expect("blackout render");
    let (_avg, _min_v, max_v) = luma_stats(&blk_rgba);
    assert_eq!(max_v, 0, "Blackout should produce pure black");
}

#[test]
fn export_4k_png_and_triple_buffered_capture_tap() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");

    assert_eq!(compute_export_dimensions(16.0 / 9.0, 3840), [3840, 2160]);
    assert_eq!(compute_export_dimensions(9.0 / 16.0, 3840), [2160, 3840]);

    let sources = [GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::Plasma,
            gen_time: 1.0,
            time: 1.0,
            ..Default::default()
        },
        post_fx: GpuPostFxParams {
            bloom: 0.6,
            chromatic_aberration: 0.1,
            noise: 0.05,
            perf_cap_fx: false,
        },
        media_key: None,
    }];
    let surfaces = [GpuSurfaceQuad::full_stage("live")];
    let stage = GpuStageConfig::full_viewport(320, 180);

    // Full 4K (3840x2160) PNG export test!
    let png_bytes = engine
        .render_4k_png_bytes(&sources, &surfaces, &stage, 3840)
        .expect("4K PNG export");
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));
    let decoded = image::load_from_memory(&png_bytes)
        .expect("decode exported 4K PNG")
        .to_rgba8();
    assert_eq!(decoded.dimensions(), (3840, 2160));
    let (avg, _min_v, max_v) = luma_stats(decoded.as_raw());
    assert!(
        max_v > 50 && avg > 10.0,
        "Exported 4K PNG is unexpectedly dark"
    );

    // Non-blocking triple-buffered capture tap test
    let scheduled = engine
        .render_headless_into_capture_tap(&sources, [160, 90], &surfaces, &stage)
        .expect("capture tap enqueue");
    assert!(scheduled);

    let mut captured = None;
    for _ in 0..200 {
        if let Some(frame) = engine.poll_captured_rgba_frame() {
            captured = Some(frame);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let frame = captured.expect("capture tap should yield frame");
    assert_eq!((frame.width, frame.height), (320, 180));
    assert_eq!(frame.rgba8.len(), 320 * 180 * 4);
}

#[test]
fn depth_sweep_lights_only_the_matching_depth() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    engine
        .upload_media_rgba8("white", 2, 2, &[255; 16])
        .unwrap();
    // Far on the left, near in the middle, unknown on the right.
    let mut depth = Vec::new();
    for px in [[0, 0, 0, 255], [255; 4], [0; 4]] {
        depth.extend(px.repeat(10));
    }
    engine
        .upload_media_rgba8(SCAN_DEPTH_KEY, 30, 1, &depth)
        .unwrap();
    let sources = [GpuSourceFrame {
        source_key: "src".into(),
        visualizer: GpuVisualizerParams::default(),
        post_fx: GpuPostFxParams::default(),
        media_key: Some("white".into()),
    }];
    let surface = GpuSurfaceQuad::full_stage("src");

    let mut levels = |depth_sweep| {
        let stage = GpuStageConfig {
            depth_sweep,
            ..GpuStageConfig::full_viewport(90, 30)
        };
        let rgba = engine
            .render_headless_rgba8(&sources, [64, 64], std::slice::from_ref(&surface), &stage)
            .expect("sweep");
        [15, 45, 75].map(|x| pixel_at(&rgba, 90, x, 15)[0] > 128)
    };
    assert_eq!(levels(None), [true, true, true]);
    assert_eq!(levels(Some(0.0)), [true, false, false]);
    assert_eq!(levels(Some(1.0)), [false, true, false]);
}

#[test]
fn texture_is_soft_grain_that_stays_on_the_gates() {
    const SIZE: u32 = 512;
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("engine");
    let mut draw = |gen_type, gen_texture: f32, gen_time: f32, music: [f32; 4]| {
        let sources = [GpuSourceFrame {
            source_key: "live".into(),
            visualizer: GpuVisualizerParams {
                gen_type,
                gen_texture,
                gen_time,
                music,
                ..Default::default()
            },
            post_fx: GpuPostFxParams::default(),
            media_key: None,
        }];
        let stage = GpuStageConfig::full_viewport(SIZE, SIZE);
        engine
            .render_headless_rgba8(
                &sources,
                [SIZE, SIZE],
                &[GpuSurfaceQuad::full_stage("live")],
                &stage,
            )
            .expect("texture")
    };
    // How much lighter or darker the grain makes the pixels, where they are bright enough to tell.
    let grain = |plain: &[u8], textured: &[u8]| -> Vec<Option<f64>> {
        let pixels = plain.chunks(4).zip(textured.chunks(4));
        pixels
            .map(|(a, b)| {
                let at = (0..3).max_by_key(|&i| a[i]).unwrap();
                (a[at] > 90).then(|| f64::from(b[at]) / f64::from(a[at]) - 1.0)
            })
            .collect()
    };
    let average = |values: &mut dyn Iterator<Item = f64>| {
        let (sum, count) = values.fold((0.0, 0), |(sum, n), v| (sum + v, n + 1));
        assert!(count > 10_000, "only {count} pixels");
        sum / f64::from(count)
    };
    let gates = GpuGeneratorType::Gates;
    let quiet = [0.0; 4];

    // It does nothing at 0 and on the other patterns, and does not shimmer.
    let plain = draw(gates, 0.0, 1.75, quiet);
    let half = draw(gates, 50.0, 1.75, quiet);
    assert_eq!(half, draw(gates, 50.0, 1.75, quiet));
    let spiral = GpuGeneratorType::Fibonacci;
    assert_eq!(
        draw(spiral, 0.0, 1.75, quiet),
        draw(spiral, 100.0, 1.75, quiet)
    );

    // Visible but soft at half, stronger at the end, and no darker or lighter on the whole.
    let strength = [half, draw(gates, 100.0, 1.75, quiet)].map(|textured| {
        let grain = grain(&plain, &textured);
        let mean = average(&mut grain.iter().flatten().copied());
        assert!(mean.abs() < 0.02, "the picture changes by {mean:.3}");
        average(&mut grain.iter().flatten().map(|g| g.abs()))
    });
    println!("strength at 50 and 100: {strength:.3?}");
    assert!((0.03..0.1).contains(&strength[0]) && strength[1] > strength[0] * 1.8);

    // Only lighter or darker: the parts of a color keep their proportions, also when it is loud.
    // At the edges between two gates the picture is a mix of both, so those do not count.
    for music in [quiet, [1.0; 4]] {
        let plain = draw(gates, 0.0, 1.75, music);
        let textured = draw(gates, 100.0, 1.75, music);
        let mut checked = 0;
        for y in 2..SIZE - 2 {
            for x in 2..SIZE - 2 {
                let a = pixel_at(&plain, SIZE, x, y);
                let is_flat =
                    [(x - 2, y), (x + 2, y), (x, y - 2), (x, y + 2)]
                        .iter()
                        .all(|&(x, y)| {
                            let near = pixel_at(&plain, SIZE, x, y);
                            (0..3).all(|i| near[i].abs_diff(a[i]) <= 1)
                        });
                let at = (0..3).max_by_key(|&i| a[i]).unwrap();
                if a[at] <= 90 || !is_flat {
                    continue;
                }
                let b = pixel_at(&textured, SIZE, x, y);
                let by = f64::from(b[at]) / f64::from(a[at]);
                for i in 0..3 {
                    let off = f64::from(b[i]) - f64::from(a[i]) * by;
                    assert!(off.abs() < 3.0, "{a:?} became {b:?}");
                }
                checked += 1;
            }
        }
        assert!(checked > 50_000, "only {checked} pixels");
    }

    // A moment later the same grain is still on the same gate, also when a gate has just gone by.
    for time in [1.75, 10.0 / 0.7, 3600.0] {
        let [before, after] = [-0.001, 0.001].map(|step| {
            let time = time + step;
            grain(
                &draw(gates, 0.0, time, quiet),
                &draw(gates, 100.0, time, quiet),
            )
        });
        let apart = |a: &mut dyn Iterator<Item = &Option<f64>>| {
            average(
                &mut a
                    .zip(&after)
                    .filter_map(|(a, b)| Some((a.as_ref()? - b.as_ref()?).abs())),
            )
        };
        let moved = apart(&mut before.iter());
        // The same grain a few pixels aside, which is as different as other grain.
        let other = apart(&mut before.iter().skip(7));
        println!("at {time}: {moved:.3} a moment later, {other:.3} for other grain");
        assert!(moved < other * 0.35, "the grain does not stay on its gate");
    }
}

/// A small picture of Ferrofluid, with the grown picture kept between the calls.
struct Fluid {
    engine: GpuEngine,
    params: GpuVisualizerParams,
    size: [u32; 2],
    key: &'static str,
}

impl Fluid {
    fn new() -> Self {
        Self {
            engine: GpuEngine::new(GpuBackendPreference::Auto).expect("engine"),
            params: GpuVisualizerParams {
                gen_type: GpuGeneratorType::Ferrofluid,
                gen_param2: 45.0,
                ..Default::default()
            },
            size: [480, 270],
            key: "live",
        }
    }

    /// Without a graphics card, as on GitHub, growing for long takes many minutes. There, only
    /// `ferrofluid_is_kept_when_frozen_resized_or_switched_away` runs.
    fn is_slow(&self) -> bool {
        let slow = !self.engine.has_graphics_card();
        if slow {
            println!("skipped, as there is no graphics card");
        }
        slow
    }

    fn at(&mut self, secs: f32) -> Vec<u8> {
        self.params.gen_time = secs;
        let sources = [GpuSourceFrame {
            source_key: self.key.into(),
            visualizer: self.params.clone(),
            post_fx: GpuPostFxParams::default(),
            media_key: None,
        }];
        let [w, h] = self.size;
        let stage = GpuStageConfig::full_viewport(w, h);
        let surfaces = [GpuSurfaceQuad::full_stage(self.key)];
        self.engine
            .render_headless_rgba8(&sources, self.size, &surfaces, &stage)
            .expect("ferrofluid")
    }

    /// Plays from one second to the other and returns the last picture.
    fn play(&mut self, from: f32, to: f32, fps: f32) -> Vec<u8> {
        let frames = ((to - from) * fps).round() as u32;
        let mut last = Vec::new();
        for i in 1..=frames {
            last = self.at(from + i as f32 / fps);
        }
        last
    }
}

/// Average difference of the colors, 0 to 255.
fn apart(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f64 / a.len() as f64
}

/// Part of the picture that is orange dye.
fn dye(rgba: &[u8]) -> f64 {
    let bright = rgba
        .chunks(4)
        .filter(|p| p[0] > 70 && p[0].saturating_sub(p[2]) > 40)
        .count();
    bright as f64 / (rgba.len() / 4) as f64
}

#[test]
fn ferrofluid_grows_the_same_at_any_frame_rate() {
    let mut fluid = Fluid::new();
    if fluid.is_slow() {
        return;
    }
    fluid.params.music = [0.0, 0.3, 0.4, 0.0];
    fluid.at(0.0);
    // Each starts as a copy of the first one, as growing a new one takes long without a graphics card.
    let mut grow = |fps: f32| {
        fluid.key = match fps as u32 {
            20 => "slow",
            60 => "smooth",
            _ => "fast",
        };
        let start = fluid.at(0.0);
        (start, fluid.play(0.0, 1.0, fps))
    };
    let (start, smooth) = grow(60.0);
    let (_, slow) = grow(20.0);
    let (_, fast) = grow(144.0);
    let moved = apart(&start, &smooth);
    println!(
        "moved {moved:.2}, 20 fps {:.2}, 144 fps {:.2}",
        apart(&smooth, &slow),
        apart(&smooth, &fast)
    );
    assert!(moved > 5.0, "it only moved {moved}");
    assert!(apart(&smooth, &slow) < moved * 0.1);
    assert!(apart(&smooth, &fast) < moved * 0.1);
}

#[test]
fn ferrofluid_is_kept_when_frozen_resized_or_switched_away() {
    let mut fluid = Fluid::new();
    fluid.at(0.0);
    let before = fluid.play(0.0, 0.5, 60.0);
    assert!((0.2..0.9).contains(&dye(&before)), "dye {}", dye(&before));

    // Frozen: the clock stands still.
    for _ in 0..5 {
        assert_eq!(apart(&before, &fluid.at(0.5)), 0.0);
    }
    // Another size in between.
    fluid.size = [960, 540];
    fluid.at(0.5);
    fluid.size = [480, 270];
    assert_eq!(apart(&before, &fluid.at(0.5)), 0.0);
    // Another pattern for a while, and a clock that went on or started again meanwhile.
    for back_at in [30.0, 0.0] {
        fluid.params.gen_type = GpuGeneratorType::Plasma;
        fluid.play(0.5, 1.0, 10.0);
        fluid.params.gen_type = GpuGeneratorType::Ferrofluid;
        let back = apart(&before, &fluid.at(back_at));
        assert!(back < 0.5, "it changed by {back}");
    }
}

#[test]
fn ferrofluid_on_two_shapes_is_one_and_another_look_starts_as_its_copy() {
    let mut fluid = Fluid::new();
    if fluid.is_slow() {
        return;
    }
    fluid.at(0.0);
    let live = fluid.play(0.0, 1.0, 60.0);
    // Left and right half show the same look.
    let mut left = GpuSurfaceQuad::full_stage("live");
    left.inv_homography =
        solve_inv_homography_unit_quad([[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]]);
    let mut right = GpuSurfaceQuad::full_stage("live");
    right.inv_homography =
        solve_inv_homography_unit_quad([[0.5, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 1.0]]);
    let source = GpuSourceFrame {
        source_key: "live".into(),
        visualizer: fluid.params.clone(),
        post_fx: GpuPostFxParams::default(),
        media_key: None,
    };
    let stage = GpuStageConfig::full_viewport(480, 270);
    let both = fluid
        .engine
        .render_headless_rgba8(&[source], [480, 270], &[left, right], &stage)
        .expect("two shapes");
    let mut most = 0;
    for y in 0..270 {
        for x in 0..240 {
            let (a, b) = (pixel_at(&both, 480, x, y), pixel_at(&both, 480, x + 240, y));
            most = most.max((0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap());
        }
    }
    assert!(most <= 2, "the shapes differ by {most}");

    fluid.key = "scene:other";
    let other = apart(&live, &fluid.at(1.0));
    assert!(other < 0.5, "the other look differs by {other}");
}

#[test]
fn the_magnet_pulls_black_fluid_where_it_is_held() {
    // Average light around a place of the picture.
    let light = |rgba: &[u8], at: [f32; 2]| {
        let (x, y) = ((at[0] * 480.0) as u32, (at[1] * 270.0) as u32);
        let mut sum = 0;
        for y in y - 7..y + 7 {
            for x in x - 7..x + 7 {
                sum += u32::from(pixel_at(rgba, 480, x, y)[0]);
            }
        }
        f64::from(sum) / 196.0
    };
    let plain = |_: &mut GpuVisualizerParams| {};
    let turned = |p: &mut GpuVisualizerParams| {
        (p.scale, p.rotation, p.translate_x, p.translate_y) = (1.6, 0.7, 30.0, -20.0);
    };
    let mirrored = |p: &mut GpuVisualizerParams| {
        (p.sym_enabled, p.sym_slices, p.rotation) = (true, 6.0, 0.4);
    };
    let repeated = |p: &mut GpuVisualizerParams| {
        (p.tiling_type, p.tiling_scale) = (GpuTilingType::P1, 2.0);
    };
    type Change<'a> = &'a dyn Fn(&mut GpuVisualizerParams);
    let looks: [(&str, Change<'_>); 4] = [
        ("plain", &plain),
        ("turned", &turned),
        ("mirrored", &mirrored),
        ("repeated", &repeated),
    ];
    let mut fluid = Fluid::new();
    if fluid.is_slow() {
        return;
    }
    // Without the mound and the spikes, so that all black comes from the magnet.
    fluid.params.gen_own = [0.0, 0.0, 0.0, 0.0];
    fluid.at(0.0);
    let unchanged = fluid.params.clone();
    for (name, change) in looks {
        // Starts as a copy of the first one.
        fluid.key = name;
        fluid.params = unchanged.clone();
        change(&mut fluid.params);
        let held = [0.67, 0.36];
        let before = fluid.at(0.0);
        fluid.params.pointer = Some(held);
        let during = fluid.play(0.0, 1.0, 60.0);
        let under = light(&during, held);
        let (free, pulled) = (dye(&before), dye(&during));
        println!("{name}: light under the magnet {under:.0}, dye {free:.2} to {pulled:.2}");
        assert!(under < 12.0, "{name}: {under}");
        assert!(pulled < free - 0.01, "{name}: {free} to {pulled}");
        if name == "plain" {
            // The maze closes again.
            fluid.params.pointer = None;
            let after = fluid.play(1.0, 9.0, 30.0);
            assert!(dye(&after) > pulled + 0.004, "dye {}", dye(&after));
            assert!(light(&after, held) > 25.0, "{}", light(&after, held));
        }
    }
}

/// Parts of the picture that are blue, green and pink.
fn inks(rgba: &[u8]) -> [f64; 3] {
    let mut count = [0; 3];
    for p in rgba.chunks(4) {
        let [r, g, b] = [p[0], p[1], p[2]].map(i32::from);
        if b > 90 && b > r + 40 && b > g + 40 {
            count[0] += 1;
        } else if g > 90 && g > r + 40 && g > b + 40 {
            count[1] += 1;
        } else if r > 110 && r > g + 60 && b > g {
            count[2] += 1;
        }
    }
    count.map(|n| f64::from(n) / (rgba.len() / 4) as f64)
}

#[test]
fn ferro_ink_grows_in_three_colors_and_goes_on_moving() {
    let mut ink = Fluid::new();
    if ink.is_slow() {
        return;
    }
    ink.params.gen_type = GpuGeneratorType::FerroInk;
    ink.params.gen_param1 = 35.0;
    ink.params.gen_own = [0.0; 4];
    let start = ink.at(0.0);
    let inks = inks(&start);
    println!("blue, green, pink {inks:.2?}");
    assert!(inks.iter().all(|part| *part > 0.03), "{inks:?}");
    let later = ink.play(0.0, 2.0, 30.0);
    assert!(apart(&start, &later) > 3.0, "it stands still");
    // Frozen: the clock stands still.
    assert_eq!(apart(&later, &ink.at(2.0)), 0.0);
    // A new palette shows at once, also while frozen, and on the same shapes.
    ink.params.gen_own[0] = 3.0;
    assert!(apart(&later, &ink.at(2.0)) > 8.0, "the palette waits");
    ink.params.gen_own[0] = 0.0;
    assert_eq!(apart(&later, &ink.at(2.0)), 0.0);
    // Another look with it goes on from the same ink.
    ink.key = "other";
    assert_eq!(apart(&later, &ink.at(2.0)), 0.0);
}

#[test]
fn ferro_ink_moves_the_same_at_any_frame_rate() {
    let at_fps = |fps| {
        let mut ink = Fluid::new();
        if ink.is_slow() {
            return None;
        }
        ink.params.gen_type = GpuGeneratorType::FerroInk;
        ink.params.gen_param1 = 35.0;
        ink.at(0.0);
        Some(ink.play(0.0, 2.0, fps))
    };
    if let (Some(slow), Some(fast)) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        assert!(off < 0.5, "{off:.2} apart");
    }
}

/// The app draws with DirectX, and the other tests with what the computer likes best.
/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn ferro_ink_looks_the_same_with_directx() {
    let mut ink = Fluid::new();
    if ink.is_slow() {
        return;
    }
    ink.params.gen_type = GpuGeneratorType::FerroInk;
    ink.params.gen_param1 = 35.0;
    ink.params.gen_own = [0.0; 4];
    let usual = ink.at(0.0);
    ink.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let directx = ink.at(0.0);
    let off = (usual.chunks(4).zip(directx.chunks(4)))
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 60))
        .count();
    // Bubbles push each other, so rounding sets a few of them elsewhere. All else is the same.
    let off = off as f64 / (usual.len() / 4) as f64;
    println!("{off:.3} of the pixels differ");
    assert!(off < 0.03, "{off:.3} of the pixels differ");
}

#[test]
fn every_palette_of_ferro_ink_has_its_own_colors() {
    let mut ink = Fluid::new();
    if ink.is_slow() {
        return;
    }
    ink.params.gen_type = GpuGeneratorType::FerroInk;
    ink.params.gen_param1 = 35.0;
    let pictures = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(|palette| {
        ink.params.gen_own[0] = palette;
        ink.at(0.0)
    });
    for (i, a) in pictures.iter().enumerate() {
        for (n, b) in pictures.iter().enumerate().skip(i + 1) {
            assert!(apart(a, b) > 8.0, "palettes {i} and {n} look alike");
        }
    }
    // Halfway from one to the next is a mix of both.
    ink.params.gen_own[0] = 0.5;
    let between = ink.at(0.0);
    let whole = apart(&pictures[0], &pictures[1]);
    assert!(apart(&pictures[0], &between) < whole * 0.6);
    assert!(apart(&pictures[1], &between) < whole * 0.6);
}

/// As long as a whole set, at ten times the speed. Takes about a minute.
#[test]
#[ignore = "slow"]
fn ferro_ink_keeps_its_colors_for_45_minutes() {
    let mut ink = Fluid::new();
    ink.params.gen_type = GpuGeneratorType::FerroInk;
    ink.params.gen_param1 = 35.0;
    ink.params.gen_own = [0.0; 4];
    ink.at(0.0);
    let mut t: f32 = 0.0;
    for minute in 1..=45 {
        for _ in 0..60 * 15 {
            t += 1.0 / 15.0;
            let beat = (t * 2.0).fract();
            let mids = 0.35 + 0.35 * (t * 0.9).sin().abs();
            ink.params.music = [0.0, 0.25 + 0.6 * (-beat * 3.0).exp(), mids, 0.0];
            ink.size = [64, 36];
            ink.at(t);
        }
        if minute % 9 == 0 {
            ink.size = [480, 270];
            let picture = ink.at(t);
            let inks = inks(&picture);
            println!("minute {minute}: blue, green, pink {inks:.2?}");
            assert!(inks.iter().all(|part| *part > 0.03), "{inks:?}");
            // About a third is black. More would mean that the ink runs out.
            let empty = picture
                .chunks(4)
                .filter(|p| p[..3].iter().all(|c| *c < 24))
                .count();
            let empty = empty as f64 / (picture.len() / 4) as f64;
            println!("    {empty:.2} is black");
            assert!(
                (0.2..0.45).contains(&empty),
                "{empty:.2} of the picture is empty"
            );
        }
    }
}

/// As long as a whole set, at ten times the speed. Takes about a minute.
#[test]
#[ignore = "slow"]
fn ferrofluid_still_looks_right_after_45_minutes() {
    let mut fluid = Fluid::new();
    let start = dye(&fluid.at(0.0));
    let mut t: f32 = 0.0;
    let mut last = Vec::new();
    for minute in 1..=45 {
        for _ in 0..60 * 8 {
            t += 0.125;
            let beat = (t * 2.0).fract();
            let mids = 0.35 + 0.35 * (t * 0.9).sin().abs();
            fluid.params.music = [0.0, 0.25 + 0.6 * (-beat * 3.0).exp(), mids, 0.0];
            fluid.size = [64, 36];
            fluid.at(t);
        }
        if minute % 9 == 0 {
            fluid.size = [480, 270];
            let now = fluid.at(t);
            let moved = if last.is_empty() {
                99.0
            } else {
                apart(&last, &now)
            };
            println!(
                "minute {minute}: dye {:.2} (first {start:.2}), moved {moved:.1}",
                dye(&now)
            );
            assert!((start - 0.2..start + 0.2).contains(&dye(&now)));
            assert!(moved > 5.0, "it stands still");
            last = now;
        }
    }
}

#[test]
fn a_still_of_ferrofluid_is_grown_and_leaves_the_live_one_alone() {
    let source = |key: &str, secs: f32| GpuSourceFrame {
        source_key: key.into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::Ferrofluid,
            gen_param2: 45.0,
            gen_time: secs,
            ..Default::default()
        },
        post_fx: GpuPostFxParams::default(),
        media_key: None,
    };
    let read = |engine: &mut GpuEngine| loop {
        if let Some(pixels) = engine.take_still() {
            return pixels;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    // Two stills of the same settings, the second while others were drawn in between.
    let mut fluid = Fluid::new();
    if fluid.is_slow() {
        return;
    }
    let with_still = {
        fluid.at(0.0);
        let mut stills = Vec::new();
        for _ in 0..2 {
            let mut frames = 0;
            while !fluid
                .engine
                .draw_still(&source(STILL_KEY, 20.0), frames == 0)
            {
                assert!(fluid.engine.take_still().is_none());
                frames += 1;
                assert!(frames < 200, "it never finishes");
            }
            assert!(frames > 10, "all steps at once would stop the live picture");
            stills.push(read(&mut fluid.engine));
        }
        assert_eq!(
            stills[0].len(),
            (STILL_SIZE[0] * STILL_SIZE[1] * 4) as usize
        );
        assert_eq!(apart(&stills[0], &stills[1]), 0.0);
        let (mean, darkest, brightest) = luma_stats(&stills[0]);
        println!("still: mean {mean:.1}, from {darkest} to {brightest}");
        assert!(brightest > 100 && darkest < 40);
        assert!(dye(&stills[0]) > 0.02, "no dye, so it has not grown");

        // The look on screen is drawn as it is there, at once.
        assert!(fluid.engine.draw_still(&source("live", 0.0), true));
        assert_eq!(read(&mut fluid.engine).len(), stills[0].len());
        fluid.play(0.0, 0.5, 60.0)
    };
    let mut alone = Fluid::new();
    alone.at(0.0);
    assert_eq!(apart(&with_still, &alone.play(0.0, 0.5, 60.0)), 0.0);
}

#[test]
fn ferro_ink_hears_the_music() {
    let after = |music: [f32; 4]| {
        let mut ink = Fluid::new();
        if ink.is_slow() {
            return None;
        }
        ink.params.gen_type = GpuGeneratorType::FerroInk;
        ink.params.gen_param1 = 35.0;
        ink.at(0.0);
        ink.params.music = music;
        let heard = ink.play(0.0, 1.0, 30.0);
        // Frozen, it does not hear anything.
        ink.params.music = [1.0; 4];
        assert_eq!(apart(&heard, &ink.at(1.0)), 0.0);
        Some(heard)
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    let black = |picture: &[u8]| {
        let black = picture.chunks(4).filter(|p| p[..3].iter().all(|c| *c < 24));
        black.count() as f64 / (picture.len() / 4) as f64
    };
    for (band, music, least) in [
        ("bass", [0.9, 0.9, 0.0, 0.0], 5.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 3.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.3),
    ] {
        let heard = after(music).expect("a graphics card");
        let off = apart(&quiet, &heard);
        // Ink swells here and pinches off there, so the picture as a whole does not pump.
        let more = (black(&heard) - black(&quiet)).abs();
        println!("{band}: {off:.2} apart, black changes by {more:.3}");
        assert!(off > least, "{band}: only {off:.2} apart");
        assert!(more < 0.1, "{band}: black changes by {more:.3}");
    }
}

/// Liquid Light, or `None` without a graphics card.
fn liquid_light() -> Option<Fluid> {
    let mut liquid = Fluid::new();
    if liquid.is_slow() {
        return None;
    }
    liquid.params.gen_type = GpuGeneratorType::LightShow;
    liquid.params.gen_param2 = 50.0;
    Some(liquid)
}

#[test]
fn liquid_light_goes_on_where_it_was_and_drifts_without_music() {
    let Some(mut liquid) = liquid_light() else {
        return;
    };
    let start = liquid.at(0.0);
    let later = liquid.play(0.0, 2.0, 30.0);
    assert!(apart(&start, &later) > 3.0, "it stands still");
    // Frozen, also when the music goes on.
    liquid.params.music = [1.0; 4];
    assert_eq!(apart(&later, &liquid.at(2.0)), 0.0);
    // The number of bubbles shows at once, and it comes back the same.
    liquid.params.gen_param2 = 0.0;
    assert!(apart(&later, &liquid.at(2.0)) > 1.0, "the bubbles wait");
    liquid.params.gen_param2 = 50.0;
    assert_eq!(apart(&later, &liquid.at(2.0)), 0.0);
    // Another size, and another pattern in between.
    liquid.size = [320, 180];
    liquid.at(2.0);
    liquid.size = [480, 270];
    liquid.params.gen_type = GpuGeneratorType::Plasma;
    liquid.at(2.0);
    liquid.params.gen_type = GpuGeneratorType::LightShow;
    assert_eq!(apart(&later, &liquid.at(2.0)), 0.0);
    // Another look with it goes on from the same liquid, with and without another step.
    liquid.key = "other";
    assert_eq!(apart(&later, &liquid.at(2.0)), 0.0);
    liquid.params.music = [0.0; 4];
    let other = liquid.play(2.0, 2.5, 60.0);
    liquid.key = "live";
    liquid.at(2.0);
    let first = liquid.play(2.0, 2.5, 60.0);
    let off = apart(&first, &other);
    assert!(off < 0.01, "a copy goes its own way: {off:.3}");
}

#[test]
fn liquid_light_moves_the_same_at_any_frame_rate() {
    let at_fps = |fps| {
        let mut liquid = liquid_light()?;
        let mut last = liquid.at(0.0);
        for i in 1..=(1.5 * fps) as u32 {
            let t: f32 = i as f32 / fps;
            // One soft hit.
            let bass = (t * 4.0).sin().max(0.0) * f32::from(t < 0.75);
            liquid.params.music = [bass, bass, 0.5 * bass, 0.0];
            last = liquid.at(t);
        }
        Some(last)
    };
    if let (Some(slow), Some(fast)) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        println!("{off:.2} apart");
        assert!(off < 3.0, "{off:.2} apart");
    }
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn liquid_light_looks_the_same_with_directx() {
    let Some(mut liquid) = liquid_light() else {
        return;
    };
    let usual = liquid.at(0.0);
    liquid.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let directx = liquid.at(0.0);
    let off = (usual.chunks(4).zip(directx.chunks(4)))
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 60))
        .count();
    let off = off as f64 / (usual.len() / 4) as f64;
    println!("{off:.3} of the pixels differ");
    assert!(off < 0.03, "{off:.3} of the pixels differ");
}

#[test]
fn liquid_light_hears_the_music() {
    let after = |music: [f32; 4]| {
        let mut liquid = liquid_light()?;
        liquid.at(0.0);
        liquid.play(0.0, 1.0, 30.0);
        liquid.params.music = music;
        Some(liquid.play(1.0, 1.4, 30.0))
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    for (band, music, least) in [
        ("bass", [0.9, 0.9, 0.0, 0.0], 8.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 1.5),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.1),
    ] {
        let off = apart(&quiet, &after(music).expect("a graphics card"));
        println!("{band}: {off:.2} apart");
        assert!(off > least, "{band}: only {off:.2} apart");
    }
}

/// How much of the picture flashes more than three times in the worst second. A flash is when a place
/// gets brighter and darker again by a tenth of white or more, as in the web guidelines (WCAG 2.3.1).
/// Those allow it on up to a quarter of what one looks at.
fn flashing(frames: &[Vec<u8>], fps: usize) -> f64 {
    let light = |p: &[u8]| {
        let [r, g, b] = [p[0], p[1], p[2]].map(|c| (f64::from(c) / 255.0).powf(2.2));
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let places = frames[0].len() / 4;
    // For each place, the frames where the light has turned.
    let turns: Vec<Vec<usize>> = (0..places)
        .map(|place| {
            let at = |frame: &[u8]| light(&frame[place * 4..]);
            let mut turns = Vec::new();
            let (mut low, mut high) = (at(&frames[0]), at(&frames[0]));
            let mut rising = None;
            for (i, frame) in frames.iter().enumerate() {
                let now = at(frame);
                (low, high) = (low.min(now), high.max(now));
                if rising != Some(true) && now - low >= 0.1 {
                    turns.push(i);
                    (rising, high) = (Some(true), now);
                } else if rising != Some(false) && high - now >= 0.1 {
                    turns.push(i);
                    (rising, low) = (Some(false), now);
                }
            }
            turns
        })
        .collect();
    (0..frames.len().saturating_sub(fps))
        .map(|from| {
            let second = from..from + fps;
            let flashes = turns
                .iter()
                .filter(|turns| turns.iter().filter(|turn| second.contains(turn)).count() / 2 > 3);
            flashes.count() as f64 / places as f64
        })
        .fold(0.0, f64::max)
}

#[test]
fn flashes_are_counted() {
    let blinks = |per_sec: usize| {
        let frames: Vec<Vec<u8>> = (0..90)
            .map(|i| {
                vec![
                    if (i * per_sec * 2 / 30).is_multiple_of(2) {
                        40
                    } else {
                        220
                    };
                    16
                ]
            })
            .collect();
        flashing(&frames, 30)
    };
    assert_eq!([2, 5, 10].map(blinks), [0.0, 1.0, 1.0]);
}

#[test]
fn liquid_light_does_not_flash_to_fast_bass() {
    const FPS: usize = 30;
    let kicks = |per_sec: f32| move |t: f32| (-(t * per_sec).fract() / per_sec * 9.0).exp();
    let strobe = |t: f32| f32::from((t * 5.0).fract() < 0.5);
    type Bass<'a> = &'a dyn Fn(f32) -> f32;
    let songs: [(&str, Bass<'_>, f32); 4] = [
        ("140 beats a minute", &kicks(140.0 / 60.0), 1.0),
        ("8 kicks a second", &kicks(8.0), 1.0),
        ("on and off 5 times a second", &strobe, 1.0),
        ("the same at full speed", &strobe, 4.0),
    ];
    for (name, bass, pace) in songs {
        let Some(mut liquid) = liquid_light() else {
            return;
        };
        liquid.size = [64, 36];
        liquid.params.gen_pace = pace;
        liquid.at(0.0);
        let frames: Vec<_> = (1..=FPS * 5)
            .map(|i| {
                let t = i as f32 / FPS as f32;
                let bass = bass(t);
                let highs = bass;
                liquid.params.music = [bass, bass, 0.5, highs];
                liquid.at(t * pace)
            })
            .collect();
        let part = flashing(&frames, FPS);
        println!("{name}: {:.1}% flashes", part * 100.0);
        assert!(part < 0.15, "{name}: {part:.2} of the picture flashes");
    }
}

/// As long as a whole set. Takes up to twenty minutes, as every step counts.
#[test]
#[ignore = "slow"]
fn liquid_light_still_looks_right_after_45_minutes() {
    let mut liquid = liquid_light().expect("a graphics card");
    let oil = |picture: &[u8]| {
        let red = (picture.chunks(4)).filter(|p| p[0] > 120 && p[0] > p[1].saturating_add(70));
        red.count() as f64 / (picture.len() / 4) as f64
    };
    liquid.at(0.0);
    let mut last = Vec::new();
    for i in 1..=45 * 60 * 20 {
        let t = i as f32 / 20.0;
        // Louder and quieter parts, and a break now and then.
        let loud = if (t / 60.0) as u32 % 9 == 8 { 0.0 } else { 1.0 };
        let beat = (t * 2.0).fract();
        let mids = 0.35 + 0.35 * (t * 0.9).sin();
        let bass = (-beat * 4.5).exp() * (0.7 + 0.3 * (t * 0.05).sin());
        liquid.params.music = [bass * loud, bass * loud, mids * loud, 0.0];
        liquid.size = [64, 36];
        let is_checked = i % (5 * 60 * 20) == 0;
        if is_checked {
            liquid.size = [480, 270];
        }
        let picture = liquid.at(t);
        if is_checked {
            let oil = oil(&picture);
            println!("minute {:.0}: {oil:.2} is oil", t / 60.0);
            assert!((0.12..0.85).contains(&oil), "{oil:.2} is oil");
            assert!(
                last.is_empty() || apart(&last, &picture) > 8.0,
                "it stands still"
            );
            if let Ok(folder) = std::env::var("LIQUID_PICTURES") {
                let name = format!("{folder}/minute-{:02.0}.png", t / 60.0);
                image::save_buffer(name, &picture, 480, 270, image::ColorType::Rgba8).unwrap();
            }
            last = picture;
        }
    }
}

/// Filament, or `None` without a graphics card.
fn filament() -> Option<Fluid> {
    let mut threads = Fluid::new();
    if threads.is_slow() {
        return None;
    }
    threads.params.gen_type = GpuGeneratorType::Filament;
    threads.params.gen_param2 = 50.0;
    Some(threads)
}

/// Kick, bass, mids and highs of a made-up song with 120 beats a minute.
fn song(t: f32) -> [f32; 4] {
    let bass = (-(t * 2.0).fract() * 4.5).exp();
    let highs = (-(t * 4.0 + 0.5).fract() * 6.0).exp();
    [bass, bass, 0.35 + 0.3 * (t * 0.9).sin(), 0.8 * highs]
}

#[test]
fn filament_goes_on_where_it_was_when_frozen_resized_or_switched_away() {
    let Some(mut threads) = filament() else {
        return;
    };
    let start = threads.at(0.0);
    let later = threads.play(0.0, 2.0, 30.0);
    assert!(apart(&start, &later) > 3.0, "it stands still");
    // Frozen, also when the music goes on.
    threads.params.music = [1.0; 4];
    assert_eq!(apart(&later, &threads.at(2.0)), 0.0);
    // Another size, a 4K output, and another pattern in between.
    threads.size = [320, 180];
    threads.at(2.0);
    threads.size = [3840, 2160];
    threads.at(2.0);
    threads.size = [480, 270];
    threads.params.gen_type = GpuGeneratorType::Plasma;
    threads.at(2.0);
    threads.params.gen_type = GpuGeneratorType::Filament;
    assert_eq!(apart(&later, &threads.at(2.0)), 0.0);
    // Another look with it goes on from the same threads.
    threads.key = "other";
    assert_eq!(apart(&later, &threads.at(2.0)), 0.0);
    threads.params.music = [0.0; 4];
    let other = threads.play(2.0, 2.5, 60.0);
    threads.key = "live";
    threads.at(2.0);
    let first = threads.play(2.0, 2.5, 60.0);
    let off = apart(&first, &other);
    assert!(off < 0.01, "a copy goes its own way: {off:.3}");
}

#[test]
fn filament_moves_the_same_at_any_frame_rate() {
    let at_fps = |fps: f32| {
        let mut threads = filament()?;
        let mut last = threads.at(0.0);
        for i in 1..=(1.5 * fps) as u32 {
            let t = i as f32 / fps;
            // One soft hit.
            let bass = (t * 4.0).sin().max(0.0) * f32::from(t < 0.75);
            threads.params.music = [bass, bass, 0.5 * bass, 0.0];
            last = threads.at(t);
        }
        Some(last)
    };
    if let (Some(slow), Some(fast)) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        println!("{off:.2} apart");
        assert!(off < 3.0, "{off:.2} apart");
    }
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn filament_looks_the_same_with_directx() {
    let Some(mut threads) = filament() else {
        return;
    };
    let usual = threads.at(0.0);
    threads.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let off = apart(&usual, &threads.at(0.0));
    println!("{off:.3} apart");
    assert!(off < 0.5, "{off:.3} apart");
}

#[test]
fn filament_hears_the_music() {
    let after = |music: [f32; 4]| {
        let mut threads = filament()?;
        threads.at(0.0);
        threads.play(0.0, 0.5, 30.0);
        threads.params.music = music;
        Some(threads.play(0.5, 1.2, 30.0))
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    for (band, music, least) in [
        ("bass", [0.9, 0.9, 0.0, 0.0], 4.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 3.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.7),
    ] {
        let off = apart(&quiet, &after(music).expect("a graphics card"));
        println!("{band}: {off:.2} apart");
        assert!(off > least, "{band}: only {off:.2} apart");
    }
}

#[test]
fn filament_does_not_flash_to_fast_music() {
    const FPS: usize = 30;
    let strobe = |t: f32| [f32::from((t * 5.0).fract() < 0.5); 4];
    type Music<'a> = &'a dyn Fn(f32) -> [f32; 4];
    let songs: [(&str, Music<'_>, f32); 3] = [
        ("120 beats a minute", &song, 1.0),
        ("on and off 5 times a second", &strobe, 1.0),
        ("the same at full speed", &strobe, 4.0),
    ];
    for (name, music, pace) in songs {
        let Some(mut threads) = filament() else {
            return;
        };
        threads.size = [64, 36];
        // As full as it gets.
        (threads.params.gen_param1, threads.params.gen_param2) = (100.0, 100.0);
        threads.params.gen_pace = pace;
        threads.at(0.0);
        let frames: Vec<_> = (1..=FPS * 5)
            .map(|i| {
                let t = i as f32 / FPS as f32;
                threads.params.music = music(t);
                threads.at(t * pace)
            })
            .collect();
        let part = flashing(&frames, FPS);
        println!("{name}: {:.1}% flashes", part * 100.0);
        assert!(part < 0.15, "{name}: {part:.2} of the picture flashes");
    }
}

/// As long as a whole set, at its fullest.
#[test]
#[ignore = "takes a few minutes"]
fn filament_keeps_black_black_for_45_minutes() {
    let mut threads = filament().expect("a graphics card");
    (threads.params.gen_param1, threads.params.gen_param2) = (100.0, 100.0);
    threads.size = [160, 90];
    threads.at(0.0);
    for i in 1..=45 * 60 * 10 {
        let t = i as f32 / 10.0;
        threads.params.music = song(t);
        let picture = threads.at(t);
        if i % (5 * 60 * 10) == 0 {
            let pixels = picture.len() as f64 / 4.0;
            let part =
                |f: fn(&[u8]) -> bool| picture.chunks(4).filter(|p| f(p)).count() as f64 / pixels;
            let dark = part(|p| p[..3].iter().all(|c| *c < 24));
            let white = part(|p| p[..3].iter().all(|c| *c > 200));
            let (mean, ..) = luma_stats(&picture);
            println!(
                "minute {:.0}: mean {mean:.1}, {dark:.2} dark, {white:.3} white",
                t / 60.0
            );
            assert!(dark > 0.08 && white < 0.05 && (3.0..90.0).contains(&mean));
        }
    }
    // The look is chosen again with nothing left behind: bare threads on pure black.
    threads.params.gen_param2 = 0.0;
    threads.params.music = [0.0; 4];
    let bare = threads.play(2700.0, 2725.0, 10.0);
    let black = bare.chunks(4).filter(|p| p[..3] == [0; 3]).count() as f64;
    assert!(
        black / (bare.len() as f64 / 4.0) > 0.5,
        "the old light stays"
    );
}

/// Writes pictures and a clip with a made-up song, to look at. Needs ffmpeg.
#[test]
#[ignore = "only draws pictures, into the folder FILAMENT_PICTURES"]
fn filament_pictures() {
    use std::io::Write;
    let folder = std::env::var("FILAMENT_PICTURES").expect("FILAMENT_PICTURES");
    let mut threads = filament().expect("a graphics card");
    threads.size = [1920, 1080];
    threads.at(0.0);
    let args = "-v error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 30 -i - -c:v libx264 -crf 16 \
                -pix_fmt yuv420p -movflags +faststart";
    let mut film = std::process::Command::new("ffmpeg")
        .args(args.split_whitespace())
        .arg(format!("{folder}/music.mp4"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("ffmpeg");
    for i in 1..=30 * 12 {
        let t = i as f32 / 30.0;
        // Four seconds of silence first.
        threads.params.music = if t < 4.0 { [0.0; 4] } else { song(t) };
        let picture = threads.at(t);
        film.stdin.as_mut().unwrap().write_all(&picture).unwrap();
    }
    drop(film.stdin.take());
    assert!(film.wait().unwrap().success());
    for (name, complexity, silk) in [
        ("few", 0.0, 50.0),
        ("half", 50.0, 50.0),
        ("full", 100.0, 50.0),
        ("bare", 50.0, 0.0),
        ("silky", 50.0, 100.0),
    ] {
        (threads.params.gen_param1, threads.params.gen_param2) = (complexity, silk);
        threads.params.music = [0.0; 4];
        threads.engine.forget_growth();
        threads.at(0.0);
        let picture = threads.play(0.0, 6.0, 30.0);
        let [w, h] = threads.size;
        let path = format!("{folder}/{name}.png");
        image::save_buffer(path, &picture, w, h, image::ColorType::Rgba8).unwrap();
    }
}

/// Under the Bark, or `None` without a graphics card.
fn bark() -> Option<Fluid> {
    let mut wood = Fluid::new();
    if wood.is_slow() {
        return None;
    }
    wood.params.gen_type = GpuGeneratorType::Bark;
    wood.params.gen_param2 = 50.0;
    Some(wood)
}

#[test]
fn bark_goes_on_where_it_was_when_frozen_resized_or_switched_away() {
    let Some(mut wood) = bark() else {
        return;
    };
    let start = wood.at(0.0);
    let later = wood.play(0.0, 4.0, 30.0);
    let moved = apart(&start, &later);
    println!("moved {moved:.2}");
    assert!(moved > 1.0, "it stands still");
    // Frozen, also when the music goes on.
    wood.params.music = [1.0; 4];
    assert_eq!(apart(&later, &wood.at(4.0)), 0.0);
    // Another size, a 4K output, and another pattern in between.
    wood.size = [320, 180];
    wood.at(4.0);
    wood.size = [3840, 2160];
    wood.at(4.0);
    wood.size = [480, 270];
    wood.params.gen_type = GpuGeneratorType::Plasma;
    wood.at(4.0);
    wood.params.gen_type = GpuGeneratorType::Bark;
    assert_eq!(apart(&later, &wood.at(4.0)), 0.0);
    // Another look with it goes on from the same wood.
    wood.key = "other";
    assert_eq!(apart(&later, &wood.at(4.0)), 0.0);
}

#[test]
fn bark_grows_the_same_at_any_frame_rate() {
    let at_fps = |fps: f32| {
        let mut wood = bark()?;
        let start = wood.at(0.0);
        let mut last = Vec::new();
        for i in 1..=(3.0 * fps) as u32 {
            let t = i as f32 / fps;
            // One soft hit.
            let bass = (t * 4.0).sin().max(0.0) * f32::from(t < 0.75);
            wood.params.music = [bass, bass, 0.5 * bass, 0.5 * bass];
            last = wood.at(t);
        }
        Some((apart(&start, &last), last))
    };
    if let (Some((moved, slow)), Some((_, fast))) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        println!("moved {moved:.2}, {off:.2} apart");
        assert!(off < moved * 0.15, "{off:.2} apart");
    }
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn bark_looks_the_same_with_directx() {
    let Some(mut wood) = bark() else {
        return;
    };
    let usual = wood.at(0.0);
    wood.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let off = apart(&usual, &wood.at(0.0));
    println!("{off:.3} apart");
    assert!(off < 0.5, "{off:.3} apart");
}

#[test]
fn bark_hears_the_music() {
    let after = |music: [f32; 4]| {
        let mut wood = bark()?;
        wood.at(0.0);
        wood.params.music = music;
        Some(wood.play(0.0, 1.0, 30.0))
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    for (band, music, least) in [
        ("bass", [0.9, 0.9, 0.0, 0.0], 3.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 1.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.2),
    ] {
        let off = apart(&quiet, &after(music).expect("a graphics card"));
        println!("{band}: {off:.2} apart");
        assert!(off > least, "{band}: only {off:.2} apart");
    }
}

#[test]
fn bark_does_not_flash_to_fast_music() {
    const FPS: usize = 30;
    let strobe = |t: f32| [f32::from((t * 5.0).fract() < 0.5); 4];
    type Music<'a> = &'a dyn Fn(f32) -> [f32; 4];
    let songs: [(&str, Music<'_>, f32); 3] = [
        ("120 beats a minute", &song, 1.0),
        ("on and off 5 times a second", &strobe, 1.0),
        ("the same at full speed", &strobe, 4.0),
    ];
    for (name, music, pace) in songs {
        let Some(mut wood) = bark() else {
            return;
        };
        wood.size = [64, 36];
        // As full as it gets.
        (wood.params.gen_param1, wood.params.gen_param2) = (100.0, 100.0);
        wood.params.gen_pace = pace;
        wood.at(0.0);
        let frames: Vec<_> = (1..=FPS * 5)
            .map(|i| {
                let t = i as f32 / FPS as f32;
                wood.params.music = music(t);
                wood.at(t * pace)
            })
            .collect();
        let part = flashing(&frames, FPS);
        println!("{name}: {:.1}% flashes", part * 100.0);
        assert!(part < 0.15, "{name}: {part:.2} of the picture flashes");
    }
}

/// As long as a whole set, at both ends of Complexity.
#[test]
#[ignore = "takes a few minutes"]
fn bark_stays_alive_for_45_minutes() {
    for complexity in [0.0, 100.0] {
        let mut wood = bark().expect("a graphics card");
        wood.params.gen_param1 = complexity;
        wood.size = [160, 90];
        let mut last = wood.at(0.0);
        for i in 1..=45 * 60 * 10 {
            let t = i as f32 / 10.0;
            wood.params.music = song(t);
            let picture = wood.at(t);
            if i % (5 * 60 * 10) == 0 {
                let (mean, ..) = luma_stats(&picture);
                let moved = apart(&last, &picture);
                println!(
                    "{complexity}, minute {:.0}: mean {mean:.1}, moved {moved:.1}",
                    t / 60.0
                );
                assert!((12.0..110.0).contains(&mean) && moved > 4.0);
                last = picture;
            }
        }
    }
}

/// Writes pictures at each end of the faders, to look at.
#[test]
#[ignore = "only draws pictures, into the folder BARK_PICTURES"]
fn bark_pictures() {
    let folder = std::env::var("BARK_PICTURES").expect("BARK_PICTURES");
    let mut wood = bark().expect("a graphics card");
    wood.size = [1920, 1080];
    for (name, complexity, ruffles) in [
        ("middle", 50.0, 50.0),
        ("few", 0.0, 50.0),
        ("full", 100.0, 50.0),
        ("smooth", 50.0, 0.0),
        ("ruffled", 50.0, 100.0),
    ] {
        (wood.params.gen_param1, wood.params.gen_param2) = (complexity, ruffles);
        wood.params.music = [0.0; 4];
        wood.engine.forget_growth();
        wood.at(0.0);
        for i in 1..=30 * 8 {
            let t = i as f32 / 30.0;
            wood.params.music = song(t);
            wood.at(t);
        }
        let picture = wood.at(8.0);
        let [w, h] = wood.size;
        let path = format!("{folder}/{name}.png");
        image::save_buffer(path, &picture, w, h, image::ColorType::Rgba8).unwrap();
    }
}

/// Poi Flowers, or `None` without a graphics card.
fn poi() -> Option<Fluid> {
    let mut poi = Fluid::new();
    if poi.is_slow() {
        return None;
    }
    poi.params.gen_type = GpuGeneratorType::Poi;
    poi.params.gen_param2 = 50.0;
    poi.params.gen_own = [0.0; 4];
    Some(poi)
}

#[test]
fn poi_go_on_where_they_were_when_frozen_resized_or_switched_away() {
    let Some(mut poi) = poi() else {
        return;
    };
    let start = poi.at(0.0);
    let later = poi.play(0.0, 2.0, 30.0);
    let moved = apart(&start, &later);
    println!("moved {moved:.2}");
    assert!(moved > 3.0, "they stand still");
    // Frozen, also when the music goes on.
    poi.params.music = [1.0; 4];
    assert_eq!(apart(&later, &poi.at(2.0)), 0.0);
    // Another size, a 4K output, and another pattern in between.
    poi.size = [320, 180];
    poi.at(2.0);
    poi.size = [3840, 2160];
    poi.at(2.0);
    poi.size = [480, 270];
    poi.params.gen_type = GpuGeneratorType::Plasma;
    poi.at(2.0);
    poi.params.gen_type = GpuGeneratorType::Poi;
    assert_eq!(apart(&later, &poi.at(2.0)), 0.0);
    // Another look with it goes on from the same moment.
    poi.key = "other";
    assert_eq!(apart(&later, &poi.at(2.0)), 0.0);
    // Trail shows at once, also while frozen.
    poi.params.gen_param2 = 0.0;
    assert!(apart(&later, &poi.at(2.0)) > 5.0, "Trail waits");
}

#[test]
fn poi_move_the_same_at_any_frame_rate() {
    let at_fps = |fps: f32| {
        let mut poi = poi()?;
        let start = poi.at(0.0);
        let mut last = Vec::new();
        for i in 1..=(2.0 * fps) as u32 {
            let t = i as f32 / fps;
            // One soft hit.
            let kick = (t * 4.0).sin().max(0.0) * f32::from(t < 0.75);
            poi.params.music = [kick, kick, 0.5 * kick, 0.5 * kick];
            last = poi.at(t);
        }
        Some((apart(&start, &last), last))
    };
    if let (Some((moved, slow)), Some((_, fast))) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        println!("moved {moved:.2}, {off:.2} apart");
        assert!(off < moved * 0.15, "{off:.2} apart");
    }
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn poi_look_the_same_with_directx() {
    let Some(mut poi) = poi() else {
        return;
    };
    let usual = poi.at(0.0);
    poi.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let off = apart(&usual, &poi.at(0.0));
    println!("{off:.3} apart");
    assert!(off < 0.5, "{off:.3} apart");
}

#[test]
fn poi_hear_the_music() {
    let after = |music: [f32; 4]| {
        let mut poi = poi()?;
        poi.at(0.0);
        // Four notes a second. Highs only do something when they tick.
        for i in 1..=30 {
            let t = i as f32 / 30.0;
            poi.params.music = music.map(|band| band * (-(t * 4.0).fract() * 6.0).exp());
            poi.at(t);
        }
        Some(poi.at(1.0))
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    for (band, music, least) in [
        ("kick", [0.9, 0.9, 0.0, 0.0], 3.0),
        ("bass", [0.0, 0.9, 0.0, 0.0], 3.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 1.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.2),
    ] {
        let off = apart(&quiet, &after(music).expect("a graphics card"));
        println!("{band}: {off:.2} apart");
        assert!(off > least, "{band}: only {off:.2} apart");
    }
}

/// Every kind of light, with as many people as there can be.
#[test]
fn poi_do_not_flash_to_fast_music() {
    const FPS: usize = 30;
    let strobe = |t: f32| [f32::from((t * 5.0).fract() < 0.5); 4];
    type Music<'a> = &'a dyn Fn(f32) -> [f32; 4];
    let songs: [(&str, Music<'_>, f32); 3] = [
        ("120 beats a minute", &song, 1.0),
        ("on and off 5 times a second", &strobe, 1.0),
        ("the same at full speed", &strobe, 4.0),
    ];
    for light in 0..4 {
        for (name, music, pace) in songs {
            let Some(mut poi) = poi() else {
                return;
            };
            poi.size = [64, 36];
            (poi.params.gen_param1, poi.params.gen_param2) = (100.0, 100.0);
            poi.params.gen_own = [100.0, light as f32, 0.0, 0.0];
            poi.params.gen_pace = pace;
            poi.at(0.0);
            let frames: Vec<_> = (1..=FPS * 5)
                .map(|i| {
                    let t = i as f32 / FPS as f32;
                    poi.params.music = music(t);
                    poi.at(t * pace)
                })
                .collect();
            let part = flashing(&frames, FPS);
            println!("light {light}, {name}: {:.1}% flashes", part * 100.0);
            assert!(part < 0.15, "{name}: {part:.2} of the picture flashes");
        }
    }
}

/// As long as a whole set, with one person and with all of them.
#[test]
#[ignore = "takes a minute"]
fn poi_stay_alive_for_45_minutes() {
    for complexity in [0.0, 100.0] {
        let mut poi = poi().expect("a graphics card");
        poi.params.gen_param1 = complexity;
        poi.params.gen_own[0] = complexity;
        poi.size = [160, 90];
        let mut last = poi.at(0.0);
        for i in 1..=45 * 60 * 10 {
            let t = i as f32 / 10.0;
            poi.params.music = song(t);
            let picture = poi.at(t);
            if i % (5 * 60 * 10) == 0 {
                let (mean, ..) = luma_stats(&picture);
                let moved = apart(&last, &picture);
                println!(
                    "{complexity}, minute {:.0}: mean {mean:.1}, moved {moved:.1}",
                    t / 60.0
                );
                assert!((4.0..110.0).contains(&mean) && moved > 4.0);
                last = picture;
            }
        }
    }
}

/// Writes pictures at each end of the faders, to look at.
#[test]
#[ignore = "only draws pictures, into the folder POI_PICTURES"]
fn poi_pictures() {
    let folder = std::env::var("POI_PICTURES").expect("POI_PICTURES");
    let mut poi = poi().expect("a graphics card");
    poi.size = [1920, 1080];
    for (name, complexity, trail, orbit, light) in [
        ("middle", 50.0, 50.0, 0.0, 0.0),
        ("complexity-0", 0.0, 50.0, 0.0, 0.0),
        ("complexity-100", 100.0, 50.0, 0.0, 0.0),
        ("trail-0", 50.0, 0.0, 0.0, 0.0),
        ("trail-100", 50.0, 100.0, 0.0, 0.0),
        ("orbit-100", 50.0, 50.0, 100.0, 0.0),
        ("light-1-steady", 50.0, 50.0, 0.0, 1.0),
        ("light-2-blink", 50.0, 50.0, 0.0, 2.0),
        ("light-3-stutter", 50.0, 50.0, 0.0, 3.0),
        ("all-100", 100.0, 100.0, 100.0, 0.0),
    ] {
        (poi.params.gen_param1, poi.params.gen_param2) = (complexity, trail);
        poi.params.gen_own = [orbit, light, 0.0, 0.0];
        poi.params.music = [0.0; 4];
        poi.engine.forget_growth();
        poi.at(0.0);
        for i in 1..=30 * 8 {
            let t = i as f32 / 30.0;
            poi.params.music = song(t);
            poi.at(t);
        }
        let picture = poi.at(8.0);
        let [w, h] = poi.size;
        let path = format!("{folder}/{name}.png");
        image::save_buffer(path, &picture, w, h, image::ColorType::Rgba8).unwrap();
    }
}

/// Whip Dance, or `None` without a graphics card.
fn whip() -> Option<Fluid> {
    let mut whip = Fluid::new();
    if whip.is_slow() {
        return None;
    }
    whip.params.gen_type = GpuGeneratorType::Whip;
    whip.params.gen_param2 = 50.0;
    whip.params.gen_own = [0.0, 100.0, 0.0, 0.0];
    Some(whip)
}

#[test]
fn whips_go_on_where_they_were_when_frozen_resized_or_switched_away() {
    let Some(mut whip) = whip() else {
        return;
    };
    let start = whip.at(0.0);
    let later = whip.play(0.0, 2.0, 30.0);
    let moved = apart(&start, &later);
    println!("moved {moved:.2}");
    assert!(moved > 3.0, "they stand still");
    // Frozen, also when the music goes on.
    whip.params.music = [1.0; 4];
    assert_eq!(apart(&later, &whip.at(2.0)), 0.0);
    // Another size, a 4K output, and another pattern in between.
    whip.size = [320, 180];
    whip.at(2.0);
    whip.size = [3840, 2160];
    whip.at(2.0);
    whip.size = [480, 270];
    whip.params.gen_type = GpuGeneratorType::Plasma;
    whip.at(2.0);
    whip.params.gen_type = GpuGeneratorType::Whip;
    assert_eq!(apart(&later, &whip.at(2.0)), 0.0);
    // Another look with it goes on from the same moment.
    whip.key = "other";
    assert_eq!(apart(&later, &whip.at(2.0)), 0.0);
    // Trail shows at once, also while frozen.
    whip.params.gen_param2 = 0.0;
    assert!(apart(&later, &whip.at(2.0)) > 5.0, "Trail waits");
}

#[test]
fn whips_move_the_same_at_any_frame_rate() {
    let at_fps = |fps: f32| {
        let mut whip = whip()?;
        let start = whip.at(0.0);
        let mut last = Vec::new();
        for i in 1..=(2.0 * fps) as u32 {
            let t = i as f32 / fps;
            // One soft hit.
            let kick = (t * 4.0).sin().max(0.0) * f32::from(t < 0.75);
            whip.params.music = [kick, kick, 0.5 * kick, 0.5 * kick];
            last = whip.at(t);
        }
        Some((apart(&start, &last), last))
    };
    if let (Some((moved, slow)), Some((_, fast))) = (at_fps(30.0), at_fps(120.0)) {
        let off = apart(&slow, &fast);
        println!("moved {moved:.2}, {off:.2} apart");
        assert!(off < moved * 0.15, "{off:.2} apart");
    }
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn whips_look_the_same_with_directx() {
    let Some(mut whip) = whip() else {
        return;
    };
    let usual = whip.at(0.0);
    whip.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let off = apart(&usual, &whip.at(0.0));
    println!("{off:.3} apart");
    assert!(off < 0.5, "{off:.3} apart");
}

#[test]
fn whips_hear_the_music() {
    let after = |music: [f32; 4]| {
        let mut whip = whip()?;
        whip.at(0.0);
        // Four notes a second. Highs only do something when they tick.
        for i in 1..=30 {
            let t = i as f32 / 30.0;
            whip.params.music = music.map(|band| band * (-(t * 4.0).fract() * 6.0).exp());
            whip.at(t);
        }
        Some(whip.at(1.0))
    };
    let Some(quiet) = after([0.0; 4]) else {
        return;
    };
    for (band, music, least) in [
        ("kick", [0.9, 0.9, 0.0, 0.0], 3.0),
        ("bass", [0.0, 0.9, 0.0, 0.0], 3.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], 1.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], 0.2),
    ] {
        let off = apart(&quiet, &after(music).expect("a graphics card"));
        println!("{band}: {off:.2} apart");
        assert!(off > least, "{band}: only {off:.2} apart");
    }
}

/// Every kind of box, with as many strands as there can be.
#[test]
fn whips_do_not_flash_to_fast_music() {
    const FPS: usize = 30;
    let strobe = |t: f32| [f32::from((t * 5.0).fract() < 0.5); 4];
    type Music<'a> = &'a dyn Fn(f32) -> [f32; 4];
    let songs: [(&str, Music<'_>, f32); 3] = [
        ("120 beats a minute", &song, 1.0),
        ("on and off 5 times a second", &strobe, 1.0),
        ("the same at full speed", &strobe, 4.0),
    ];
    for walls in 0..3 {
        for (name, music, pace) in songs {
            let Some(mut whip) = whip() else {
                return;
            };
            whip.size = [64, 36];
            (whip.params.gen_param1, whip.params.gen_param2) = (100.0, 100.0);
            whip.params.gen_own = [walls as f32, 100.0, 0.0, 0.0];
            whip.params.gen_pace = pace;
            whip.at(0.0);
            let frames: Vec<_> = (1..=FPS * 5)
                .map(|i| {
                    let t = i as f32 / FPS as f32;
                    whip.params.music = music(t);
                    whip.at(t * pace)
                })
                .collect();
            let part = flashing(&frames, FPS);
            println!("box {walls}, {name}: {:.1}% flashes", part * 100.0);
            assert!(part < 0.15, "{name}: {part:.2} of the picture flashes");
        }
    }
}

/// As long as a whole set, with few strands and with all of them.
#[test]
#[ignore = "takes a minute"]
fn whips_stay_alive_for_45_minutes() {
    for complexity in [0.0, 100.0] {
        let mut whip = whip().expect("a graphics card");
        whip.params.gen_param1 = complexity;
        whip.size = [160, 90];
        let mut last = whip.at(0.0);
        for i in 1..=45 * 60 * 10 {
            let t = i as f32 / 10.0;
            whip.params.music = song(t);
            let picture = whip.at(t);
            if i % (5 * 60 * 10) == 0 {
                let (mean, ..) = luma_stats(&picture);
                let moved = apart(&last, &picture);
                println!(
                    "{complexity}, minute {:.0}: mean {mean:.1}, moved {moved:.1}",
                    t / 60.0
                );
                assert!((4.0..110.0).contains(&mean) && moved > 4.0);
                last = picture;
            }
        }
    }
}

/// Writes pictures at each end of the faders, to look at.
#[test]
#[ignore = "only draws pictures, into the folder WHIP_PICTURES"]
fn whip_pictures() {
    let folder = std::env::var("WHIP_PICTURES").expect("WHIP_PICTURES");
    let mut whip = whip().expect("a graphics card");
    whip.size = [1920, 1080];
    for (name, complexity, trail, walls, room) in [
        ("middle", 50.0, 50.0, 0.0, 100.0),
        ("complexity-0", 0.0, 50.0, 0.0, 100.0),
        ("complexity-100", 100.0, 50.0, 0.0, 100.0),
        ("trail-0", 50.0, 0.0, 0.0, 100.0),
        ("trail-100", 50.0, 100.0, 0.0, 100.0),
        ("box-1-moving", 50.0, 50.0, 1.0, 100.0),
        ("box-2-none", 50.0, 50.0, 2.0, 100.0),
        ("size-50", 50.0, 50.0, 0.0, 50.0),
        ("size-0", 50.0, 50.0, 0.0, 0.0),
        ("all-100", 100.0, 100.0, 0.0, 100.0),
    ] {
        (whip.params.gen_param1, whip.params.gen_param2) = (complexity, trail);
        whip.params.gen_own = [walls, room, 0.0, 0.0];
        whip.params.music = [0.0; 4];
        whip.engine.forget_growth();
        whip.at(0.0);
        for i in 1..=30 * 8 {
            let t = i as f32 / 30.0;
            whip.params.music = song(t);
            whip.at(t);
        }
        let picture = whip.at(8.0);
        let [w, h] = whip.size;
        let path = format!("{folder}/{name}.png");
        image::save_buffer(path, &picture, w, h, image::ColorType::Rgba8).unwrap();
    }
}

fn ice_dye() -> Fluid {
    let mut ice = Fluid::new();
    ice.params.gen_type = GpuGeneratorType::IceDye;
    ice.params.gen_param1 = 50.0;
    ice.params.gen_param2 = 50.0;
    ice.params.gen_own = [0.0; 4];
    ice
}

#[test]
fn ice_dye_is_kept_when_frozen_and_changes_its_colors_at_once() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    let start = ice.at(0.0);
    let later = ice.play(0.0, 3.0, 30.0);
    assert!(apart(&start, &later) > 3.0, "it stands still");
    assert_eq!(apart(&later, &ice.at(3.0)), 0.0);
    // Each palette has its own colors, on the same ice and also while frozen.
    let pictures = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0].map(|palette| {
        ice.params.gen_own[0] = palette;
        ice.at(3.0)
    });
    for (i, a) in pictures.iter().enumerate() {
        for (n, b) in pictures.iter().enumerate().skip(i + 1) {
            let off = apart(a, b);
            assert!(off > 8.0, "palettes {i} and {n} look alike: {off:.1}");
        }
    }
    ice.params.gen_own[0] = 0.0;
    ice.params.gen_type = GpuGeneratorType::Plasma;
    ice.at(3.0);
    ice.params.gen_type = GpuGeneratorType::IceDye;
    assert_eq!(apart(&later, &ice.at(3.0)), 0.0);
}

#[test]
fn ice_dye_melts_the_same_at_any_frame_rate() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    ice.params.music = [0.0, 0.3, 0.4, 0.0];
    let start = ice.at(0.0);
    let mut melt = |key, fps| {
        ice.key = key;
        ice.at(0.0);
        ice.play(0.0, 2.0, fps)
    };
    let [smooth, slow, fast] =
        [("smooth", 60.0), ("slow", 20.0), ("fast", 144.0)].map(|(key, fps)| melt(key, fps));
    let moved = apart(&start, &smooth);
    let [slow, fast] = [slow, fast].map(|other| apart(&smooth, &other));
    println!("moved {moved:.2}, 20 fps {slow:.2}, 144 fps {fast:.2}");
    assert!(slow < moved * 0.1 && fast < moved * 0.1);
}

/// Only `--release` finds mistakes in how DirectX speeds up a shader, as the app has them.
#[cfg(windows)]
#[test]
fn ice_dye_looks_the_same_with_directx() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    let usual = ice.at(0.0);
    ice.engine = GpuEngine::new(GpuBackendPreference::Dx12).expect("engine");
    let off = apart(&usual, &ice.at(0.0));
    println!("{off:.3} apart");
    assert!(off < 1.0, "{off:.3} apart");
}

#[test]
fn ice_dye_hears_the_music_and_melts_under_the_hand() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    ice.at(0.0);
    let mut after = |key, music, pointer| {
        ice.key = key;
        ice.params.music = [0.0; 4];
        ice.params.pointer = None;
        ice.at(0.0);
        ice.params.music = music;
        ice.params.pointer = pointer;
        ice.play(0.0, 1.5, 30.0)
    };
    let quiet = after("quiet", [0.0; 4], None);
    for (what, music, pointer, least) in [
        ("bass", [0.9, 0.9, 0.0, 0.0], None, 3.0),
        ("mids", [0.0, 0.0, 0.9, 0.0], None, 1.0),
        ("highs", [0.0, 0.0, 0.0, 0.9], None, 0.7),
        ("hand", [0.0; 4], Some([0.5, 0.5]), 1.0),
    ] {
        let off = apart(&quiet, &after(what, music, pointer));
        println!("{what}: {off:.2} apart");
        assert!(off > least, "{what}: only {off:.2} apart");
    }
}

#[test]
fn ice_dye_does_not_flash_to_fast_music() {
    const FPS: usize = 30;
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    ice.size = [128, 72];
    // The brightest colors, on the smallest pieces.
    (ice.params.gen_param1, ice.params.gen_own[0]) = (100.0, 5.0);
    ice.at(0.0);
    let frames: Vec<_> = (1..=FPS * 4)
        .map(|i| {
            let t = i as f32 / FPS as f32;
            ice.params.music = [f32::from((t * 5.0).fract() < 0.5); 4];
            ice.at(t)
        })
        .collect();
    let part = flashing(&frames, FPS);
    println!("{:.1}% flashes", part * 100.0);
    assert!(part < 0.15, "{part:.2} of the picture flashes");
}

/// Scales goes evenly from glassy ice to scaly skin.
#[test]
fn ice_dye_goes_from_glass_to_scales() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    let folder = std::env::var("ICE_DYE_PICTURES").ok();
    if folder.is_some() {
        ice.size = [1280, 720];
        ice.params.gen_own[0] = 5.0;
        ice.params.gen_param1 = 22.0;
        ice.params.gen_param2 = 60.0;
    }
    let [glass, between, scales] = [0.0, 50.0, 100.0].map(|texture| {
        ice.params.gen_texture = texture;
        let picture = ice.at(0.0);
        if let Some(folder) = &folder {
            let [w, h] = ice.size;
            let path = format!("{folder}/scales{texture}.png");
            image::save_buffer(path, &picture, w, h, image::ColorType::Rgba8).unwrap();
        }
        picture
    });
    let all = apart(&glass, &scales);
    let halves = [apart(&glass, &between), apart(&between, &scales)];
    println!("glass to scales {all:.2}, halves {halves:.2?}");
    assert!(all > 4.0, "only {all:.2} apart");
    assert!(halves.iter().all(|half| *half > 0.2 * all && *half < all));
}

/// When music hits Complexity, the ice, its grain and its dye have to move as one. If only the ice does,
/// the rest looks like a sheet on top of it.
#[test]
fn ice_dye_moves_as_one_when_complexity_jumps() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    ice.params.gen_param1 = 25.0;
    let rest = ice.at(0.0);
    ice.params.gen_param1 = 36.0;
    let hit = ice.at(1.0 / 60.0);
    // Pieces of 0.66 of the height become 0.582 high.
    (ice.params.gen_param1, ice.params.scale) = (25.0, 0.582 / 0.66);
    let zoomed = ice.at(1.0 / 60.0);
    let (moved, off) = (apart(&rest, &hit), apart(&hit, &zoomed));
    println!("moved {moved:.2}, {off:.2} away from a zoom");
    assert!(moved > 5.0, "nothing moves");
    assert!(off < moved * 0.15, "{off:.2} apart of {moved:.2}");
    // It gets used to a Complexity that stays, and then more pieces have come in.
    ice.params.scale = 1.0;
    ice.params.gen_param1 = 36.0;
    let stayed = ice.play(1.0 / 60.0, 30.0, 10.0);
    assert!(apart(&hit, &stayed) > 5.0);
}

/// Zoomed out, the ice goes on in mirrors. The light must not jump there, or straight lines show.
#[test]
fn ice_dye_has_no_seams_when_zoomed_out() {
    let mut ice = ice_dye();
    if ice.is_slow() {
        return;
    }
    ice.params.scale = 0.5;
    let picture = ice.at(0.0);
    if let Ok(folder) = std::env::var("ICE_DYE_PICTURES") {
        ice.size = [1920, 1080];
        let large = ice.at(0.0);
        let path = format!("{folder}/zoomed_out.png");
        image::save_buffer(path, &large, 1920, 1080, image::ColorType::Rgba8).unwrap();
        ice.size = [480, 270];
    }
    let row = ice.size[0] as usize * 4;
    let mut steps: Vec<f64> = picture
        .chunks(row)
        .zip(picture.chunks(row).skip(1))
        .map(|(a, b)| apart(a, b))
        .collect();
    steps.sort_by(f64::total_cmp);
    let (usual, most) = (steps[steps.len() / 2], steps[steps.len() - 1]);
    println!("from row to row: usual {usual:.2}, most {most:.2}");
    assert!(most < usual * 2.0, "a seam: {most:.2} against {usual:.2}");
}

/// As long as a whole set.
#[test]
#[ignore = "takes a few minutes"]
fn ice_dye_keeps_its_colors_for_45_minutes() {
    let mut ice = ice_dye();
    ice.size = [160, 90];
    ice.params.gen_own[0] = 5.0;
    ice.at(0.0);
    for i in 1..=45 * 60 * 2 {
        let t = i as f32 / 2.0;
        ice.params.music = song(t);
        let picture = ice.at(t);
        if i % 120 == 0 {
            let (mean, ..) = luma_stats(&picture);
            let colorful = picture
                .chunks(4)
                .filter(|p| p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap() > 60)
                .count() as f64
                / (picture.len() / 4) as f64;
            println!(
                "minute {:.0}: mean {mean:.1}, {colorful:.2} colorful",
                t / 60.0
            );
            assert!((40.0..170.0).contains(&mean) && colorful > 0.4);
        }
    }
}

/// Writes pictures of every palette and setting, to look at.
#[test]
#[ignore = "only draws pictures, into the folder ICE_DYE_PICTURES"]
fn ice_dye_pictures() {
    let folder = std::env::var("ICE_DYE_PICTURES").expect("ICE_DYE_PICTURES");
    let mut ice = ice_dye();
    let mut now = 0.0;
    let mut save = |name: &str, settings: [f32; 3], secs: f32| {
        [
            ice.params.gen_param1,
            ice.params.gen_param2,
            ice.params.gen_own[0],
        ] = settings;
        // It melts the same at any size.
        ice.size = [64, 36];
        ice.at(now);
        ice.play(now, now + secs, 5.0);
        now += secs;
        ice.size = [1920, 1080];
        let picture = ice.at(now);
        let path = format!("{folder}/{name}.png");
        image::save_buffer(path, &picture, 1920, 1080, image::ColorType::Rgba8).unwrap();
    };
    save("start", [50.0, 50.0, 1.0], 0.0);
    // The colors change at once, on the same ice.
    for (palette, secs) in [12.0, 0.0, 0.0, 0.0, 0.0, 0.0].into_iter().enumerate() {
        save(
            &format!("palette{palette}"),
            [50.0, 50.0, palette as f32],
            secs,
        );
    }
    save("large", [10.0, 50.0, 1.0], 8.0);
    save("small", [100.0, 50.0, 0.0], 8.0);
    save("frozen", [50.0, 0.0, 0.0], 8.0);
    save("melted", [50.0, 100.0, 0.0], 8.0);
}

/// A frame of the pattern from file 7 with its faders.
fn file_frame(secs: f32, faders: [f32; 16], music: [f32; 4]) -> [GpuSourceFrame; 1] {
    [GpuSourceFrame {
        source_key: "live".into(),
        visualizer: GpuVisualizerParams {
            gen_type: GpuGeneratorType::File,
            gen_file: 7,
            gen_time: secs,
            time: secs,
            gen_faders: faders,
            music,
            ..Default::default()
        },
        post_fx: Default::default(),
        media_key: None,
    }]
}

fn draw_file(engine: &mut GpuEngine, frame: [GpuSourceFrame; 1]) -> Vec<u8> {
    let stage = GpuStageConfig::full_viewport(160, 90);
    let surfaces = [GpuSurfaceQuad::full_stage("live")];
    (engine.render_headless_rgba8(&frame, [160, 90], &surfaces, &stage)).unwrap()
}

fn pixel(picture: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = (y * 160 + x) * 4;
    [picture[i], picture[i + 1], picture[i + 2]]
}

#[test]
fn a_pattern_from_a_file_gets_its_place_faders_and_music() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    // Not there yet: black, and nothing to wait for.
    let quiet = file_frame(1.0, [0.0; 16], [0.0; 4]);
    assert_eq!(
        pixel(&draw_file(&mut engine, quiet.clone()), 80, 45),
        [0; 3]
    );

    let source = "fn pattern(p: vec2<f32>) -> vec3<f32> {
        if (p.y > 0.5) { return vec3<f32>(fader(6), kick(), lows()); }
        return vec3<f32>(step(0.5, p.x), mids(), highs());
    }";
    engine.set_file_pattern(7, source, None);
    let mut faders = [0.0; 16];
    faders[5] = 100.0;
    let picture = draw_file(&mut engine, file_frame(1.0, faders, [1.0, 0.0, 0.0, 1.0]));
    assert_eq!(pixel(&picture, 80, 10), [255, 255, 0], "the upper half");
    assert_eq!(pixel(&picture, 20, 80), [0, 0, 255], "the lower left");
    assert_eq!(pixel(&picture, 140, 80), [255, 0, 255], "the lower right");

    // Another shader with the same id takes its place.
    let blue = "fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0, 0.0, 1.0); }";
    engine.set_file_pattern(7, blue, None);
    assert_eq!(
        pixel(&draw_file(&mut engine, quiet.clone()), 80, 45),
        [0, 0, 255]
    );
    engine.remove_file_pattern(7);
    assert_eq!(pixel(&draw_file(&mut engine, quiet), 80, 45), [0; 3]);
}

#[test]
fn a_pattern_from_a_file_can_remember() {
    let mut engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    // Green is how many steps it took since the start, red is the soft picture at a place.
    let source =
        "fn seed(p: vec2<f32>) -> vec4<f32> { return vec4<f32>(step(0.5, p.x), 0.0, 0.0, 0.0); }
    fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32> {
        let old = at(cell);
        return vec4<f32>(old.x, old.y + 1.0, 0.0, 0.0);
    }
    fn pattern(p: vec2<f32>) -> vec3<f32> {
        return vec3<f32>(grown(p).x, grown(p).y / 255.0, 0.0);
    }";
    let memory = GpuPatternMemory {
        cells: 90,
        steps: 60,
        settle: 100,
    };
    engine.set_file_pattern(7, source, Some(memory));
    let mut at = |secs| draw_file(&mut engine, file_frame(secs, [0.0; 16], [0.0; 4]));
    let first = at(5.0);
    assert_eq!(pixel(&first, 20, 45), [0, 100, 0]);
    assert_eq!(pixel(&first, 140, 45), [255, 100, 0]);
    // Two steps go by in a thirtieth of a second, and none while it stands still.
    assert_eq!(pixel(&at(5.0 + 2.05 / 60.0), 20, 45), [0, 102, 0]);
    assert_eq!(pixel(&at(5.0 + 2.05 / 60.0), 20, 45), [0, 102, 0]);
}

#[test]
fn checking_a_file_says_what_is_wrong_and_where() {
    let check = |source: &str, memory| {
        check_file_pattern(GpuBackendPreference::Auto, source, memory, &mut |_| {})
    };
    let wrong = "// one\nfn pattern(p: vec2<f32>) -> vec3<f32> {\n    return vec3<f32>(p, q);\n}";
    let problem = check(wrong, None).unwrap_err();
    assert!(
        problem.starts_with("Line 3:") && problem.contains('q'),
        "{problem}"
    );
    // A name that the app uses itself.
    let taken = "fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(kick()); }
    fn kick() -> f32 { return 1.0; }";
    let problem = check(taken, None).unwrap_err();
    assert!(problem.contains("kick"), "{problem}");
    let typed = "fn pattern(p: vec2<f32>) -> vec3<f32> { return p; }";
    let problem = check(typed, None).unwrap_err();
    assert!(problem.starts_with("Line 1:"), "{problem}");
}

#[test]
fn checking_a_file_finds_flashes_and_black() {
    // Without a graphics card every pattern is too slow.
    let engine = GpuEngine::new(GpuBackendPreference::Auto).expect("GPU engine init");
    if !engine.has_graphics_card() {
        return;
    }
    let check = |source: &str| {
        check_file_pattern(GpuBackendPreference::Auto, source, None, &mut |_| {}).unwrap()
    };
    let calm = check("fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(p.y); }");
    assert!(!calm.is_black && calm.flashes == 0.0, "{calm:?}");
    let strobe = "fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(step(0.5, fract(u.gen_time * 8.0))); }";
    assert!(check(strobe).flashes > 90.0);
    assert!(check("fn pattern(p: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0); }").is_black);
}
