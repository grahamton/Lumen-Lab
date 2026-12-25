//! Real-time audio capture, looped audio file playback, and Web-Audio-compatible FFT analysis.
//!
//! # Meter Units
//! - [`RawBandLevels`] holds raw Web-Audio-style `0.0..=255.0` band averages (matching
//!   `useAudioAnalyzer.js`'s `getFrequencyData()`).
//! - [`AudioMeters`] holds **normalized `0.0..=1.0`** band levels (`raw / 255.0`), before
//!   applying `audio.sensitivity` or `audio.reactivity.{bass, mid, high}` multipliers.

use std::f32::consts::PI;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_channel::{Receiver, Sender, unbounded};
use realfft::{RealFftPlanner, RealToComplex};
use rodio::{Decoder, OutputStream, Sink, Source};
use rtrb::{Consumer, Producer, RingBuffer};
use thiserror::Error;

/// FFT window size (`2048` samples ≈ 42.7 ms at 48 kHz, ~23.4 Hz per bin).
pub const FFT_SIZE: usize = 2048;
/// Number of frequency bins (`FFT_SIZE / 2 = 1024`).
pub const BIN_COUNT: usize = FFT_SIZE / 2;
/// Default sample rate assumed when an analyzer is created without an audio stream.
pub const DEFAULT_SAMPLE_RATE_HZ: f32 = 48_000.0;
/// Exponential smoothing constant for FFT bin magnitudes.
pub const SMOOTHING_TIME_CONSTANT: f32 = 0.72;
/// Minimum band RMS decibels mapped to `0.0`.
pub const MIN_DECIBELS: f32 = -85.0;
/// Maximum band RMS decibels mapped to `1.0`.
pub const MAX_DECIBELS: f32 = -15.0;
/// Minimum byte bin value required to open the spectral noise gate.
pub const NOISE_FLOOR: u8 = 5;
/// RMS floor (~ -65 dBFS) below which input is treated as silence / room hum.
const RMS_NOISE_FLOOR: f32 = 0.00056;

/// Non-overlapping musical band edges in Hz:
/// - Kick:  35–120 Hz (excludes DC bin 0)
/// - Bass:  120–300 Hz
/// - Mids:  300–3,000 Hz
/// - Highs: 3,000–14,000 Hz (within compressed streaming bandwidth)
const KICK_MIN_HZ: f32 = 35.0;
const KICK_MAX_HZ: f32 = 120.0;
const BASS_MAX_HZ: f32 = 300.0;
const MIDS_MAX_HZ: f32 = 3_000.0;
const HIGHS_MAX_HZ: f32 = 14_000.0;

const RING_CAPACITY: usize = 8192;
/// Without new samples for this long, nothing is playing.
const SILENT_AFTER: Duration = Duration::from_millis(60);

/// Errors returned when starting an audio capture or playback session.
#[derive(Debug, Error)]
pub enum AudioError {
    #[error("no default audio input device available")]
    NoInputDevice,
    #[error("failed to query default audio input configuration: {0}")]
    InputConfig(String),
    #[error("failed to build or start audio input stream: {0}")]
    InputStream(String),
    #[error("failed to open audio output device for file playback: {0}")]
    OutputStream(String),
    #[error("failed to open audio file {path:?}: {source}")]
    OpenFile {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to decode audio file {path:?}: {message}")]
    DecodeFile { path: PathBuf, message: String },
}

/// Audio input source selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioSource {
    /// Default OS microphone / line-in capture. Never routed to speakers.
    Mic,
    /// Whatever the default output device is playing. Windows only.
    System,
    /// Looped audio file playback routed to speakers and tapped for FFT analysis.
    File(PathBuf),
}

/// Status updates emitted by [`AudioEngine`] (device readiness, permission denial, runtime errors).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioStatus {
    Ready,
    Stopped,
    PermissionDenied(String),
    Error(String),
}

/// Raw 3-band FFT averages in Web Audio byte units (`0.0..=255.0`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RawBandLevels {
    pub beat: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

impl RawBandLevels {
    pub const ZERO: Self = Self {
        beat: 0.0,
        low: 0.0,
        mid: 0.0,
        high: 0.0,
    };

