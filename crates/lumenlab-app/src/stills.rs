//! The small pictures on the pads of the Looks panel. They are drawn one at a time between the
//! frames of the live picture. Files are read and written on a thread of their own, next to the
//! saved settings, so that a project stays small and a look only has to be drawn once.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::RenderImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{FilterType, resize, thumbnail};
use image::{Frame, RgbImage, RgbaImage};
use lumenlab_core::{AppState, GeneratorType, MediaAsset, MediaKind, SceneStateSnapshot};
use lumenlab_gpu::{GpuEngine, GpuSourceFrame, STILL_KEY, STILL_SIZE};
use lumenlab_io::{FfmpegVideoDecoder, file_url_to_path, load_image};
use lumenlab_ui::Look;

use crate::bridge::build_still_frame;
use crate::clocks::Motion;
use crate::runtime::EngineRuntime;

const JPEG_QUALITY: u8 = 85;
/// Largest side of a picture or a video frame that a still is made from.
const MEDIA_SIDE: u32 = 960;
/// Time for a video to show its first frame.
const VIDEO_WAIT: Duration = Duration::from_secs(3);
/// Pictures that no look used for this long are deleted.
const KEEP_UNUSED: Duration = Duration::from_secs(30 * 24 * 3600);

enum Job {
    Load(u64),
    Store(u64, Vec<u8>),
    Media(u64, MediaAsset),
    /// Delete the old pictures that are not one of these.
    Tidy(HashSet<u64>),
}

enum Done {
    /// The picture of a look, or `None` if it has to be drawn.
    Picture(u64, Option<Arc<RenderImage>>),
    Media(u64, Option<RgbaImage>),
}

/// What is happening with the still that is made now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// The picture or video in it is being opened.
    Opening,
    /// It is grown and drawn, as the look on screen or as a new one.
    Drawing { live: Option<bool>, uploaded: bool },
    /// The graphics card is still at it.
    Reading { uploaded: bool },
}

pub struct Stills {
    jobs: Sender<Job>,
    done: Receiver<Done>,
    /// Looks that were asked for, with or without a picture by now.
    asked: HashSet<u64>,
    /// Looks to draw.
    missing: VecDeque<u64>,
    current: Option<(u64, Stage)>,
    looks: Option<Rc<Vec<Look>>>,
}

impl Stills {
    /// Keeps the pictures in `looks` next to the settings in `storage_path`.
    pub fn new(storage_path: &Path) -> Self {
        let folder = storage_path.with_file_name("looks");
        let (jobs, todo) = channel();
        let (send, done) = channel();
        let spawned = thread::Builder::new()
            .name("look-stills".into())
            .spawn(move || work(&folder, &todo, &send));
        if let Err(err) = spawned {
            log::warn!("Looks get no pictures: {err}");
        }
        Self {
            jobs,
            done,
            asked: HashSet::new(),
            missing: VecDeque::new(),
            current: None,
            looks: None,
        }
    }

    /// Goes on with the stills of `looks`, a little in each frame. Returns those that are ready.
    pub fn step(
        &mut self,
        looks: &Rc<Vec<Look>>,
        state: &AppState,
        runtime: &EngineRuntime,
        gpu: &mut GpuEngine,
    ) -> Vec<(u64, Arc<RenderImage>)> {
        if !(self.looks.as_ref()).is_some_and(|known| Rc::ptr_eq(known, looks)) {
            if self.looks.is_none() {
                gpu.prepare_stills();
            }
            for look in looks.iter() {
                if self.asked.insert(look.still_key) {
                    let _ = self.jobs.send(Job::Load(look.still_key));
                }
            }
            if self.looks.replace(Rc::clone(looks)).is_none() {
                let used = looks.iter().map(|look| look.still_key).collect();
                let _ = self.jobs.send(Job::Tidy(used));
            }
        }

        let mut ready = Vec::new();
        while let Ok(done) = self.done.try_recv() {
            match done {
                Done::Picture(key, Some(picture)) => ready.push((key, picture)),
                Done::Picture(key, None) => self.missing.push_back(key),
                Done::Media(key, picture) => {
                    if self.current != Some((key, Stage::Opening)) {
                        continue;
                    }
                    let uploaded = picture.is_some_and(|p| {
                        gpu.upload_media_rgba8(STILL_KEY, p.width(), p.height(), &p)
                            .is_ok()
                    });
                    self.current = uploaded.then_some((
                        key,
                        Stage::Drawing {
                            live: None,
                            uploaded,
                        },
                    ));
                }
            }
        }
        self.draw(looks, state, runtime, gpu);
        ready
    }

