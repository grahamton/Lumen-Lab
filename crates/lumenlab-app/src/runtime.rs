//! Engine runtime coordinator owning Audio, MIDI, Gamepad, Video decoders/recorder,
//! snapshot animation, media texture sync, 4K PNG export, and debounced autosave.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lumenlab_core::{
    AppState, AudioMeters as CoreAudioMeters, AudioSource as CoreAudioSource, GeneratorType,
    MASK_HEIGHT, MASK_WIDTH, MediaAsset, MediaKind, MidiInputInfo, MidiMessage, PixelMask,
    ProjectionSourceContext, SnapshotAnimator, SymmetryType, builtin_presets,
    collect_projection_source_definitions, default_storage_path, file_patterns,
    save_storage_to_path,
};
use lumenlab_gpu::GpuEngine;
use lumenlab_io::{
    AudioEngine, AudioError, AudioSource as IoAudioSource, AudioStatus, FfmpegRecorder,
    FfmpegVideoDecoder, GamepadAction, GamepadEngine, MidiEngine, RecordingConfig, RecordingFormat,
    RecordingSummary, file_url_to_path, load_image,
};
use lumenlab_ui::{AudioMonitorState, AudioSignalStatus};

use crate::bridge::{build_export_frame, mask_key};
use crate::clocks::GeneratorClocks;
use crate::pulse::PulseTracker;

const AUTOSAVE_DEBOUNCE: Duration = Duration::from_millis(500);
const AUTOSAVE_MAX_WAIT: Duration = Duration::from_millis(2000);
/// Hold "hearing" briefly across pauses between beats/words before reporting "silent".
const AUDIO_SILENT_GRACE: Duration = Duration::from_millis(1500);
/// Pre-gate mono RMS thresholds for the source status line:
/// - `< -65 dBFS` (`0.00056`): silent
/// - `-65 .. -44 dBFS` (`0.00056 .. 0.006`): very quiet
/// - `>= -44 dBFS` (`0.006`): hearing
const AUDIO_SILENT_RMS: f32 = 0.00056;
const AUDIO_HEARING_RMS: f32 = 0.006;

const SAVE_FAILED: &str = "Storage error: recent changes could not be saved to disk.";

const GENERATOR_CYCLE: &[GeneratorType] = &[
    GeneratorType::Fibonacci,
    GeneratorType::Voronoi,
    GeneratorType::Grid,
    GeneratorType::Liquid,
    GeneratorType::Plasma,
    GeneratorType::Fractal,
    GeneratorType::Gates,
    GeneratorType::LightShow,
    GeneratorType::Ferrofluid,
    GeneratorType::FerroInk,
    GeneratorType::Filament,
    GeneratorType::IceDye,
    GeneratorType::Bark,
    GeneratorType::Poi,
    GeneratorType::Whip,
];

const SYMMETRY_CYCLE: &[SymmetryType] = &[
    SymmetryType::Radial,
    SymmetryType::MirrorX,
    SymmetryType::MirrorY,
];

/// The pattern `step` places further, with the ones from files after those of the app.
fn next_pattern(current: GeneratorType, step: isize) -> GeneratorType {
    let mut all = GENERATOR_CYCLE.to_vec();
    all.extend(file_patterns().iter().map(|p| GeneratorType::File(p.id)));
    let at = (all.iter().position(|pattern| *pattern == current)).unwrap_or(if step > 0 {
        all.len() - 1
    } else {
        0
    });
    all[(at as isize + step).rem_euclid(all.len() as isize) as usize]
}