    /// Converts raw `0.0..=255.0` band averages into normalized `0.0..=1.0` [`AudioMeters`].
    pub fn normalized(self) -> AudioMeters {
        AudioMeters {
            beat: (self.beat / 255.0).clamp(0.0, 1.0),
            low: (self.low / 255.0).clamp(0.0, 1.0),
            mid: (self.mid / 255.0).clamp(0.0, 1.0),
            high: (self.high / 255.0).clamp(0.0, 1.0),
        }
    }
}

/// Normalized 4-band audio levels (`0.0..=1.0` per band, before pulse tracking or strength scaling).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioMeters {
    /// Sub/kick band (`~35–120 Hz`).
    pub beat: f32,
    /// Bass band (`~120–300 Hz`).
    pub low: f32,
    /// Mids band (`~300–3,000 Hz`).
    pub mid: f32,
    /// Highs band (`~3,000–14,000 Hz`).
    pub high: f32,
}

impl AudioMeters {
    pub const ZERO: Self = Self {
        beat: 0.0,
        low: 0.0,
        mid: 0.0,
        high: 0.0,
    };
}

/// Lock-free, cloneable atomic handle for sharing [`AudioMeters`] and input RMS across threads.
#[derive(Debug, Clone)]
pub struct AtomicAudioMeters {
    /// `[low, mid, high, beat, rms]` stored as `f32::to_bits`.
    inner: Arc<[AtomicU32; 5]>,
}

impl Default for AtomicAudioMeters {
    fn default() -> Self {
        Self::new()
    }
}

impl AtomicAudioMeters {
    pub fn new() -> Self {
        Self {
            inner: Arc::new([
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
                AtomicU32::new(0.0f32.to_bits()),
            ]),
        }
    }

    pub fn load(&self) -> AudioMeters {
        AudioMeters {
            beat: f32::from_bits(self.inner[3].load(Ordering::Relaxed)),
            low: f32::from_bits(self.inner[0].load(Ordering::Relaxed)),
            mid: f32::from_bits(self.inner[1].load(Ordering::Relaxed)),
            high: f32::from_bits(self.inner[2].load(Ordering::Relaxed)),
        }
    }

    /// Reads the latest pre-gate mono input RMS (`0.0..=1.0+`).
    pub fn load_rms(&self) -> f32 {
        f32::from_bits(self.inner[4].load(Ordering::Relaxed))
    }

    pub fn store(&self, meters: AudioMeters) {
        self.inner[0].store(meters.low.to_bits(), Ordering::Relaxed);
        self.inner[3].store(meters.beat.to_bits(), Ordering::Relaxed);
        self.inner[1].store(meters.mid.to_bits(), Ordering::Relaxed);
        self.inner[2].store(meters.high.to_bits(), Ordering::Relaxed);
    }

    pub fn store_with_rms(&self, meters: AudioMeters, rms: f32) {
        self.store(meters);
        self.inner[4].store(rms.to_bits(), Ordering::Relaxed);
    }

    pub fn reset(&self) {
        self.store_with_rms(AudioMeters::ZERO, 0.0);
    }
}

/// Pure-DSP 2048-sample FFT analyzer splitting mono audio into four non-overlapping musical bands.
///
/// Pipeline per frame:
/// 1. RMS silence gate (`-65 dBFS`) so silence and low room hum rest cleanly at zero
/// 2. Blackman window ($\alpha = 0.16$) + 2048-point real-to-complex FFT → 1024 bins
/// 3. Per-bin EMA smoothing and dB-to-byte mapping (`[-85, -15]` dB → `u8 [0..255]`)
/// 4. Sample-rate-aware non-overlapping musical bands:
///    - Kick:  35–120 Hz (excluding DC)
///    - Bass:  120–300 Hz
///    - Mids:  300–3,000 Hz
///    - Highs: 3,000–14,000 Hz
pub struct FftAnalyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    sample_rate_hz: f32,
    window: [f32; FFT_SIZE],
    input_buf: Vec<f32>,
    spectrum_buf: Vec<realfft::num_complex::Complex<f32>>,
    scratch_buf: Vec<realfft::num_complex::Complex<f32>>,
    smoothed: [f32; BIN_COUNT],
    byte_bins: [u8; BIN_COUNT],
    last_rms: f32,
}