    fn draw(
        &mut self,
        looks: &[Look],
        state: &AppState,
        runtime: &EngineRuntime,
        gpu: &mut GpuEngine,
    ) {
        if self.current.is_none() {
            // The look on screen first, then in the order of the panel.
            let next = (looks.iter())
                .filter(|look| self.missing.contains(&look.still_key))
                .min_by_key(|look| !state.is_showing(&look.state));
            let Some(look) = next else {
                // Those that are left are of looks that are gone. Undo may bring them back.
                for key in self.missing.drain(..) {
                    self.asked.remove(&key);
                }
                return;
            };
            let key = look.still_key;
            self.missing.retain(|k| *k != key);
            self.current = self.start(look, state, runtime);
        }
        let Some((key, stage)) = self.current else {
            return;
        };
        match stage {
            Stage::Opening => {}
            Stage::Drawing { live, uploaded } => {
                let Some(look) = looks.iter().find(|look| look.still_key == key) else {
                    // Deleted in the meantime.
                    self.asked.remove(&key);
                    self.finish(uploaded, gpu);
                    return;
                };
                let is_live = state.is_showing(&look.state);
                let source = still_source(&look.state, is_live, uploaded, runtime);
                let is_first = live != Some(is_live);
                let stage = if gpu.draw_still(&source, is_first) {
                    Stage::Reading { uploaded }
                } else {
                    Stage::Drawing {
                        live: Some(is_live),
                        uploaded,
                    }
                };
                self.current = Some((key, stage));
            }
            Stage::Reading { uploaded } => {
                let Some(pixels) = gpu.take_still() else {
                    return;
                };
                if pixels.is_empty() {
                    log::warn!("Could not draw the picture of a look");
                } else {
                    let _ = self.jobs.send(Job::Store(key, pixels));
                }
                self.finish(uploaded, gpu);
            }
        }
    }

    fn start(
        &self,
        look: &Look,
        state: &AppState,
        runtime: &EngineRuntime,
    ) -> Option<(u64, Stage)> {
        let key = look.still_key;
        let ready = Stage::Drawing {
            live: None,
            uploaded: false,
        };
        // Its picture is made once the file is here, as that changes the key.
        if look.state.generator.generator_type.is_missing() {
            return None;
        }
        if look.state.generator.generator_type != GeneratorType::None {
            return Some((key, ready));
        }
        // Without its picture or video there is nothing to draw.
        let media = look.state.media.clone().or_else(|| {
            let id = look.state.active_media_id.as_ref()?;
            state.media_library.iter().find(|m| m.id == *id).cloned()
        })?;
        if runtime.has_picture_of(&media) {
            return Some((key, ready));
        }
        self.jobs.send(Job::Media(key, media)).ok()?;
        Some((key, Stage::Opening))
    }

    fn finish(&mut self, uploaded: bool, gpu: &mut GpuEngine) {
        if uploaded {
            gpu.remove_media(STILL_KEY);
        }
        self.current = None;
    }
}