/// Owns all background I/O engines, video codecs, animator, and autosave timers.
pub struct EngineRuntime {
    pub audio: AudioEngine,
    pub pulse: PulseTracker,
    pub midi: MidiEngine,
    pub gamepad: GamepadEngine,
    /// Presses that `AppStore` answers, as the keys do.
    pub pressed: Vec<GamepadAction>,
    pub video_decoders: HashMap<String, FfmpegVideoDecoder>,
    pub loaded_media_dims: HashMap<String, (u32, u32)>,
    failed_media_keys: HashSet<String>,
    /// What to tell the user about a picture or video that would not open.
    pub media_problem: Option<String>,
    /// Videos that have shown a frame, so that Freeze can hold it.
    shown_videos: HashSet<String>,
    /// Masks on the GPU, by shape.
    loaded_masks: HashMap<String, PixelMask>,
    pub recorder: Option<FfmpegRecorder>,
    pub animator: SnapshotAnimator,
    pub time_sec: f32,
    pub gen_clocks: GeneratorClocks,
    audio_running_source: Option<IoAudioSource>,
    audio_last_heard: Option<Instant>,
    /// Why the music stopped or did not start, until it is turned off or on again.
    audio_failure: Option<AudioSignalStatus>,
    autosave_dirty_since: Option<Instant>,
    autosave_last_change: Option<Instant>,
    storage_path: PathBuf,
}

impl Default for EngineRuntime {
    fn default() -> Self {
        Self::new(default_storage_path())
    }
}

impl EngineRuntime {
    pub fn new(storage_path: PathBuf) -> Self {
        Self {
            audio: AudioEngine::new(),
            pulse: PulseTracker::default(),
            midi: MidiEngine::new(),
            gamepad: GamepadEngine::new(),
            pressed: Vec::new(),
            video_decoders: HashMap::new(),
            loaded_media_dims: HashMap::new(),
            failed_media_keys: HashSet::new(),
            media_problem: None,
            shown_videos: HashSet::new(),
            loaded_masks: HashMap::new(),
            recorder: None,
            animator: SnapshotAnimator::new(),
            time_sec: 0.0,
            gen_clocks: GeneratorClocks::default(),
            audio_running_source: None,
            audio_last_heard: None,
            audio_failure: None,
            autosave_dirty_since: None,
            autosave_last_change: None,
            storage_path,
        }
    }

    pub fn storage_path(&self) -> &Path {
        &self.storage_path
    }

    /// Whether the graphics card has this picture, or a frame of this video.
    pub fn has_picture_of(&self, media: &MediaAsset) -> bool {
        match media.media_type {
            MediaKind::Image => self.loaded_media_dims.contains_key(&media.id),
            MediaKind::Video => self.shown_videos.contains(&media.id),
        }
    }

    /// Returns `true` when video recording is currently active.
    pub fn is_recording(&self) -> bool {
        self.recorder.is_some()
    }