impl Default for FftAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl FftAnalyzer {
    pub fn new() -> Self {
        Self::with_sample_rate(DEFAULT_SAMPLE_RATE_HZ)
    }

    pub fn with_sample_rate(sample_rate_hz: f32) -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let input_buf = fft.make_input_vec();
        let spectrum_buf = fft.make_output_vec();
        let scratch_buf = fft.make_scratch_vec();

        // Standard Blackman window (alpha = 0.16 => a0 = 0.42, a1 = 0.5, a2 = 0.08).
        let mut window = [0.0f32; FFT_SIZE];
        let n_minus_1 = (FFT_SIZE - 1) as f32;
        for (i, w) in window.iter_mut().enumerate() {
            let phase = 2.0 * PI * (i as f32) / n_minus_1;
            *w = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
        }

        Self {
            fft,
            sample_rate_hz: sample_rate_hz.max(8_000.0),
            window,
            input_buf,
            spectrum_buf,
            scratch_buf,
            smoothed: [0.0; BIN_COUNT],
            byte_bins: [0; BIN_COUNT],
            last_rms: 0.0,
        }
    }

    /// Resets smoothed bin history and cached byte spectrum to zero.
    pub fn reset(&mut self) {
        self.smoothed.fill(0.0);
        self.byte_bins.fill(0);
        self.last_rms = 0.0;
    }

    /// Returns the most recent byte frequency spectrum (`0..=255`).
    pub fn byte_bins(&self) -> &[u8; BIN_COUNT] {
        &self.byte_bins
    }

    /// Returns the pre-gate mono RMS amplitude of the most recent analyzed window.
    pub fn last_rms(&self) -> f32 {
        self.last_rms
    }

    fn hz_to_bin(&self, hz: f32) -> usize {
        ((hz * FFT_SIZE as f32) / self.sample_rate_hz)
            .round()
            .clamp(1.0, BIN_COUNT as f32) as usize
    }

    /// Processes a 2048-sample mono PCM window and returns raw `0.0..=255.0` 4-band levels.
    pub fn analyze_window(&mut self, samples: &[f32; FFT_SIZE]) -> RawBandLevels {
        let mean_sq: f32 = samples.iter().map(|&s| s * s).sum::<f32>() / (FFT_SIZE as f32);
        let rms = mean_sq.sqrt();
        self.last_rms = rms;

        for i in 0..FFT_SIZE {
            self.input_buf[i] = samples[i] * self.window[i];
        }

        let _ = self.fft.process_with_scratch(
            &mut self.input_buf,
            &mut self.spectrum_buf,
            &mut self.scratch_buf,
        );

        let inv_n = 1.0 / (FFT_SIZE as f32);
        let db_range = MAX_DECIBELS - MIN_DECIBELS;
        let alpha = SMOOTHING_TIME_CONSTANT;
        let one_minus_alpha = 1.0 - alpha;

        for i in 0..BIN_COUNT {
            let mag = self.spectrum_buf[i].norm() * inv_n;
            let smoothed = alpha * self.smoothed[i] + one_minus_alpha * mag;
            self.smoothed[i] = smoothed;

            let byte_val = if smoothed > 0.0 {
                let db = 20.0 * smoothed.log10();
                let scaled = ((db - MIN_DECIBELS) / db_range) * 255.0;
                scaled.clamp(0.0, 255.0) as u8
            } else {
                0
            };
            self.byte_bins[i] = byte_val;
        }

        if rms < RMS_NOISE_FLOOR {
            return RawBandLevels::ZERO;
        }

        let kick_start = self.hz_to_bin(KICK_MIN_HZ).max(1);
        let kick_end = self
            .hz_to_bin(KICK_MAX_HZ)
            .max(kick_start + 1)
            .min(BIN_COUNT);
        let bass_end = self.hz_to_bin(BASS_MAX_HZ).max(kick_end + 1).min(BIN_COUNT);
        let mids_end = self.hz_to_bin(MIDS_MAX_HZ).max(bass_end + 1).min(BIN_COUNT);
        let highs_end = self
            .hz_to_bin(HIGHS_MAX_HZ)
            .max(mids_end + 1)
            .min(BIN_COUNT);

        // Sum-of-squares band magnitude (invariant to FFT bin count for both narrow tones
        // and broadband percussion; one-sided windowed spectrum sits ~8 dB under time-domain RMS).
        let band_level = |start: usize, end: usize| -> f32 {
            let slice = &self.smoothed[start..end];
            if slice.is_empty() {
                return 0.0;
            }
            let sum_sq: f32 = slice.iter().map(|&m| m * m).sum();
            let band_rms = sum_sq.sqrt();
            if band_rms <= 0.0 {
                return 0.0;
            }
            let db = 20.0 * band_rms.log10();
            (((db - MIN_DECIBELS) / db_range) * 255.0).clamp(0.0, 255.0)
        };

        RawBandLevels {
            beat: band_level(kick_start, kick_end),
            low: band_level(kick_end, bass_end),
            mid: band_level(bass_end, mids_end),
            high: band_level(mids_end, highs_end),
        }
    }
}

