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

/// FFT window size matching Web Audio `AnalyserNode.fftSize = 512`.
pub const FFT_SIZE: usize = 512;
/// Number of frequency bins (`FFT_SIZE / 2 = 256`).
pub const BIN_COUNT: usize = FFT_SIZE / 2;
/// Exponential smoothing constant matching `AnalyserNode.smoothingTimeConstant = 0.8`.
pub const SMOOTHING_TIME_CONSTANT: f32 = 0.8;
/// Web Audio `AnalyserNode` default minimum decibels (`-100 dB`).
pub const MIN_DECIBELS: f32 = -100.0;
/// Web Audio `AnalyserNode` default maximum decibels (`-30 dB`).
pub const MAX_DECIBELS: f32 = -30.0;
/// Sparse noise-floor threshold matching `useAudioAnalyzer.js` (`NOISE_FLOOR = 5`).
pub const NOISE_FLOOR: u8 = 5;

const LOW_BOUND: usize = 25; // floor(256 * 0.1)
/// The first bins, up to about 230 Hz: kick drums and bass, without what plays above them.
const BEAT_BINS: usize = 3;
const MID_BOUND: usize = 102; // floor(256 * 0.4)
const RING_CAPACITY: usize = 4096;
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

/// Normalized 3-band audio reactivity levels (`0.0..=1.0` per band, before sensitivity/reactivity scaling).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioMeters {
    /// Kick drums and bass only; `low` reaches up into voices and chords.
    pub beat: f32,
    pub low: f32,
    pub mid: f32,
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

/// Lock-free, cloneable atomic handle for sharing [`AudioMeters`] across render threads and windows.
#[derive(Debug, Clone)]
pub struct AtomicAudioMeters {
    inner: Arc<[AtomicU32; 4]>,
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

    pub fn store(&self, meters: AudioMeters) {
        self.inner[0].store(meters.low.to_bits(), Ordering::Relaxed);
        self.inner[3].store(meters.beat.to_bits(), Ordering::Relaxed);
        self.inner[1].store(meters.mid.to_bits(), Ordering::Relaxed);
        self.inner[2].store(meters.high.to_bits(), Ordering::Relaxed);
    }

    pub fn reset(&self) {
        self.store(AudioMeters::ZERO);
    }
}

/// Pure-DSP 512-sample FFT analyzer matching Web Audio `AnalyserNode` + `useAudioAnalyzer.js`.
///
/// Pipeline per frame:
/// 1. Blackman window ($\alpha = 0.16$)
/// 2. 512-point real-to-complex FFT → 256 bins (`0..256`), magnitude normalized by `1 / FFT_SIZE`
/// 3. Per-bin EMA smoothing: `smoothed[i] = 0.8 * smoothed[i] + 0.2 * mag[i]`
/// 4. dB-to-byte mapping: `20 * log10(smoothed[i])` mapped linearly from `[-100, -30]` dB to `u8 [0..255]`
/// 5. Sparse noise-floor gate: if every 16th bin (`0, 16, ..., 240`) is `<= 5`, returns zero
/// 6. 3-band mean split: `low = 0..=24` (25 bins), `mid = 25..=101` (77 bins), `high = 102..=255` (154 bins)
pub struct FftAnalyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    window: [f32; FFT_SIZE],
    input_buf: Vec<f32>,
    spectrum_buf: Vec<realfft::num_complex::Complex<f32>>,
    scratch_buf: Vec<realfft::num_complex::Complex<f32>>,
    smoothed: [f32; BIN_COUNT],
    byte_bins: [u8; BIN_COUNT],
}

impl Default for FftAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl FftAnalyzer {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let input_buf = fft.make_input_vec();
        let spectrum_buf = fft.make_output_vec();
        let scratch_buf = fft.make_scratch_vec();

        // Standard Web Audio Blackman window (alpha = 0.16 => a0 = 0.42, a1 = 0.5, a2 = 0.08).
        let mut window = [0.0f32; FFT_SIZE];
        let n_minus_1 = (FFT_SIZE - 1) as f32;
        for (i, w) in window.iter_mut().enumerate() {
            let phase = 2.0 * PI * (i as f32) / n_minus_1;
            *w = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
        }