    /// Polls inputs and advances shader clocks. The live look transition is treated as a
    /// continuous sequence rather than a new look change every frame.
    /// Returns `true` if `AppState` was mutated during this tick.
    pub fn tick_inputs(
        &mut self,
        state: &mut AppState,
        dt_secs: f32,
        now_ms: f64,
        look_transition_active: bool,
    ) -> bool {
        let mut mutated = false;

        // 1. Audio engine lifecycle & status notifications
        mutated |= self.sync_audio_engine(state);
        let meters = self.audio.meters();
        self.pulse.update(meters, dt_secs);
        if state.audio.enabled {
            state.audio.meters = CoreAudioMeters {
                kick: meters.beat as f64,
                bass: meters.low as f64,
                mid: meters.mid as f64,
                high: meters.high as f64,
            };
            if self.audio.input_rms() >= AUDIO_HEARING_RMS {
                self.audio_last_heard = Some(Instant::now());
            }
        } else if state.audio.meters != CoreAudioMeters::default() {
            state.audio.meters = CoreAudioMeters::default();
            self.audio_last_heard = None;
        }

        // 2. MIDI ports & incoming CC / Note events
        let latest_ports = self.midi.latest_ports();
        let mapped_ports: Vec<MidiInputInfo> = latest_ports
            .into_iter()
            .map(|p| MidiInputInfo {
                id: p.id,
                name: p.name,
                manufacturer: String::new(),
            })
            .collect();
        if state.midi.inputs != mapped_ports {
            state.midi.inputs = mapped_ports;
            state.midi.is_enabled = !state.midi.inputs.is_empty();
            if !state.midi.is_enabled && state.ui.midi_learn_active {
                state.set_midi_learn(false);
            }
            mutated = true;
        }
        for ev in self.midi.poll_events() {
            let action = state.handle_midi_message(MidiMessage {
                msg_type: ev.kind.as_key_str().to_string(),
                channel: ev.channel,
                note: ev.number,
                value: ev.value_norm as f64,
            });
            if let Some(action) = action {
                state.tempo.act(action, ev.at);
            }
            mutated = true;
        }

        // 3. Gamepad sticks, triggers & rising-edge actions
        let gp = self.gamepad.poll(dt_secs);
        if state.ui.gamepad_connected != gp.connected {
            state.ui.gamepad_connected = gp.connected;
            mutated = true;
        }
        if gp.connected {
            if gp.pan_x_delta != 0.0
                || gp.pan_y_delta != 0.0
                || gp.rotation_delta != 0.0
                || gp.scale_delta != 0.0
            {
                // One sweep of a stick is one step of undo, as with a fader.
                state.set_transforms(|t| {
                    t.x = (t.x + gp.pan_x_delta as f64).clamp(-100.0, 100.0);
                    t.y = (t.y + gp.pan_y_delta as f64).clamp(-100.0, 100.0);
                    t.rotation += gp.rotation_delta as f64;
                    t.scale = (t.scale + gp.scale_delta as f64).max(0.1);
                });
                mutated = true;
            }
            for action in gp.actions {
                mutated |= self.press(state, action);
            }
        }
        // Also without a controller, so that one that is unplugged lets go.
        self.gen_clocks
            .squeeze(gp.left_squeeze, gp.right_squeeze, dt_secs);

        // 4. Snapshot transition animator
        if self.animator.tick(state, now_ms) {
            mutated = true;
        }

        // 5. Global & generator clocks (scaled by animation.bpm where 120 BPM = 1.0x)
        let mut pattern_secs = 0.0;
        if !state.ui.global_pause {
            let bpm_scale = (state.animation.bpm as f32 / 120.0).clamp(0.1, 4.0);
            pattern_secs = dt_secs.clamp(0.0, 0.25) * bpm_scale;
            self.time_sec += pattern_secs;
        }
        let levels = self.pulse.levels(&state.audio);
        self.gen_clocks.advance_with_look_transition(
            state,
            levels,
            pattern_secs,
            dt_secs,
            look_transition_active,
        );

        if mutated {
            self.mark_autosave_dirty();
        }
        mutated
    }

    /// Does what a button of the controller stands for. Returns `true` if that changed `state`.
    fn press(&mut self, state: &mut AppState, action: GamepadAction) -> bool {
        match action {
            GamepadAction::Hit => self.pulse.play_hit(),
            GamepadAction::Undo | GamepadAction::SaveLook => self.pressed.push(action),
            _ => {
                change_look(state, action);
                return true;
            }
        }
        false
    }