/// Manages live microphone capture or looped audio file playback + background FFT analysis.
pub struct AudioEngine {
    meters: AtomicAudioMeters,
    status_tx: Sender<AudioStatus>,
    status_rx: Receiver<AudioStatus>,
    device_name: Option<String>,
    stop_flag: Option<Arc<AtomicBool>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    pub fn new() -> Self {
        let (status_tx, status_rx) = unbounded();
        Self {
            meters: AtomicAudioMeters::new(),
            status_tx,
            status_rx,
            device_name: None,
            stop_flag: None,
            worker: None,
        }
    }

    /// Returns a cloneable lock-free handle to read normalized `0.0..=1.0` meters from any thread.
    pub fn meters_handle(&self) -> AtomicAudioMeters {
        self.meters.clone()
    }

    /// Reads the latest normalized `0.0..=1.0` audio band levels.
    pub fn meters(&self) -> AudioMeters {
        self.meters.load()
    }

    /// Reads the latest pre-gate mono input RMS amplitude (`0.0..=1.0+`).
    pub fn input_rms(&self) -> f32 {
        self.meters.load_rms()
    }

    /// Name of the active capture device or file, if known.
    pub fn device_name(&self) -> Option<&str> {
        self.device_name.as_deref()
    }

    /// Returns a receiver for status/error notifications.
    pub fn status_receiver(&self) -> Receiver<AudioStatus> {
        self.status_rx.clone()
    }

    /// Drains any pending status/error notifications.
    pub fn poll_status(&self) -> Vec<AudioStatus> {
        self.status_rx.try_iter().collect()
    }

