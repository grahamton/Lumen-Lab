//! `ffmpeg` sidecar video decoding (looped RGBA8 frames) and recording (`.webm` / `.mp4`).

use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, TrySendError, bounded};
use parking_lot::Mutex;
use thiserror::Error;

const RECORDER_QUEUE_CAPACITY: usize = 4;
const FIT_THREADS: usize = 4;

/// Discovered `ffmpeg` (and optional `ffprobe`) executable paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

/// Probed video stream metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoMetadata {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

/// Single decoded RGBA8 video frame ready for `wgpu` texture upload.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub aspect: f32,
    pub frame_index: u64,
    pub rgba8: Vec<u8>,
}

/// Output container/codec target for [`FfmpegRecorder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingFormat {
    /// `.webm` using `libvpx-vp9` (realtime preset).
    Webm,
    /// `.mp4` using hardware H.264 (`h264_nvenc` / `h264_amf` / `h264_qsv` / `h264_videotoolbox`)
    /// with software fallback (`libx264` / `libopenh264`).
    Mp4,
}

/// Configuration for [`FfmpegRecorder::start`].
#[derive(Debug, Clone)]
pub struct RecordingConfig {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub format: RecordingFormat,
    pub output_path: PathBuf,
}

/// Summary returned when [`FfmpegRecorder::stop`] completes.
#[derive(Debug, Clone)]
pub struct RecordingSummary {
    pub output_path: PathBuf,
    pub encoder: String,
    pub frames_written: u64,
    pub dropped_frames: u64,
    pub duration_secs: f64,
}

/// Errors returned by `ffmpeg` discovery, decoding, or recording.
#[derive(Debug, Error)]
pub enum VideoError {
    #[error("ffmpeg executable not found on PATH or alongside application binary")]
    FfmpegNotFound,
    #[error("failed to probe video metadata for {path:?}: {reason}")]
    ProbeFailed { path: PathBuf, reason: String },
    #[error("invalid video dimensions: {width}x{height}")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("failed to spawn ffmpeg process: {0}")]
    Spawn(#[from] std::io::Error),
    #[error("ffmpeg exited with status {0}")]
    EncoderExit(String),
}

/// Configures a child `Command` so Windows does not flash a console window (`CREATE_NO_WINDOW`).
#[cfg(windows)]
fn configure_no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn configure_no_window(_cmd: &mut Command) {}

/// Searches for `ffmpeg` (and optional `ffprobe`) adjacent to the current executable first, then on `PATH`.
pub fn find_ffmpeg() -> Option<FfmpegPaths> {
    let ffmpeg_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let ffprobe_name = if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    };

    // 1) Bundled sidecar adjacent to executable.
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join(ffmpeg_name);
        if candidate.is_file() {
            let probe = dir.join(ffprobe_name);
            return Some(FfmpegPaths {
                ffmpeg: candidate,
                ffprobe: probe.is_file().then_some(probe),
            });
        }
    }

    // 2) System PATH lookup.
    let path_var = env::var_os("PATH")?;
    let mut found_ffmpeg = None;
    let mut found_ffprobe = None;

    for dir in env::split_paths(&path_var) {
        if found_ffmpeg.is_none() {
            let candidate = dir.join(ffmpeg_name);
            if candidate.is_file() {
                found_ffmpeg = Some(candidate);
            }
        }
        if found_ffprobe.is_none() {
            let candidate = dir.join(ffprobe_name);
            if candidate.is_file() {
                found_ffprobe = Some(candidate);
            }
        }
        if found_ffmpeg.is_some() && found_ffprobe.is_some() {
            break;
        }
    }

    found_ffmpeg.map(|ffmpeg| FfmpegPaths {
        ffmpeg,
        ffprobe: found_ffprobe,
    })
}