    fn sync_audio_engine(&mut self, state: &mut AppState) -> bool {
        let mut mutated = false;

        let desired_source = if state.audio.enabled {
            match state.audio.source {
                CoreAudioSource::Mic => Some(IoAudioSource::Mic),
                CoreAudioSource::System => Some(IoAudioSource::System),
                CoreAudioSource::File => state.audio.file_url.as_deref().map(|url| {
                    IoAudioSource::File(
                        file_url_to_path(url).unwrap_or_else(|_| PathBuf::from(url)),
                    )
                }),
            }
        } else {
            None
        };

        if desired_source != self.audio_running_source {
            match desired_source {
                Some(src) => {
                    self.audio_failure = None;
                    self.audio_last_heard = None;
                    if let Err(err) = self.audio.start(src.clone()) {
                        log::warn!("Audio start failed: {err}");
                        state.audio.enabled = false;
                        state.notify(Some("Could not start audio input"));
                        self.audio_running_source = None;
                        self.audio_failure = Some(why_failed(&err));
                        mutated = true;
                    } else {
                        self.audio_running_source = Some(src);
                    }
                }
                None => {
                    self.audio.stop();
                    self.audio_running_source = None;
                    self.audio_last_heard = None;
                }
            }
        }

        for status in self.audio.poll_status() {
            match status {
                AudioStatus::PermissionDenied(_) => {
                    state.audio.enabled = false;
                    self.audio.stop();
                    self.audio_running_source = None;
                    self.audio_last_heard = None;
                    // Windows can also keep the app from a file.
                    if self.audio_failure != Some(AudioSignalStatus::BadFile) {
                        self.audio_failure = Some(AudioSignalStatus::Blocked);
                        state.notify(Some(
                            "Microphone access was blocked · allow it to react to music",
                        ));
                    }
                    mutated = true;
                }
                AudioStatus::Error(msg) => {
                    log::warn!("Audio runtime error: {msg}");
                    state.audio.enabled = false;
                    self.audio.stop();
                    self.audio_running_source = None;
                    self.audio_last_heard = None;
                    self.audio_failure
                        .get_or_insert(AudioSignalStatus::NoDevice);
                    state.notify(Some("Could not start audio input"));
                    mutated = true;
                }
                AudioStatus::Ready | AudioStatus::Stopped => {}
            }
        }

        mutated
    }

    /// Clears a latched audio startup error (e.g. when the user explicitly clicks Off).
    pub fn clear_audio_failed(&mut self) {
        self.audio_failure = None;
    }

    /// Builds the live Music panel readout: driving levels after PulseTracker and Hit strength,
    /// raw input levels for the incoming-sound tick, active device name, and plain-word status.
    pub fn audio_monitor(&self, state: &AppState, now: Instant) -> AudioMonitorState {
        let meters = state.audio.meters;
        let raw = [
            meters.kick as f32,
            meters.bass as f32,
            meters.mid as f32,
            meters.high as f32,
        ];
        let drive = self.pulse.raw_levels(&state.audio).map(|v| v as f32);
        let status = if !state.audio.enabled {
            self.audio_failure.unwrap_or_default()
        } else {
            let rms = self.audio.input_rms();
            let recently_heard = self
                .audio_last_heard
                .is_some_and(|t| now.saturating_duration_since(t) <= AUDIO_SILENT_GRACE);
            if rms >= AUDIO_HEARING_RMS || recently_heard {
                AudioSignalStatus::Hearing
            } else if rms >= AUDIO_SILENT_RMS {
                AudioSignalStatus::VeryQuiet
            } else {
                AudioSignalStatus::Silent
            }
        };
        AudioMonitorState {
            drive,
            raw,
            status,
            device: self.audio.device_name().map(ToOwned::to_owned),
        }
    }

    /// Clears cached media load failures so retried/re-imported assets are loaded again.
    pub fn clear_failed_media(&mut self) {
        self.failed_media_keys.clear();
    }

    /// Uploads the masks that changed and drops those of removed shapes.
    fn sync_masks(&mut self, state: &AppState, gpu: &mut GpuEngine) {
        let surfaces = &state.projection.surfaces;
        self.loaded_masks.retain(|id, _| {
            let used = surfaces.iter().any(|s| s.id == *id && s.mask.is_some());
            if !used {
                gpu.remove_media(&mask_key(id));
            }
            used
        });
        for surface in surfaces {
            let Some(mask) = &surface.mask else {
                continue;
            };
            let loaded = self.loaded_masks.get(&surface.id);
            if loaded.is_some_and(|m| m.is_same_copy(mask)) {
                continue;
            }
            let rgba8: Vec<u8> = mask.pixels().iter().flat_map(|&p| [p; 4]).collect();
            let size = [MASK_WIDTH as u32, MASK_HEIGHT as u32];
            match gpu.upload_media_rgba8(&mask_key(&surface.id), size[0], size[1], &rgba8) {
                Ok(()) => {
                    self.loaded_masks.insert(surface.id.clone(), mask.clone());
                }
                Err(err) => log::warn!("Failed to upload the mask of '{}': {err}", surface.name),
            }
        }
    }