    /// Returns true if an audio capture or playback worker is currently active.
    pub fn is_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|h| !h.is_finished())
    }

    /// Starts audio analysis for the given [`AudioSource`], tearing down any prior session first.
    pub fn start(&mut self, source: AudioSource) -> Result<(), AudioError> {
        self.stop();

        let (producer, consumer) = RingBuffer::<f32>::new(RING_CAPACITY);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_for_worker = Arc::clone(&stop_flag);
        let meters_for_worker = self.meters.clone();
        let status_tx = self.status_tx.clone();

        // Synchronously wait for stream/decoder initialization so callers get immediate errors.
        let (init_tx, init_rx) =
            crossbeam_channel::bounded::<Result<Option<String>, AudioError>>(1);

        let worker = thread::Builder::new()
            .name("lumenlab-audio".to_string())
            .spawn(move || {
                run_audio_worker(
                    source,
                    producer,
                    consumer,
                    stop_for_worker,
                    meters_for_worker,
                    status_tx,
                    init_tx,
                );
            })
            .map_err(|e| AudioError::InputStream(e.to_string()))?;

        match init_rx.recv() {
            Ok(Ok(device_name)) => {
                self.device_name = device_name;
                self.stop_flag = Some(stop_flag);
                self.worker = Some(worker);
                Ok(())
            }
            Ok(Err(err)) => {
                let _ = worker.join();
                Err(err)
            }
            Err(_) => {
                let _ = worker.join();
                Err(AudioError::InputStream(
                    "audio worker terminated during initialization".to_string(),
                ))
            }
        }
    }

    /// Stops any active capture/playback stream, releases hardware handles, and zeroes meters.
    pub fn stop(&mut self) {
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::SeqCst);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.device_name = None;
        self.meters.reset();
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_audio_worker(
    source: AudioSource,
    producer: Producer<f32>,
    mut consumer: Consumer<f32>,
    stop_flag: Arc<AtomicBool>,
    meters: AtomicAudioMeters,
    status_tx: Sender<AudioStatus>,
    init_tx: Sender<Result<Option<String>, AudioError>>,
) {
    // Keep the active stream/sink alive for the duration of the loop.
    enum ActiveBackend {
        Capture(cpal::Stream),
        File { _output: OutputStream, sink: Sink },
    }

    let (backend, sample_rate_hz, device_name) = match source {
        AudioSource::Mic | AudioSource::System => {
            match build_capture_stream(source == AudioSource::System, producer, status_tx.clone()) {
                Ok((stream, sample_rate_hz, name)) => {
                    (ActiveBackend::Capture(stream), sample_rate_hz, name)
                }
                Err(err) => {
                    notify_audio_error(&status_tx, &err);
                    let _ = init_tx.send(Err(err));
                    return;
                }
            }
        }
        AudioSource::File(path) => match build_file_playback(path, producer) {
            Ok((output, sink, sample_rate_hz, name)) => (
                ActiveBackend::File {
                    _output: output,
                    sink,
                },
                sample_rate_hz,
                name,
            ),
            Err(err) => {
                notify_audio_error(&status_tx, &err);
                let _ = init_tx.send(Err(err));
                return;
            }
        },
    };

    let _ = status_tx.send(AudioStatus::Ready);
    let _ = init_tx.send(Ok(device_name));

    let mut analyzer = FftAnalyzer::with_sample_rate(sample_rate_hz);
    let mut sliding = [0.0f32; FFT_SIZE];
    let mut scratch = [0.0f32; FFT_SIZE];
    let mut last_data = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        let mut drained_any = false;
        while let Ok(chunk) = consumer.read_chunk(consumer.slots().min(scratch.len())) {
            let (first, second) = chunk.as_slices();
            let count = first.len() + second.len();
            if count == 0 {
                break;
            }
            scratch[..first.len()].copy_from_slice(first);
            scratch[first.len()..count].copy_from_slice(second);
            chunk.commit_all();

            if count >= FFT_SIZE {
                sliding.copy_from_slice(&scratch[count - FFT_SIZE..count]);
            } else {
                sliding.copy_within(count..FFT_SIZE, 0);
                sliding[FFT_SIZE - count..].copy_from_slice(&scratch[..count]);
            }
            drained_any = true;
        }

        if drained_any {
            last_data = Instant::now();
        } else if last_data.elapsed() > SILENT_AFTER {
            // Computer sound sends nothing at all while nothing plays, so fade the meters out.
            sliding.fill(0.0);
            drained_any = true;
        }

        if drained_any {
            let raw = analyzer.analyze_window(&sliding);
            meters.store_with_rms(raw.normalized(), analyzer.last_rms());
        }

        thread::sleep(Duration::from_millis(12));
    }

    match backend {
        ActiveBackend::Capture(stream) => drop(stream),
        ActiveBackend::File { _output, sink } => {
            sink.stop();
            drop(sink);
            drop(_output);
        }
    }

    meters.reset();
    let _ = status_tx.send(AudioStatus::Stopped);
}

fn notify_audio_error(status_tx: &Sender<AudioStatus>, err: &AudioError) {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("permission") || lower.contains("access denied") || lower.contains("denied") {
        let _ = status_tx.send(AudioStatus::PermissionDenied(msg));
    } else {
        let _ = status_tx.send(AudioStatus::Error(msg));
    }
}