/// Probes video dimensions and frame rate using `ffprobe` (or `ffmpeg -i` fallback).
pub fn probe_video(path: &Path) -> Result<VideoMetadata, VideoError> {
    let paths = find_ffmpeg().ok_or(VideoError::FfmpegNotFound)?;

    if let Some(ffprobe) = &paths.ffprobe {
        let mut cmd = Command::new(ffprobe);
        configure_no_window(&mut cmd);
        let output = cmd
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,r_frame_rate,avg_frame_rate",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()?;

        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Some(meta) = parse_ffprobe_kv(&stdout) {
                return Ok(meta);
            }
        }
    }

    // Fallback: parse `ffmpeg -i <path>` stderr header.
    let mut cmd = Command::new(&paths.ffmpeg);
    configure_no_window(&mut cmd);
    let output = cmd
        .arg("-hide_banner")
        .arg("-i")
        .arg(path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_ffmpeg_header(&stderr).ok_or_else(|| VideoError::ProbeFailed {
        path: path.to_path_buf(),
        reason: "could not parse video stream width/height".to_string(),
    })
}

fn parse_ffprobe_kv(text: &str) -> Option<VideoMetadata> {
    let mut width = None;
    let mut height = None;
    let mut avg_fps = None;
    let mut r_fps = None;

    for line in text.lines() {
        let Some((key, val)) = line.trim().split_once('=') else {
            continue;
        };
        match key {
            "width" => width = val.parse::<u32>().ok(),
            "height" => height = val.parse::<u32>().ok(),
            "avg_frame_rate" => avg_fps = parse_rational_fps(val),
            "r_frame_rate" => r_fps = parse_rational_fps(val),
            _ => {}
        }
    }

    let w = width?;
    let h = height?;
    if w == 0 || h == 0 {
        return None;
    }
    let fps = avg_fps.or(r_fps).unwrap_or(30.0).clamp(1.0, 120.0);
    Some(VideoMetadata {
        width: w,
        height: h,
        fps,
    })
}

fn parse_rational_fps(s: &str) -> Option<f64> {
    if let Some((num, den)) = s.split_once('/') {
        let n = num.parse::<f64>().ok()?;
        let d = den.parse::<f64>().ok()?;
        if d > 0.0 && n > 0.0 {
            Some(n / d)
        } else {
            None
        }
    } else {
        let v = s.parse::<f64>().ok()?;
        (v > 0.0).then_some(v)
    }
}

fn parse_ffmpeg_header(stderr: &str) -> Option<VideoMetadata> {
    for line in stderr.lines() {
        if !line.contains("Video:") {
            continue;
        }
        let mut dims = None;
        let mut fps = None;
        for part in line.split(',') {
            let trimmed = part.trim();
            if dims.is_none() {
                // Token like `1920x1080` or `1920x1080 [SAR 1:1 DAR 16:9]`.
                let first = trimmed.split_whitespace().next().unwrap_or("");
                if let Some((w_str, h_str)) = first.split_once('x')
                    && let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>())
                    && w > 0
                    && h > 0
                {
                    dims = Some((w, h));
                }
            }
            if fps.is_none()
                && (trimmed.ends_with(" fps") || trimmed.ends_with(" tbr"))
                && let Some(num) = trimmed.split_whitespace().next()
                && let Ok(v) = num.parse::<f64>()
                && v > 0.0
            {
                fps = Some(v);
            }
        }
        if let Some((width, height)) = dims {
            return Some(VideoMetadata {
                width,
                height,
                fps: fps.unwrap_or(30.0).clamp(1.0, 120.0),
            });
        }
    }
    None
}

/// Looped `ffmpeg` RGBA8 video decoder publishing the latest frame into an atomic/mutex slot.
pub struct FfmpegVideoDecoder {
    metadata: VideoMetadata,
    latest_frame: Arc<Mutex<Option<VideoFrame>>>,
    frame_counter: Arc<AtomicU64>,
    running: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    reader_thread: Option<JoinHandle<()>>,
}