/// The look as a source to draw. On screen it is as it is there, but with every setting as chosen
/// and without the music.
fn still_source(
    look: &SceneStateSnapshot,
    is_live: bool,
    uploaded: bool,
    runtime: &EngineRuntime,
) -> GpuSourceFrame {
    let (key, motion) = if is_live {
        ("live", runtime.gen_clocks.settled().live)
    } else {
        (STILL_KEY, Motion::for_still(look))
    };
    let mut source = build_still_frame(key, look.clone(), &motion);
    if uploaded {
        source.media_key = Some(STILL_KEY.to_string());
    }
    source
}

fn work(folder: &Path, jobs: &Receiver<Job>, done: &Sender<Done>) {
    let path = |key: u64| folder.join(format!("{key:016x}.jpg"));
    while let Ok(job) = jobs.recv() {
        let result = match job {
            Job::Load(key) => Done::Picture(key, load(&path(key)).map(to_pad)),
            Job::Store(key, pixels) => {
                let Some(small) = shrink(pixels) else {
                    continue;
                };
                if let Err(err) = store(&path(key), &small) {
                    log::warn!("Could not keep the picture of a look: {err}");
                }
                Done::Picture(key, Some(to_pad(small)))
            }
            Job::Media(key, asset) => {
                let picture = open_media(&asset);
                if picture.is_none() {
                    log::warn!("No picture of a look, as its media did not open");
                }
                Done::Media(key, picture)
            }
            Job::Tidy(used) => {
                tidy(folder, &used);
                continue;
            }
        };
        if done.send(result).is_err() {
            return;
        }
    }
}

fn load(path: &Path) -> Option<RgbImage> {
    let bytes = fs::read(path).ok()?;
    Some(image::load_from_memory(&bytes).ok()?.into_rgb8())
}

/// Half the size that it was drawn at.
fn shrink(pixels: Vec<u8>) -> Option<RgbImage> {
    let [width, height] = STILL_SIZE;
    let drawn = RgbaImage::from_raw(width, height, pixels)?;
    let small = thumbnail(&drawn, width / 2, height / 2);
    Some(image::DynamicImage::ImageRgba8(small).into_rgb8())
}

fn store(path: &Path, picture: &RgbImage) -> Result<(), image::ImageError> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY).encode_image(picture)?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    // Under another name first, so that there is never half a picture.
    let part = path.with_extension("part");
    fs::write(&part, bytes)?;
    fs::rename(&part, path)?;
    Ok(())
}

/// The interface wants blue first.
fn to_pad(picture: RgbImage) -> Arc<RenderImage> {
    let mut pixels = image::DynamicImage::ImageRgb8(picture).into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new(vec![Frame::new(pixels)]))
}

fn open_media(asset: &MediaAsset) -> Option<RgbaImage> {
    let (width, height, pixels) = match asset.media_type {
        MediaKind::Image => {
            let picture = load_image(&asset.src).ok()?;
            (picture.width, picture.height, picture.rgba8)
        }
        MediaKind::Video => {
            let path = file_url_to_path(&asset.src).unwrap_or_else(|_| PathBuf::from(&asset.src));
            let decoder = FfmpegVideoDecoder::start(&path).ok()?;
            let until = Instant::now() + VIDEO_WAIT;
            let frame = loop {
                if let Some(frame) = decoder.take_latest_frame() {
                    break frame;
                }
                if Instant::now() > until {
                    return None;
                }
                thread::sleep(Duration::from_millis(20));
            };
            (frame.width, frame.height, frame.rgba8)
        }
    };
    let picture = RgbaImage::from_raw(width, height, pixels)?;
    let longest = width.max(height);
    if longest <= MEDIA_SIDE {
        return Some(picture);
    }
    let [w, h] = [width, height].map(|side| (side * MEDIA_SIDE / longest).max(1));
    Some(resize(&picture, w, h, FilterType::Triangle))
}