        Self {
            fft,
            window,
            input_buf,
            spectrum_buf,
            scratch_buf,
            smoothed: [0.0; BIN_COUNT],
            byte_bins: [0; BIN_COUNT],
        }
    }

    /// Resets smoothed bin history and cached byte spectrum to zero.
    pub fn reset(&mut self) {
        self.smoothed.fill(0.0);
        self.byte_bins.fill(0);
    }

    /// Returns the most recent 256-bin Web-Audio-style byte frequency spectrum (`0..=255`).
    pub fn byte_bins(&self) -> &[u8; BIN_COUNT] {
        &self.byte_bins
    }

    /// Processes a 512-sample mono PCM window and returns raw `0.0..=255.0` 3-band levels.
    pub fn analyze_window(&mut self, samples: &[f32; FFT_SIZE]) -> RawBandLevels {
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

        // Sparse noise-floor gate matching useAudioAnalyzer.js (sample every 16th bin).
        let mut has_signal = false;
        for i in (0..BIN_COUNT).step_by(16) {
            if self.byte_bins[i] > NOISE_FLOOR {
                has_signal = true;
                break;
            }
        }
        if !has_signal {
            return RawBandLevels::ZERO;
        }

        let mut low_sum = 0u32;
        let mut mid_sum = 0u32;
        let mut high_sum = 0u32;

        for (i, &val) in self.byte_bins.iter().enumerate() {
            let v = u32::from(val);
            if i < LOW_BOUND {
                low_sum += v;
            } else if i < MID_BOUND {
                mid_sum += v;
            } else {
                high_sum += v;
            }
        }

        let beat_sum: f32 = self.byte_bins[..BEAT_BINS]
            .iter()
            .map(|&v| f32::from(v))
            .sum();

        RawBandLevels {
            beat: beat_sum / BEAT_BINS as f32,
            low: (low_sum as f32) / (LOW_BOUND as f32),
            mid: (mid_sum as f32) / ((MID_BOUND - LOW_BOUND) as f32),
            high: (high_sum as f32) / ((BIN_COUNT - MID_BOUND) as f32),
        }
    }
}

/// Manages live microphone capture or looped audio file playback + background FFT analysis.
pub struct AudioEngine {
    meters: AtomicAudioMeters,
    status_tx: Sender<AudioStatus>,
    status_rx: Receiver<AudioStatus>,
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
        let (init_tx, init_rx) = crossbeam_channel::bounded::<Result<(), AudioError>>(1);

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
            Ok(Ok(())) => {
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
    init_tx: Sender<Result<(), AudioError>>,
) {
    // Keep the active stream/sink alive for the duration of the loop.
    enum ActiveBackend {
        Capture(cpal::Stream),
        File { _output: OutputStream, sink: Sink },
    }

    let backend = match source {
        AudioSource::Mic | AudioSource::System => {
            match build_capture_stream(source == AudioSource::System, producer, status_tx.clone()) {
                Ok(stream) => ActiveBackend::Capture(stream),
                Err(err) => {
                    notify_audio_error(&status_tx, &err);
                    let _ = init_tx.send(Err(err));
                    return;
                }
            }
        }
        AudioSource::File(path) => match build_file_playback(path, producer) {
            Ok((output, sink)) => ActiveBackend::File {
                _output: output,
                sink,
            },
            Err(err) => {
                notify_audio_error(&status_tx, &err);
                let _ = init_tx.send(Err(err));
                return;
            }
        },
    };

    let _ = status_tx.send(AudioStatus::Ready);
    let _ = init_tx.send(Ok(()));

    let mut analyzer = FftAnalyzer::new();
    let mut sliding = [0.0f32; FFT_SIZE];
    let mut scratch = [0.0f32; 1024];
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
            meters.store(raw.normalized());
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
) -> Result<cpal::Stream, AudioError> {
    let host = cpal::default_host();
    // On Windows, opening an output device for input records what it plays.
    let device = if system {
        host.default_output_device()
    } else {
        host.default_input_device()
    }
    .ok_or(AudioError::NoInputDevice)?;
    let supported = if system {
        device.default_output_config()
    } else {
        device.default_input_config()
    }
    .map_err(|e| AudioError::InputConfig(e.to_string()))?;
    let channels = supported.channels().max(1) as usize;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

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
    Ok(stream)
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
) -> Result<(OutputStream, Sink), AudioError> {
    let file = File::open(&path).map_err(|source| AudioError::OpenFile {
        path: path.clone(),
        source,
    })?;
    let decoder = Decoder::new(BufReader::new(file)).map_err(|e| AudioError::DecodeFile {
        path,
        message: e.to_string(),
    })?;

    let (output, output_handle) =
        OutputStream::try_default().map_err(|e| AudioError::OutputStream(e.to_string()))?;
    let sink =
        Sink::try_new(&output_handle).map_err(|e| AudioError::OutputStream(e.to_string()))?;

    let tapped = MonoTapSource::new(decoder.repeat_infinite().convert_samples::<f32>(), producer);
    sink.append(tapped);
    sink.play();

    Ok((output, sink))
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

        // Ultra-quiet noise well below -100 dB should also stay gated to zero.
        let near_silence = synth_sine(440.0, 48_000.0, 1e-6);
        let levels = analyzer.analyze_window(&near_silence);
        assert_eq!(levels, RawBandLevels::ZERO);
    }

