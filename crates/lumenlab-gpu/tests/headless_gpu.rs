use lumenlab_gpu::{
    GpuBackendPreference, GpuBlendMode, GpuCanvasShape, GpuEngine, GpuGeneratorType,
    GpuPatternMode, GpuPatternType, GpuPostFxParams, GpuSourceFrame, GpuStageConfig,
    GpuSurfaceQuad, GpuSymmetryType, GpuTilingType, GpuVisualizerParams, GpuWarpType,
    SCAN_DEPTH_KEY, compute_export_dimensions, solve_inv_homography_unit_quad,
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

    for (name, src) in [
        (
            "visualizer.wgsl",
            include_str!("../src/shaders/visualizer.wgsl"),
        ),
        (
            "bloom_post.wgsl",
            include_str!("../src/shaders/bloom_post.wgsl"),
        ),
        (
            "compositor.wgsl",
            include_str!("../src/shaders/compositor.wgsl"),
        ),
    ] {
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
    let generators = [
        GpuGeneratorType::Fibonacci,
        GpuGeneratorType::Voronoi,
        GpuGeneratorType::Grid,
        GpuGeneratorType::Liquid,
        GpuGeneratorType::Plasma,
        GpuGeneratorType::Fractal,
        GpuGeneratorType::Gates,
        GpuGeneratorType::LightShow,
    ];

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
