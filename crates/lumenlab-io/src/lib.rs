//! Hardware I/O, audio reactivity, MIDI, gamepad, media decoding, and video capture for Lumen Lab.
//!
//! This crate is intentionally independent of `lumenlab-core` so it can be compiled and tested
//! in isolation.

pub mod audio;
pub mod camera;
pub mod gamepad;
pub mod media;
pub mod midi;
pub mod video;

pub use audio::{
    AtomicAudioMeters, AudioEngine, AudioError, AudioMeters, AudioSource, AudioStatus, BIN_COUNT,
    FFT_SIZE, FftAnalyzer, MAX_DECIBELS, MIN_DECIBELS, NOISE_FLOOR, RawBandLevels,
    SMOOTHING_TIME_CONSTANT,
};
pub use camera::{Camera, CameraControl, CameraError, CameraFrame, ControlRange, preferred_camera};
pub use gamepad::{
    GAMEPAD_DEADZONE, GamepadAction, GamepadAxes, GamepadEngine, GamepadFrameDelta,
    TRIGGER_THRESHOLD, compute_frame_delta, map_button_to_action,
};
pub use media::{
    DecodedImage, MediaError, MediaKind, classify_media_bytes, classify_media_path,
    encode_jpeg_base64, file_url_to_path, load_image, parse_data_url, path_to_file_url, save_png,
};
pub use midi::{MidiEngine, MidiEvent, MidiMsgKind, MidiPortInfo, parse_midi_message};
pub use video::{
    FfmpegPaths, FfmpegRecorder, FfmpegVideoDecoder, RecordingConfig, RecordingFormat,
    RecordingSummary, VideoError, VideoFrame, VideoMetadata, find_ffmpeg,
    probe_available_h264_encoder, probe_video,
};