impl FfmpegVideoDecoder {
    /// Starts decoding `path` in an infinite loop (`-stream_loop -1`) at native playback cadence (`-re`).
    pub fn start(path: &Path) -> Result<Self, VideoError> {
        let paths = find_ffmpeg().ok_or(VideoError::FfmpegNotFound)?;
        let metadata = probe_video(path)?;
        if metadata.width == 0 || metadata.height == 0 {
            return Err(VideoError::InvalidDimensions {
                width: metadata.width,
                height: metadata.height,
            });
        }

        let mut cmd = Command::new(&paths.ffmpeg);
        configure_no_window(&mut cmd);
        let mut child = cmd
            .args(["-re", "-stream_loop", "-1", "-i"])
            .arg(path)
            .args([
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-an",
                "-sn",
                "-dn",
                "-loglevel",
                "error",
                "-",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;

        let mut stdout = child.stdout.take().ok_or_else(|| {
            VideoError::EncoderExit("failed to capture ffmpeg stdout".to_string())
        })?;

        let latest_frame = Arc::new(Mutex::new(None));
        let frame_counter = Arc::new(AtomicU64::new(0));
        let running = Arc::new(AtomicBool::new(true));
        let child_slot = Arc::new(Mutex::new(Some(child)));

        let latest_for_thread = Arc::clone(&latest_frame);
        let counter_for_thread = Arc::clone(&frame_counter);
        let running_for_thread = Arc::clone(&running);

        let width = metadata.width;
        let height = metadata.height;
        let frame_bytes = (width as usize) * (height as usize) * 4;
        let aspect = width as f32 / height as f32;

        let reader_thread = thread::Builder::new()
            .name("lumenlab-video-decode".to_string())
            .spawn(move || {
                let mut frame_index = 0u64;
                while running_for_thread.load(Ordering::Relaxed) {
                    let mut buf = vec![0u8; frame_bytes];
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    frame_index += 1;
                    *latest_for_thread.lock() = Some(VideoFrame {
                        width,
                        height,
                        aspect,
                        frame_index,
                        rgba8: buf,
                    });
                    counter_for_thread.store(frame_index, Ordering::Release);
                }
                running_for_thread.store(false, Ordering::Release);
            })?;

        Ok(Self {
            metadata,
            latest_frame,
            frame_counter,
            running,
            child: child_slot,
            reader_thread: Some(reader_thread),
        })
    }

    pub fn metadata(&self) -> VideoMetadata {
        self.metadata
    }

    /// Monotonic frame counter — compare against your last uploaded index to skip redundant uploads.
    pub fn latest_frame_index(&self) -> u64 {
        self.frame_counter.load(Ordering::Acquire)
    }

    /// Takes the latest decoded RGBA8 frame if one is available since the last call.
    pub fn take_latest_frame(&self) -> Option<VideoFrame> {
        self.latest_frame.lock().take()
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
}

impl Drop for FfmpegVideoDecoder {
    fn drop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(mut child) = self.child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Probes `ffmpeg -encoders` to pick the best available H.264 encoder for `.mp4` recording.
pub fn probe_available_h264_encoder(ffmpeg: &Path) -> &'static str {
    let mut cmd = Command::new(ffmpeg);
    configure_no_window(&mut cmd);
    let output = match cmd
        .args(["-hide_banner", "-encoders"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    {
        Ok(o) => o,
        Err(_) => return "libx264",
    };

    let list = String::from_utf8_lossy(&output.stdout);
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["h264_videotoolbox", "libx264", "libopenh264"]
    } else {
        &[
            "h264_nvenc",
            "h264_amf",
            "h264_qsv",
            "libx264",
            "libopenh264",
        ]
    };

    for &enc in candidates {
        if list.contains(enc) {
            return enc;
        }
    }
    "libx264"
}

struct RawFrame {
    size: [usize; 2],
    rgba8: Vec<u8>,
}

/// How many frames to write so that a picture from `at` lands at the right time of a recording
/// that has `written` frames. 0 skips a picture that comes too soon, and more than 1 fills a gap.
/// A picture may be a little early or late, so that small delays neither skip nor repeat one.
fn copies_due(at: Duration, fps: u32, written: u64) -> u64 {
    let behind = at.as_secs_f64() * f64::from(fps) - written as f64;
    if behind < -0.5 {
        0
    } else if behind < 1.5 {
        1
    } else {
        behind as u64 + 1
    }
}

/// Scales `frame` to fit into `size`, centered on black. `None` if its data is incomplete.
fn fit_frame(frame: RawFrame, size: [usize; 2]) -> Option<Vec<u8>> {
    let [src_w, src_h] = frame.size;
    let [w, h] = size;
    if src_w == 0 || src_h == 0 || frame.rgba8.len() != src_w * src_h * 4 {
        return None;
    }
    if frame.size == size {
        return Some(frame.rgba8);
    }
    let scale = (w as f64 / src_w as f64).min(h as f64 / src_h as f64);
    let fit_w = ((src_w as f64 * scale).round() as usize).clamp(1, w);
    let fit_h = ((src_h as f64 * scale).round() as usize).clamp(1, h);
    let (left, top) = ((w - fit_w) / 2, (h - fit_h) / 2);

    // Source pixel, the next one, and how much of that one to mix in, from 0 to 256.
    let samples = |src: usize, fit: usize| -> Vec<(usize, usize, u32)> {
        (0..fit)
            .map(|i| {
                let at = ((i as f64 + 0.5) * src as f64 / fit as f64 - 0.5).max(0.0);
                let first = (at as usize).min(src - 1);
                let mix = (at.fract() * 256.0) as u32;
                (first, (first + 1).min(src - 1), mix)
            })
            .collect()
    };
    let columns = samples(src_w, fit_w);
    let mut fitted = [0, 0, 0, 255].repeat(w * h);
    let rows = samples(src_h, fit_h);
    let draw_row = |line: &mut [u8], (y0, y1, mix_y): (usize, usize, u32)| {
        let upper = &frame.rgba8[y0 * src_w * 4..][..src_w * 4];
        let lower = &frame.rgba8[y1 * src_w * 4..][..src_w * 4];
        let pixels = line[left * 4..][..fit_w * 4].as_chunks_mut::<4>().0;
        for (pixel, &(x0, x1, mix_x)) in pixels.iter_mut().zip(&columns) {
            for (channel, value) in pixel.iter_mut().enumerate() {
                let across = |line: &[u8]| {
                    u32::from(line[x0 * 4 + channel]) * (256 - mix_x)
                        + u32::from(line[x1 * 4 + channel]) * mix_x
                };
                *value = ((across(upper) * (256 - mix_y) + across(lower) * mix_y) >> 16) as u8;
            }
        }
    };
    // One thread is too slow for 60 frames per second.
    let band = fit_h.div_ceil(FIT_THREADS);
    let lines = &mut fitted[top * w * 4..][..fit_h * w * 4];
    thread::scope(|scope| {
        for (lines, rows) in lines.chunks_mut(band * w * 4).zip(rows.chunks(band)) {
            let draw_row = &draw_row;
            scope.spawn(move || {
                for (line, &row) in lines.chunks_exact_mut(w * 4).zip(rows) {
                    draw_row(line, row);
                }
            });
        }
    });
    Some(fitted)
}

/// Real-time RGBA8 video recorder streaming frames over a bounded channel to an `ffmpeg` sidecar.
pub struct FfmpegRecorder {
    config: RecordingConfig,
    encoder: String,
    /// Pictures and their time in the recording. No picture marks the end.
    frame_tx: Option<Sender<(Duration, Option<RawFrame>)>>,
    frames_written: Arc<AtomicU64>,
    dropped_frames: Arc<AtomicU64>,
    started_at: Instant,
    writer_thread: Option<JoinHandle<Result<(), VideoError>>>,
}

impl FfmpegRecorder {
    /// Spawns `ffmpeg` and its dedicated writer thread for the requested [`RecordingConfig`].
    pub fn start(config: RecordingConfig) -> Result<Self, VideoError> {
        if config.width == 0 || config.height == 0 {
            return Err(VideoError::InvalidDimensions {
                width: config.width,
                height: config.height,
            });
        }

        let paths = find_ffmpeg().ok_or(VideoError::FfmpegNotFound)?;
        let size_arg = format!("{}x{}", config.width, config.height);
        let fps_arg = config.fps.max(1).to_string();

        let (encoder, codec_args): (&str, Vec<&str>) = match config.format {
            RecordingFormat::Webm => (
                "libvpx-vp9",
                vec![
                    "-c:v",
                    "libvpx-vp9",
                    "-deadline",
                    "realtime",
                    "-cpu-used",
                    "6",
                    "-b:v",
                    "0",
                    "-crf",
                    "30",
                    "-pix_fmt",
                    "yuv420p",
                ],
            ),
            RecordingFormat::Mp4 => {
                let enc = probe_available_h264_encoder(&paths.ffmpeg);
                let mut args = vec![
                    "-c:v",
                    enc,
                    "-pix_fmt",
                    "yuv420p",
                    "-movflags",
                    "+faststart",
                ];
                if enc == "libx264" {
                    args.extend(["-preset", "veryfast", "-crf", "20"]);
                }
                (enc, args)
            }
        };

        let mut cmd = Command::new(&paths.ffmpeg);
        configure_no_window(&mut cmd);
        let mut child = cmd
            .args([
                "-y",
                "-loglevel",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &size_arg,
                "-r",
                &fps_arg,
                "-i",
                "-",
            ])
            .args(&codec_args)
            .arg(&config.output_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;

        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| VideoError::EncoderExit("failed to open ffmpeg stdin".to_string()))?;

        let (frame_tx, frame_rx) = bounded::<(Duration, Option<RawFrame>)>(RECORDER_QUEUE_CAPACITY);
        let frames_written = Arc::new(AtomicU64::new(0));
        let frames_written_worker = Arc::clone(&frames_written);
        let size = [config.width as usize, config.height as usize];
        let fps = config.fps.max(1);

        let writer_thread = thread::Builder::new()
            .name("lumenlab-video-encode".to_string())
            .spawn(move || -> Result<(), VideoError> {
                // The picture before this one, which fills any gap between them.
                let mut last: Option<Vec<u8>> = None;
                let mut written = 0;
                while let Ok((at, frame)) = frame_rx.recv() {
                    let copies = copies_due(at, fps, written);
                    if copies == 0 {
                        continue;
                    }
                    let picture = match frame {
                        Some(frame) => match fit_frame(frame, size) {
                            Some(rgba8) => rgba8,
                            None => continue,
                        },
                        None => match last.take() {
                            Some(rgba8) => rgba8,
                            None => break,
                        },
                    };
                    let gap = last.as_ref().unwrap_or(&picture);
                    if (1..copies).any(|_| stdin.write_all(gap).is_err())
                        || stdin.write_all(&picture).is_err()
                    {
                        break;
                    }
                    written += copies;
                    frames_written_worker.store(written, Ordering::Relaxed);
                    last = Some(picture);
                }
                let _ = stdin.flush();
                drop(stdin);

                let output = child.wait_with_output()?;
                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    return Err(VideoError::EncoderExit(format!(
                        "{}: {}",
                        output.status,
                        stderr.trim()
                    )));
                }
                Ok(())
            })?;

        Ok(Self {
            config,
            encoder: encoder.to_string(),
            frame_tx: Some(frame_tx),
            frames_written,
            dropped_frames: Arc::new(AtomicU64::new(0)),
            started_at: Instant::now(),
            writer_thread: Some(writer_thread),
        })
    }

    /// Non-blocking frame submission. A frame of another size than the recording is fitted into
    /// it, as the window or the projector may change while recording. Drops the frame (and increments `dropped_frames`) if the
    /// bounded encoder queue is full so the live render loop never stalls.
    pub fn submit_frame(&self, width: u32, height: u32, rgba8: Vec<u8>) -> bool {
        let Some(tx) = &self.frame_tx else {
            return false;
        };
        let frame = RawFrame {
            size: [width as usize, height as usize],
            rgba8,
        };
        match tx.try_send((self.started_at.elapsed(), Some(frame))) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                self.dropped_frames.fetch_add(1, Ordering::Relaxed);
                false
            }
        }
    }

    pub fn elapsed_secs(&self) -> f64 {
        self.started_at.elapsed().as_secs_f64()
    }

    pub fn frames_written(&self) -> u64 {
        self.frames_written.load(Ordering::Relaxed)
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    pub fn encoder_name(&self) -> &str {
        &self.encoder
    }

    /// Finalizes the recording, waits for `ffmpeg` to flush and write container headers, and returns summary stats.
    pub fn stop(mut self) -> Result<RecordingSummary, VideoError> {
        let duration = self.started_at.elapsed();
        if let Some(tx) = self.frame_tx.take() {
            // Holds the last picture up to here.
            let _ = tx.send((duration, None));
        }
        if let Some(handle) = self.writer_thread.take() {
            match handle.join() {
                Ok(result) => result?,
                Err(_) => {
                    return Err(VideoError::EncoderExit(
                        "video writer thread panicked".to_string(),
                    ));
                }
            }
        }
        Ok(RecordingSummary {
            output_path: self.config.output_path.clone(),
            encoder: self.encoder.clone(),
            frames_written: self.frames_written(),
            dropped_frames: self.dropped_frames(),
            duration_secs: duration.as_secs_f64(),
        })
    }
}

impl Drop for FfmpegRecorder {
    fn drop(&mut self) {
        self.frame_tx.take();
        if let Some(handle) = self.writer_thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_play_at_the_speed_they_were_made() {
        // Whatever the rate of the pictures, ten seconds of them fill ten seconds.
        for source_fps in [24.0, 32.0, 60.0, 72.0, 144.0] {
            for fps in [30, 60] {
                let mut written = 0;
                for i in 0..(10.0 * source_fps) as u32 {
                    let at = Duration::from_secs_f64(f64::from(i) / source_fps);
                    written += copies_due(at, fps, written);
                }
                let secs = written as f64 / f64::from(fps);
                assert!((secs - 10.0).abs() < 0.1, "{source_fps} in {fps}: {secs}");
            }
        }

        // Pictures at the right rate that come a little early or late are each written once.
        for i in 0..600 {
            let late = [0.0, 0.006, 0.002, 0.008][i as usize % 4];
            let at = Duration::from_secs_f64(i as f64 / 60.0 + late);
            assert_eq!(copies_due(at, 60, i), 1, "picture {i}");
        }

        // A pause is filled.
        assert_eq!(copies_due(Duration::from_secs(1), 60, 30), 31);
    }

    #[test]
    fn fits_frames_of_another_size_into_the_recording() {
        let frame = |w: usize, h: usize| RawFrame {
            size: [w, h],
            rgba8: [200, 100, 50, 255].repeat(w * h),
        };
        assert_eq!(fit_frame(frame(8, 4), [8, 4]).unwrap().len(), 8 * 4 * 4);

        // A square in a wide recording gets black sides.
        let fitted = fit_frame(frame(10, 10), [8, 4]).unwrap();
        assert_eq!(fitted.len(), 8 * 4 * 4);
        for (i, pixel) in fitted.as_chunks::<4>().0.iter().enumerate() {
            let inside = (2..6).contains(&(i % 8));
            let expected = if inside {
                [200, 100, 50, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(*pixel, expected, "pixel {i}");
        }
        assert_eq!(fit_frame(frame(3, 5), [16, 16]).unwrap().len(), 16 * 16 * 4);

        let mut cut = frame(8, 4);
        cut.rgba8.pop();
        assert!(fit_frame(cut, [8, 4]).is_none());
    }

    #[test]
    fn parses_ffprobe_and_ffmpeg_metadata() {
        let kv = "width=1920\nheight=1080\nr_frame_rate=60/1\navg_frame_rate=60000/1001\n";
        let meta = parse_ffprobe_kv(kv).expect("ffprobe kv");
        assert_eq!(meta.width, 1920);
        assert_eq!(meta.height, 1080);
        assert!((meta.fps - 59.94).abs() < 0.05);

        let stderr = "  Stream #0:0(und): Video: h264 (High), yuv420p, 1280x720 [SAR 1:1 DAR 16:9], 30 fps, 30 tbr";
        let meta2 = parse_ffmpeg_header(stderr).expect("ffmpeg stderr");
        assert_eq!(meta2.width, 1280);
        assert_eq!(meta2.height, 720);
        assert!((meta2.fps - 30.0).abs() < 1e-6);
    }

    #[test]
    fn ffmpeg_discovery_runs_cleanly() {
        // Whether ffmpeg is installed or not on the host machine, discovery must not panic
        // and any discovered path must exist on disk.
        if let Some(paths) = find_ffmpeg() {
            assert!(paths.ffmpeg.is_file());
            if let Some(probe) = paths.ffprobe {
                assert!(probe.is_file());
            }
        }
    }
}