/// Captures the default microphone, or with `system` the default speakers' own output.
fn build_capture_stream(
    system: bool,
    mut producer: Producer<f32>,
    status_tx: Sender<AudioStatus>,
) -> Result<(cpal::Stream, f32, Option<String>), AudioError> {
    let host = cpal::default_host();
    // On Windows, opening an output device for input records what it plays.
    let device = if system {
        host.default_output_device()
    } else {
        host.default_input_device()
    }
    .ok_or(AudioError::NoInputDevice)?;
    let device_name = device.name().ok();
    let supported = if system {
        device.default_output_config()
    } else {
        device.default_input_config()
    }
    .map_err(|e| AudioError::InputConfig(e.to_string()))?;
    let channels = supported.channels().max(1) as usize;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let sample_rate_hz = config.sample_rate.0 as f32;

    let err_tx = status_tx.clone();
    let err_fn = move |err: cpal::StreamError| {
        log::warn!("Audio input stream error: {err}");
        let _ = err_tx.send(AudioStatus::Error(err.to_string()));
    };

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| push_interleaved_mono(&mut producer, data, channels, |s| s),
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                push_interleaved_mono(&mut producer, data, channels, |s| f32::from(s) / 32768.0);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                push_interleaved_mono(&mut producer, data, channels, |s| {
                    (f32::from(s) - 32768.0) / 32768.0
                });
            },
            err_fn,
            None,
        ),
        other => {
            return Err(AudioError::InputConfig(format!(
                "unsupported sample format: {other:?}"
            )));
        }
    }
    .map_err(|e| AudioError::InputStream(e.to_string()))?;

    stream
        .play()
        .map_err(|e| AudioError::InputStream(e.to_string()))?;
    Ok((stream, sample_rate_hz, device_name))
}

#[inline]
fn push_interleaved_mono<T: Copy>(
    producer: &mut Producer<f32>,
    data: &[T],
    channels: usize,
    to_f32: impl Fn(T) -> f32,
) {
    let inv_ch = 1.0 / (channels as f32);
    for frame in data.chunks_exact(channels) {
        let mut sum = 0.0f32;
        for &sample in frame {
            sum += to_f32(sample);
        }
        let _ = producer.push(sum * inv_ch);
    }
}

fn build_file_playback(
    path: PathBuf,
    producer: Producer<f32>,
) -> Result<(OutputStream, Sink, f32, Option<String>), AudioError> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(ToOwned::to_owned);
    let file = File::open(&path).map_err(|source| AudioError::OpenFile {
        path: path.clone(),
        source,
    })?;
    let decoder = Decoder::new(BufReader::new(file)).map_err(|e| AudioError::DecodeFile {
        path,
        message: e.to_string(),
    })?;
    let sample_rate_hz = decoder.sample_rate() as f32;

    let (output, output_handle) =
        OutputStream::try_default().map_err(|e| AudioError::OutputStream(e.to_string()))?;
    let sink =
        Sink::try_new(&output_handle).map_err(|e| AudioError::OutputStream(e.to_string()))?;

    let tapped = MonoTapSource::new(decoder.repeat_infinite().convert_samples::<f32>(), producer);
    sink.append(tapped);
    sink.play();

    Ok((output, sink, sample_rate_hz, file_name))
}

/// Transparent `rodio::Source` wrapper that tees mono-downmixed PCM samples into an `rtrb::Producer`.
struct MonoTapSource<S> {
    inner: S,
    producer: Producer<f32>,
    channels: usize,
    channel_idx: usize,
    frame_acc: f32,
}

impl<S: Source<Item = f32>> MonoTapSource<S> {
    fn new(inner: S, producer: Producer<f32>) -> Self {
        let channels = usize::from(inner.channels().max(1));
        Self {
            inner,
            producer,
            channels,
            channel_idx: 0,
            frame_acc: 0.0,
        }
    }
}

impl<S: Source<Item = f32>> Iterator for MonoTapSource<S> {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        let sample = self.inner.next()?;
        self.frame_acc += sample;
        self.channel_idx += 1;
        if self.channel_idx >= self.channels {
            let mono = self.frame_acc / (self.channels as f32);
            let _ = self.producer.push(mono);
            self.frame_acc = 0.0;
            self.channel_idx = 0;
        }
        Some(sample)
    }
}

impl<S: Source<Item = f32>> Source for MonoTapSource<S> {
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_sine(freq_hz: f32, sample_rate: f32, amp: f32) -> [f32; FFT_SIZE] {
        let mut buf = [0.0f32; FFT_SIZE];
        for (i, sample) in buf.iter_mut().enumerate() {
            *sample = amp * (2.0 * PI * freq_hz * (i as f32) / sample_rate).sin();
        }
        buf
    }