/// Deletes the pictures in `folder` that are old and not `used`, and nothing else that is there.
fn tidy(folder: &Path, used: &HashSet<u64>) {
    let Ok(files) = fs::read_dir(folder) else {
        return;
    };
    for file in files.flatten() {
        let name = file.file_name();
        let key = (name.to_str())
            .and_then(|name| name.strip_suffix(".jpg"))
            .filter(|key| key.len() == 16)
            .and_then(|key| u64::from_str_radix(key, 16).ok());
        let age = (file.metadata().and_then(|data| data.modified()).ok())
            .and_then(|at| SystemTime::now().duration_since(at).ok());
        if key.is_some_and(|key| !used.contains(&key)) && age.is_some_and(|age| age > KEEP_UNUSED) {
            let _ = fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::build_frame;
    use lumenlab_core::{builtin_presets, load_storage_from_path, save_storage_to_path};
    use lumenlab_gpu::GpuBackendPreference;
    use lumenlab_ui::AppStoreEntity;

    /// The app without its window.
    struct TestApp {
        store: AppStoreEntity,
        runtime: EngineRuntime,
        gpu: GpuEngine,
        stills: Stills,
        drawn: usize,
    }

    impl TestApp {
        fn new(state: AppState, file: &Path) -> Self {
            Self {
                store: AppStoreEntity::new(state),
                runtime: EngineRuntime::new(file.to_path_buf()),
                gpu: GpuEngine::new(GpuBackendPreference::Auto).unwrap(),
                stills: Stills::new(file),
                drawn: 0,
            }
        }

        fn frame(&mut self) {
            let looks = self.store.looks();
            let state = &self.store.state;
            let ready = self
                .stills
                .step(&looks, state, &self.runtime, &mut self.gpu);
            self.store.stills.extend(ready);
            if matches!(self.stills.current, Some((_, Stage::Reading { .. }))) {
                self.drawn += 1;
            }
            self.runtime.time_sec += 1.0 / 60.0;
            let (clocks, state) = (&mut self.runtime.gen_clocks, &self.store.state);
            clocks.advance(state, [0.0; 4], 1.0 / 60.0, 1.0 / 60.0);
            let (pulse, secs) = (&self.runtime.pulse, self.runtime.time_sec);
            let frame = build_frame(state, pulse, secs, clocks, [320, 180], None);
            self.gpu.render_sources(&frame.sources, frame.source_size);
            // Or the frames pile up where drawing is slow, until the memory is full.
            self.gpu.wait_idle();
        }

        fn until_all_have_pictures(&mut self) {
            let until = Instant::now() + Duration::from_secs(60);
            loop {
                self.frame();
                let looks = self.store.looks();
                if (looks.iter()).all(|l| self.store.stills.contains_key(&l.still_key)) {
                    return;
                }
                let missing: Vec<_> = (looks.iter())
                    .filter(|l| !self.store.stills.contains_key(&l.still_key))
                    .map(|l| &l.name)
                    .collect();
                assert!(Instant::now() < until, "no picture of {missing:?}");
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lumen-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn looks_of_an_older_project_get_pictures_and_keep_them_after_a_restart() {
        let folder = folder("stills");
        let file = folder.join("lumen-storage.json");
        let mut state = AppState::default();
        // Not the settings of a ready-made look.
        for (i, pattern) in [GeneratorType::Ferrofluid, GeneratorType::Gates]
            .into_iter()
            .enumerate()
        {
            state.set_generator(|g| g.generator_type = pattern);
            state.set_color(|c| c.hue = 10.0 + i as f64);
            state.add_snapshot();
        }
        for look in &mut state.snapshots {
            look.name.clear();
        }
        save_storage_to_path(&state, &file).unwrap();

        let first = load_storage_from_path(&file).unwrap();
        assert!(first.snapshots.iter().all(|look| !look.name.is_empty()));
        let mut app = TestApp::new(first, &file);
        if !app.gpu.has_graphics_card() {
            // As on GitHub, where all these pictures would take many minutes.
            println!("skipped, as there is no graphics card");
            fs::remove_dir_all(&folder).unwrap();
            return;
        }
        app.until_all_have_pictures();
        assert!(app.drawn >= builtin_presets().len());
        for look in app.store.looks().iter() {
            let picture = &app.store.stills[&look.still_key];
            let pixels = picture.as_bytes(0).unwrap();
            let contrast = (0..3).map(|color| {
                let values = || pixels.iter().skip(color).step_by(4);
                values().max().unwrap() - values().min().unwrap()
            });
            let contrast = contrast.max().unwrap();
            println!("{}: {contrast}", look.name);
            assert!(contrast > 60, "the picture of {} is flat", look.name);
        }

        let again = load_storage_from_path(&file).unwrap();
        let mut again = TestApp::new(again, &file);
        again.until_all_have_pictures();
        assert_eq!(again.drawn, 0, "it draws what it has");
        // They stay out of the saved file.
        let size = fs::metadata(&file).unwrap().len();
        println!("the saved file has {size} bytes");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_look_with_a_picture_of_its_own_gets_a_still_even_if_not_on_screen() {
        let folder = folder("media-stills");
        let path = folder.join("red.png");
        RgbaImage::from_pixel(64, 36, image::Rgba([220, 20, 20, 255]))
            .save(&path)
            .unwrap();
        let look = |src: String| {
            let mut look = SceneStateSnapshot::default();
            look.symmetry.enabled = false;
            look.transforms.scale = 1.0;
            look.generator.generator_type = GeneratorType::None;
            look.media = Some(MediaAsset {
                id: src.clone(),
                src,
                media_type: MediaKind::Image,
                ..MediaAsset::default()
            });
            look
        };
        let mut state = AppState::default();
        for src in [path.to_string_lossy().into_owned(), "gone.png".into()] {
            state.load_snapshot(&look(src), false);
            state.add_snapshot();
        }
        // A light pattern, as the ready-made looks are slow without a graphics card.
        state.load_snapshot(&SceneStateSnapshot::default(), false);
        state.set_generator(|g| g.generator_type = GeneratorType::Plasma);
        state.add_snapshot();
        let mut app = TestApp::new(state, &folder.join("lumen-storage.json"));
        let looks = app.store.looks();
        // The picture that is there, and the pattern after both.
        let shown = [looks[0].still_key, looks[2].still_key];
        let until = Instant::now() + Duration::from_secs(60);
        // The file that is gone does not hold up the others.
        while !(shown.iter()).all(|key| app.store.stills.contains_key(key)) {
            assert!(Instant::now() < until);
            app.frame();
            thread::sleep(Duration::from_millis(1));
        }
        let red = app.store.stills[&looks[0].still_key].as_bytes(0).unwrap();
        let middle = &red[(90 * 320 + 160) * 4..][..3];
        println!("{middle:?}");
        assert!(
            middle[2] > 120 && middle[0] < 90,
            "blue, green, red: {middle:?}"
        );
        assert!(!app.store.stills.contains_key(&looks[1].still_key));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_old_pictures_that_no_look_uses_are_deleted() {
        let folder = folder("tidy");
        let old = SystemTime::now() - KEEP_UNUSED - Duration::from_secs(60);
        for (name, is_old) in [
            ("00000000000000aa.jpg", true),
            ("00000000000000bb.jpg", true),
            ("00000000000000cc.jpg", false),
            ("my photo.jpg", true),
        ] {
            let file = fs::File::create(folder.join(name)).unwrap();
            if is_old {
                file.set_modified(old).unwrap();
            }
        }
        tidy(&folder, &HashSet::from([0xbb]));
        let mut left: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(
            left,
            [
                "00000000000000bb.jpg",
                "00000000000000cc.jpg",
                "my photo.jpg"
            ]
        );
        fs::remove_dir_all(&folder).unwrap();
    }
}
