//! A pattern as the app shows it: mirrored, zoomed out and turned, with the real Mirror and Zoom.
use image::RgbaImage;
use lumenlab_gpu::{
    GpuBackendPreference, GpuEngine, GpuGeneratorType, GpuPatternMemory, GpuSourceFrame,
    GpuStageConfig, GpuSurfaceQuad, GpuSymmetryType, GpuVisualizerParams,
};

use crate::tools::{music::Music, save_sheet, setting};

const ID: u64 = 1;
const SIZE: [u32; 2] = [1280, 720];

/// Mirror and how far it is zoomed.
const VIEWS: [(&str, Option<GpuSymmetryType>, f32); 9] = [
    ("As it is", None, 1.0),
    ("Zoomed out to half", None, 0.5),
    ("Zoomed in twice", None, 2.0),
    (
        "Mirrored left and right",
        Some(GpuSymmetryType::MirrorX),
        1.0,
    ),
    (
        "Mirrored and zoomed out",
        Some(GpuSymmetryType::MirrorX),
        0.5,
    ),
    (
        "Mirrored top and bottom",
        Some(GpuSymmetryType::MirrorY),
        1.0,
    ),
    ("Six slices", Some(GpuSymmetryType::Radial), 1.0),
    ("Six slices zoomed out", Some(GpuSymmetryType::Radial), 0.5),
    ("Six slices zoomed in", Some(GpuSymmetryType::Radial), 2.0),
];

/// Saves one sheet with all of them at the same moment.
pub fn views(folder: &str, source: &str, memory: Option<GpuPatternMemory>, faders: [f32; 16]) {
    let backend = match std::env::var("GPU").as_deref() {
        Ok("vulkan") => GpuBackendPreference::Vulkan,
        _ => GpuBackendPreference::Dx12,
    };
    let mut engine = GpuEngine::new(backend).expect("a graphics card");
    engine.set_file_pattern(ID, source, memory);
    let music = Music::chosen(folder, "steady");
    let mut draw =
        |frame: u32, (_, mirror, zoom): (&str, Option<GpuSymmetryType>, f32), size: [u32; 2]| {
            let secs = frame as f32 / 60.0;
            let source = GpuSourceFrame {
                source_key: "live".into(),
                visualizer: GpuVisualizerParams {
                    gen_type: GpuGeneratorType::File,
                    gen_file: ID,
                    gen_time: secs,
                    time: secs,
                    gen_param1: setting("COMPLEXITY", 50.0),
                    gen_param2: setting("DETAIL", 50.0),
                    gen_faders: faders,
                    music: music.at(secs.into()),
                    scale: zoom,
                    sym_enabled: mirror.is_some(),
                    sym_type: mirror.unwrap_or_default(),
                    ..Default::default()
                },
                post_fx: Default::default(),
                media_key: None,
            };
            engine
                .render_headless_rgba8(
                    std::slice::from_ref(&source),
                    size,
                    &[GpuSurfaceQuad::full_stage(&source.source_key)],
                    &GpuStageConfig::full_viewport(size[0], size[1]),
                )
                .expect("a picture")
        };
    let last = (60.0 * setting("UNTIL", 16.0)) as u32;
    // The memory hears the music of every frame, so none can be left out.
    for frame in 1..last {
        draw(frame, VIEWS[0], [64, 36]);
    }
    let pictures = VIEWS.map(|view| {
        let picture = RgbaImage::from_raw(SIZE[0], SIZE[1], draw(last, view, SIZE)).unwrap();
        (view.0.to_string(), picture)
    });
    std::fs::create_dir_all(folder).unwrap();
    save_sheet(&pictures, 3, &format!("{folder}/views.png"));
}
