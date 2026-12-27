//! Repeatable synthetic motion observations; run the ignored test explicitly with --nocapture.
use crate::{bridge::build_export_frame, clocks::GeneratorClocks};
use lumenlab_core::{AppState, GeneratorType, HitPart, Mover, Movers, SymmetryType};
use lumenlab_gpu::{GpuBackendPreference, GpuEngine, GpuStageConfig};
use std::time::Instant;

#[test]
#[ignore = "headless GPU experiment; writes target/lumen-84-contact.png"]
fn synthetic_filament_motion() {
    const SIZE: u32 = 160;
    const DT: f32 = 1.0 / 60.0;
    let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).expect("headless GPU");
    println!("graphics_card={}", gpu.has_graphics_card());
    let mut sheet = image::RgbaImage::new(SIZE * 4, SIZE * 3);
    for case in 0..3 {
        gpu.forget_growth();
        let mut state = AppState {
            movers: Movers::only([]),
            ..Default::default()
        };
        state.generator.generator_type = GeneratorType::Filament;
        state.symmetry.enabled = true;
        state.symmetry.symmetry_type = SymmetryType::MirrorX;
        if case >= 1 {
            state.with_active_scene_snapshot(|scene| {
                scene.movers.set(
                    "generator.param1",
                    Some(Mover::Hit {
                        part: HitPart::Bass,
                        amount: 25.0,
                    }),
                );
                scene.movers.set(
                    "generator.param2",
                    Some(Mover::Hit {
                        part: HitPart::Highs,
                        amount: 25.0,
                    }),
                );
                if case == 2 {
                    scene
                        .movers
                        .set("transforms.rotation", Some(Mover::Spin { speed: 5.0 }));
                }
            });
        }
        let mut clocks = GeneratorClocks::default();
        let mut frames = Vec::new();
        let start = Instant::now();
        for frame in 0..=60 {
            // Both music bands are deterministic, aligned to exactly the same frame times.
            let t = frame as f64 / 60.0;
            let bass = if (t % 1.0) < 0.25 { 1.0 } else { 0.0 };
            let highs = if (t % 0.5) < 0.125 { 1.0 } else { 0.0 };
            clocks.advance(&state, [0.0, bass, 0.0, highs], DT, DT);
            {
                let (sources, surfaces, _) =
                    build_export_frame(&state, t as f32, &clocks.live.settled());
                let stage = GpuStageConfig::full_viewport(SIZE, SIZE);
                let before = Instant::now();
                let pixels = gpu
                    .render_headless_rgba8(&sources, [SIZE, SIZE], &surfaces, &stage)
                    .unwrap();
                let Some(column) = [0, 12, 30, 50].iter().position(|&sample| sample == frame)
                else {
                    continue;
                };
                println!(
                    "case={case} t={t:.2} bass={bass} highs={highs} render_readback_ms={:.2}",
                    before.elapsed().as_secs_f64() * 1000.0
                );
                let tile = image::RgbaImage::from_raw(SIZE, SIZE, pixels.clone()).unwrap();
                image::imageops::replace(
                    &mut sheet,
                    &tile,
                    i64::from(column as u32 * SIZE),
                    i64::from(case * SIZE),
                );
                frames.push(pixels);
            }
        }
        for i in 1..frames.len() {
            let delta: f64 = frames[i]
                .iter()
                .zip(&frames[i - 1])
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>()
                / frames[i].len() as f64;
            println!("case={case} interval={} mean_rgba_delta={delta:.3}", i);
        }
        println!(
            "case={case} total_ms={:.2}",
            start.elapsed().as_secs_f64() * 1000.0
        );
    }
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    std::fs::create_dir_all(&target).unwrap();
    sheet.save(target.join("lumen-84-contact.png")).unwrap();
}