    #[test]
    fn silence_is_gated_by_noise_floor() {
        let mut analyzer = FftAnalyzer::new();
        let silence = [0.0f32; FFT_SIZE];
        for _ in 0..10 {
            let levels = analyzer.analyze_window(&silence);
            assert_eq!(levels, RawBandLevels::ZERO);
        }

        // Ultra-quiet noise / low room hum below -65 dBFS should stay gated to zero.
        let near_silence = synth_sine(440.0, 48_000.0, 0.0003);
        let levels = analyzer.analyze_window(&near_silence);
        assert_eq!(levels, RawBandLevels::ZERO);

        // Broadband signal at ~ -55 dBFS (above -65 dBFS RMS gate) should NOT be hidden by a
        // per-bin floor check.
        let mut quiet_broadband = [0.0f32; FFT_SIZE];
        let mut state: u32 = 0x1234_5678;
        for sample in &mut quiet_broadband {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let unit = (state as f32 / u32::MAX as f32) * 2.0 - 1.0;
            *sample = unit * 0.003; // ~ -55 dBFS RMS
        }
        let mut out = RawBandLevels::ZERO;
        for _ in 0..10 {
            out = analyzer.analyze_window(&quiet_broadband);
        }
        assert!(
            out.mid > 0.0 && out.high > 0.0,
            "expected -55 dBFS broadband signal to read non-zero, got {out:?}"
        );
    }

    #[test]
    fn extracts_non_overlapping_kick_bass_mid_high_bands() {
        let sr = 48_000.0;

        // 1) 70 Hz -> Kick (35-120 Hz), well above Bass (120-300 Hz) on the 70 dB log scale.
        let mut kick_analyzer = FftAnalyzer::with_sample_rate(sr);
        let kick_wave = synth_sine(70.0, sr, 0.8);
        let mut kick_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            kick_levels = kick_analyzer.analyze_window(&kick_wave);
        }
        assert!(
            kick_levels.beat > 200.0
                && kick_levels.beat > kick_levels.low + 50.0
                && kick_levels.mid < 10.0,
            "expected kick band to dominate 70 Hz sine, got {kick_levels:?}"
        );

        // 2) 200 Hz -> Bass (120-300 Hz), well above Kick and Mids.
        let mut bass_analyzer = FftAnalyzer::with_sample_rate(sr);
        let bass_wave = synth_sine(200.0, sr, 0.8);
        let mut bass_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            bass_levels = bass_analyzer.analyze_window(&bass_wave);
        }
        assert!(
            bass_levels.low > 200.0
                && bass_levels.low > bass_levels.beat + 50.0
                && bass_levels.low > bass_levels.mid + 50.0,
            "expected bass band to dominate 200 Hz sine, got {bass_levels:?}"
        );

        // 3) 1 kHz -> Mids (300-3,000 Hz).
        let mut mid_analyzer = FftAnalyzer::with_sample_rate(sr);
        let mid_wave = synth_sine(1_000.0, sr, 0.8);
        let mut mid_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            mid_levels = mid_analyzer.analyze_window(&mid_wave);
        }
        assert!(
            mid_levels.mid > 200.0
                && mid_levels.mid > mid_levels.low + 50.0
                && mid_levels.mid > mid_levels.high + 50.0,
            "expected mid band to dominate 1 kHz sine, got {mid_levels:?}"
        );

        // 4) 7 kHz -> Highs (3,000-14,000 Hz, inside real streamed-music bandwidth).
        let mut high_analyzer = FftAnalyzer::with_sample_rate(sr);
        let high_wave = synth_sine(7_000.0, sr, 0.8);
        let mut high_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            high_levels = high_analyzer.analyze_window(&high_wave);
        }
        assert!(
            high_levels.high > 200.0
                && high_levels.high > high_levels.low + 50.0
                && high_levels.high > high_levels.mid + 50.0,
            "expected high band to dominate 7 kHz sine, got {high_levels:?}"
        );
    }

    #[test]
    fn atomic_meters_roundtrip() {
        let atomic = AtomicAudioMeters::new();
        assert_eq!(atomic.load(), AudioMeters::ZERO);
        let expected = AudioMeters {
            beat: 0.4,
            low: 0.75,
            mid: 0.42,
            high: 0.18,
        };
        atomic.store(expected);
        assert_eq!(atomic.load(), expected);
        atomic.reset();
        assert_eq!(atomic.load(), AudioMeters::ZERO);
    }
}