    /// Loads any newly referenced image/video media assets and uploads latest RGBA8 frames to `GpuEngine`.
    pub fn sync_media_textures(&mut self, state: &AppState, gpu: &mut GpuEngine) {
        self.sync_masks(state, gpu);
        let mut needed: HashMap<String, MediaAsset> = HashMap::new();

        let effective = state.effective_authored_scene_state();
        if let Some(asset) = effective.media {
            needed.insert(asset.id.clone(), asset);
        }

        if state.projection.is_on() {
            let ctx = ProjectionSourceContext {
                live_state: Some(state.live_scene_snapshot()),
                media_library: &state.media_library,
                scenes: &state.scenes,
                user_presets: &state.user_presets,
                builtin_presets: builtin_presets(),
                active_scene_id: state.active_authored_scene_id(),
                active_scene_draft_state: state.active_authored_scene_draft_state(),
            };
            for def in collect_projection_source_definitions(&state.projection.surfaces, &ctx) {
                if let Some(asset) = def.media_descriptor {
                    needed.insert(asset.id.clone(), asset);
                }
            }
        }

        // Prune video decoders that are no longer needed by any active source.
        self.video_decoders.retain(|id, _| needed.contains_key(id));
        self.shown_videos.retain(|id| needed.contains_key(id));

        // Prune static GPU textures removed from both active sources and mediaLibrary.
        let library_ids: HashSet<&str> =
            state.media_library.iter().map(|a| a.id.as_str()).collect();
        let stale_keys: Vec<String> = self
            .loaded_media_dims
            .keys()
            .filter(|id| !needed.contains_key(*id) && !library_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for key in stale_keys {
            self.loaded_media_dims.remove(&key);
            self.failed_media_keys.remove(&key);
            gpu.remove_media(&key);
        }

        for (id, asset) in needed {
            if asset.src.is_empty() || self.failed_media_keys.contains(&id) {
                continue;
            }
            match asset.media_type {
                MediaKind::Image => {
                    if self.loaded_media_dims.contains_key(&id) {
                        continue;
                    }
                    match load_image(&asset.src) {
                        Ok(img) => {
                            if let Err(err) =
                                gpu.upload_media_rgba8(&id, img.width, img.height, &img.rgba8)
                            {
                                log::warn!("Failed to upload image texture '{id}': {err}");
                                self.failed_media_keys.insert(id);
                            } else {
                                self.loaded_media_dims.insert(id, (img.width, img.height));
                            }
                        }
                        Err(err) => {
                            log::warn!("Failed to decode image '{}': {err}", asset.name);
                            self.media_problem = Some(format!("Could not open {}", asset.name));
                            self.failed_media_keys.insert(id);
                        }
                    }
                }
                MediaKind::Video => {
                    if !self.video_decoders.contains_key(&id) {
                        let path = file_url_to_path(&asset.src)
                            .unwrap_or_else(|_| PathBuf::from(&asset.src));
                        match FfmpegVideoDecoder::start(&path) {
                            Ok(decoder) => {
                                let meta = decoder.metadata();
                                self.loaded_media_dims
                                    .insert(id.clone(), (meta.width, meta.height));
                                self.video_decoders.insert(id.clone(), decoder);
                            }
                            Err(err) => {
                                log::warn!("Failed to start video decoder '{}': {err}", asset.name);
                                self.media_problem =
                                    Some(format!("Could not open {}: {err}", asset.name));
                                self.failed_media_keys.insert(id);
                                continue;
                            }
                        }
                    }
                    if state.ui.global_pause && self.shown_videos.contains(&id) {
                        continue;
                    }
                    if let Some(decoder) = self.video_decoders.get(&id)
                        && let Some(frame) = decoder.take_latest_frame()
                    {
                        if let Err(err) =
                            gpu.upload_media_rgba8(&id, frame.width, frame.height, &frame.rgba8)
                        {
                            log::warn!("Failed to upload video frame '{id}': {err}");
                        } else {
                            self.shown_videos.insert(id.clone());
                            self.loaded_media_dims
                                .insert(id, (frame.width, frame.height));
                        }
                    }
                }
            }
        }
    }

    /// Renders a full-FX 4K PNG still offscreen and writes it to `output_path`.
    pub fn export_4k_png(
        &self,
        state: &AppState,
        gpu: &mut GpuEngine,
        output_path: &Path,
        long_edge: u32,
    ) -> Result<PathBuf, String> {
        let (sources, surfaces, stage) =
            build_export_frame(state, self.time_sec, &self.gen_clocks.live.settled());
        let bytes = gpu
            .render_4k_png_bytes(&sources, &surfaces, &stage, long_edge.max(64))
            .map_err(|e| e.to_string())?;
        if let Some(parent) = output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(output_path, bytes).map_err(|e| e.to_string())?;
        Ok(output_path.to_path_buf())
    }

    /// Starts streaming GPU stage frames to an `ffmpeg` sidecar recorder.
    pub fn start_recording(
        &mut self,
        state: &mut AppState,
        width: u32,
        height: u32,
        fps: u32,
        format: RecordingFormat,
        output_path: PathBuf,
    ) -> Result<(), String> {
        if self.recorder.is_some() {
            return Ok(());
        }
        let recorder = FfmpegRecorder::start(RecordingConfig {
            width: width.max(2),
            height: height.max(2),
            fps: fps.max(1),
            format,
            output_path,
        })
        .map_err(|e| e.to_string())?;

        self.recorder = Some(recorder);
        state.recording.is_active = true;
        state.recording.progress = 0.0;
        Ok(())
    }

    /// Finalizes any active recording and returns its summary stats.
    pub fn stop_recording(
        &mut self,
        state: &mut AppState,
    ) -> Result<Option<RecordingSummary>, String> {
        state.recording.is_active = false;
        state.recording.progress = 0.0;
        let Some(recorder) = self.recorder.take() else {
            return Ok(None);
        };
        let summary = recorder.stop().map_err(|e| e.to_string())?;
        Ok(Some(summary))
    }

    /// Drains ready frames from `GpuEngine`'s non-blocking capture tap into `FfmpegRecorder`.
    pub fn pump_recording_frames(&mut self, state: &mut AppState, gpu: &mut GpuEngine) {
        let Some(ref recorder) = self.recorder else {
            return;
        };
        while let Some(frame) = gpu.poll_captured_rgba_frame() {
            recorder.submit_frame(frame.width, frame.height, frame.rgba8);
        }
        state.recording.progress = recorder.elapsed_secs();
    }

    /// Marks state as modified so debounced autosave (500ms trailing / 2000ms max wait) fires.
    pub fn mark_autosave_dirty(&mut self) {
        let now = Instant::now();
        self.autosave_dirty_since.get_or_insert(now);
        self.autosave_last_change = Some(now);
    }

    /// Writes `lumen-storage.json` if the trailing debounce or max-wait deadline has elapsed.
    pub fn poll_autosave(&mut self, state: &mut AppState) {
        let (Some(first), Some(last)) = (self.autosave_dirty_since, self.autosave_last_change)
        else {
            return;
        };
        let now = Instant::now();
        if now.duration_since(last) >= AUTOSAVE_DEBOUNCE
            || now.duration_since(first) >= AUTOSAVE_MAX_WAIT
        {
            self.flush_autosave(state);
        }
    }

    /// Immediately writes `lumen-storage.json` if dirty (call on window close / exit).
    pub fn flush_autosave(&mut self, state: &mut AppState) {
        if self.autosave_dirty_since.is_none() {
            return;
        }
        self.autosave_dirty_since = None;
        self.autosave_last_change = None;
        match save_storage_to_path(state, &self.storage_path) {
            Ok(()) => {
                // What was said about opening the file stays.
                if state.ui.storage_notice.as_deref() == Some(SAVE_FAILED) {
                    state.ui.storage_notice = None;
                }
            }
            Err(err) => {
                log::error!("Could not save state to {:?}: {err}", self.storage_path);
                state.ui.storage_notice = Some(SAVE_FAILED.to_string());
            }
        }
    }
}

fn why_failed(err: &AudioError) -> AudioSignalStatus {
    match err {
        AudioError::OpenFile { .. } | AudioError::DecodeFile { .. } => AudioSignalStatus::BadFile,
        _ => AudioSignalStatus::NoDevice,
    }
}

fn change_look(state: &mut AppState, action: GamepadAction) {
    match action {
        GamepadAction::Hit | GamepadAction::Undo | GamepadAction::SaveLook => {}
        GamepadAction::ToggleFreeze => {
            state.ui.global_pause = !state.ui.global_pause;
        }
        GamepadAction::ToggleSymmetry => {
            state.set_symmetry(|s| s.enabled = !s.enabled);
        }
        GamepadAction::ToggleInvert => {
            state.set_effects(|e| e.invert = if e.invert > 0.0 { 0.0 } else { 100.0 });
        }
        GamepadAction::Randomize => {
            state.randomize();
        }
        GamepadAction::PrevGenerator => {
            let cur = state
                .effective_authored_scene_state()
                .generator
                .generator_type;
            state.set_generator(|g| g.choose(next_pattern(cur, -1)));
        }
        GamepadAction::NextGenerator => {
            let cur = state
                .effective_authored_scene_state()
                .generator
                .generator_type;
            state.set_generator(|g| g.choose(next_pattern(cur, 1)));
        }
        GamepadAction::PrevSymmetry => {
            let cur = state
                .effective_authored_scene_state()
                .symmetry
                .symmetry_type;
            let idx = SYMMETRY_CYCLE.iter().position(|&s| s == cur).unwrap_or(0);
            let prev = SYMMETRY_CYCLE[(idx + SYMMETRY_CYCLE.len() - 1) % SYMMETRY_CYCLE.len()];
            state.set_symmetry(|s| s.symmetry_type = prev);
        }
        GamepadAction::NextSymmetry => {
            let cur = state
                .effective_authored_scene_state()
                .symmetry
                .symmetry_type;
            let idx = SYMMETRY_CYCLE.iter().position(|&s| s == cur).unwrap_or(0);
            let next = SYMMETRY_CYCLE[(idx + 1) % SYMMETRY_CYCLE.len()];
            state.set_symmetry(|s| s.symmetry_type = next);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_buttons_reach_the_picture_the_store_and_undo() {
        let mut runtime = EngineRuntime::new(PathBuf::new());
        let mut state = AppState::default();
        let before = state.clone();

        // A hit changes no setting, so there is nothing to save.
        assert!(!runtime.press(&mut state, GamepadAction::Hit));
        assert_eq!(runtime.pulse.levels(&state.audio)[0], 1.0);
        assert!(!runtime.press(&mut state, GamepadAction::Undo));
        assert!(!runtime.press(&mut state, GamepadAction::SaveLook));
        assert_eq!(
            runtime.pressed,
            [GamepadAction::Undo, GamepadAction::SaveLook]
        );
        assert_eq!(state.ui.global_pause, before.ui.global_pause);

        assert!(runtime.press(&mut state, GamepadAction::ToggleFreeze));
        assert!(state.ui.global_pause);
        assert!(runtime.press(&mut state, GamepadAction::ToggleSymmetry));
        assert_ne!(state.symmetry.enabled, before.symmetry.enabled);
        assert!(state.undo());
        assert_eq!(state.symmetry.enabled, before.symmetry.enabled);
    }
}