    #[test]
    fn extracts_low_mid_high_bands_for_synthetic_sines() {
        let sr = 48_000.0;

        // 1) 100 Hz -> bin ~1 (in low: 0..=24). Use a slight broadband floor or strong sine so
        // the sparse 16th-bin gate triggers or directly feed a rich bass tone; note that a pure
        // 100 Hz sine only excites bins 0..4, while bin 0 (DC/window sidelobe) is sampled by the
        // 16th-bin gate (i=0)! Verify both bin energy and low-band dominance.
        let mut low_analyzer = FftAnalyzer::new();
        let low_wave = synth_sine(100.0, sr, 0.9);
        let mut low_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            low_levels = low_analyzer.analyze_window(&low_wave);
        }
        assert!(
            low_levels.low > 10.0,
            "expected strong low band for 100 Hz sine, got {low_levels:?}"
        );
        assert!(
            low_levels.low > low_levels.mid && low_levels.low > low_levels.high,
            "expected low band to dominate 100 Hz sine, got {low_levels:?}"
        );

        // 2) 4 kHz -> bin ~42.7 (in mid: 25..=101).
        // Add a tiny 1500 Hz (bin 16) carrier or check 4500 Hz (bin 48 = 3 * 16) so the sparse
        // 16th-bin gate mirrors Web Audio's exact behavior on narrowband signals.
        // Wait: 4000 Hz at 48kHz / 512 has Blackman mainlobe width ~6 bins (bins 40..46);
        // let's test 4 kHz with a realistic harmonic/sub-carrier or 4.5 kHz, AND also verify
        // 4 kHz bin spectrum peaks in mid!
        let mut mid_analyzer = FftAnalyzer::new();
        let mut mid_wave = synth_sine(4_000.0, sr, 0.8);
        // Mix a quiet 4.5 kHz (bin 48) component so the 16th-bin noise gate opens just like real music.
        let gate_helper = synth_sine(4_500.0, sr, 0.05);
        for i in 0..FFT_SIZE {
            mid_wave[i] += gate_helper[i];
        }
        let mut mid_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            mid_levels = mid_analyzer.analyze_window(&mid_wave);
        }
        assert!(
            mid_levels.mid > 5.0,
            "expected strong mid band for 4 kHz tone, got {mid_levels:?}"
        );
        assert!(
            mid_levels.mid > mid_levels.low && mid_levels.mid > mid_levels.high,
            "expected mid band to dominate 4 kHz tone, got {mid_levels:?}"
        );

        // 3) 14 kHz -> bin ~149.3 (in high: 102..=255). Bin 144 = 9 * 16 is ~13.5 kHz.
        let mut high_analyzer = FftAnalyzer::new();
        let mut high_wave = synth_sine(14_000.0, sr, 0.8);
        let high_gate = synth_sine(13_500.0, sr, 0.05);
        for i in 0..FFT_SIZE {
            high_wave[i] += high_gate[i];
        }
        let mut high_levels = RawBandLevels::ZERO;
        for _ in 0..20 {
            high_levels = high_analyzer.analyze_window(&high_wave);
        }
        assert!(
            high_levels.high > 2.0,
            "expected strong high band for 14 kHz tone, got {high_levels:?}"
        );
        assert!(
            high_levels.high > high_levels.low && high_levels.high > high_levels.mid,
            "expected high band to dominate 14 kHz tone, got {high_levels:?}"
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
