//! Turns audio levels into clear pulses for shapes that follow the music.

use lumenlab_core::{AudioState, HitLevels, SurfacePulse};
use lumenlab_io::AudioMeters;

/// Seconds for a band's remembered range to close in on its current level.
const RANGE_SECS: f32 = 4.0;
/// Level changes smaller than this are not music.
const MIN_RANGE: f32 = 0.05;
/// Brightness a pulsing shape keeps between beats.
const REST_BRIGHTNESS: f32 = 0.12;

/// Follows each band's recent quietest and loudest level, so songs pulse fully at any volume.
#[derive(Debug, Default)]
pub struct PulseTracker {
    /// In the order of `HitPart`.
    bands: [Band; 4],
}

#[derive(Debug, Default)]
struct Band {
    low: f32,
    high: f32,
    pulse: f32,
}

impl PulseTracker {
    pub fn update(&mut self, meters: AudioMeters, dt_secs: f32) {
        for (band, level) in
            self.bands
                .iter_mut()
                .zip([meters.beat, meters.low, meters.mid, meters.high])
        {
            let ease = (dt_secs / RANGE_SECS).min(1.0);
            band.low = level.min(band.low + (level - band.low) * ease);
            band.high = level.max(band.high + (level - band.high) * ease);
            let position = (level - band.low) / (band.high - band.low).max(MIN_RANGE);
            // Squared, so the beat stands out from what plays around it.
            band.pulse = position * position;
        }
    }

    /// How strongly each part of the music hits now.
    pub fn levels(&self, audio: &AudioState) -> HitLevels {
        if !audio.enabled {
            return [0.0; 4];
        }
        let parts = audio.reactivity;
        let reactivity = [parts.bass, parts.bass, parts.mid, parts.high];
        std::array::from_fn(|i| {
            let level = f64::from(self.bands[i].pulse) * audio.sensitivity * reactivity[i];
            level.clamp(0.0, 1.0)
        })
    }

    /// How bright a shape following `part` should be, `0.0..=1.0`.
    pub fn brightness(&self, part: SurfacePulse, sensitivity: f32) -> f32 {
        let band = match part {
            SurfacePulse::Off => return 1.0,
            SurfacePulse::Bass => &self.bands[0],
            SurfacePulse::Mid => &self.bands[2],
            SurfacePulse::High => &self.bands[3],
        };
        REST_BRIGHTNESS + (1.0 - REST_BRIGHTNESS) * (band.pulse * sensitivity).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumenlab_io::{FFT_SIZE, FftAnalyzer};
    use std::f32::consts::TAU;

    const RATE: f32 = 48_000.0;

    /// Two kicks a second over a steady chord, with a hi-hat between the kicks.
    fn song(t: f32) -> f32 {
        let kick_t = t % 0.5;
        let hat_t = (t + 0.25) % 0.5;
        let kick = (TAU * 60.0 * kick_t).sin() * (-kick_t * 14.0).exp();
        let noise = ((t * 91_234.7).sin() * 43_758.547).fract();
        let hat = noise * (-hat_t * 40.0).exp();
        let chord: f32 = [220.0, 277.0, 330.0]
            .iter()
            .map(|f| (TAU * f * t).sin())
            .sum();
        0.6 * kick + 0.15 * hat + 0.04 * chord
    }

    /// Brightness of each part over the last two seconds, as (time, bass, high).
    fn play(volume: f32) -> Vec<(f32, f32, f32)> {
        let mut analyzer = FftAnalyzer::new();
        let mut tracker = PulseTracker::default();
        let step = 0.012;
        (0..500)
            .map(|i| {
                let t = 0.1 + i as f32 * step;
                let window: [f32; FFT_SIZE] =
                    std::array::from_fn(|n| volume * song(t - (FFT_SIZE - n) as f32 / RATE));
                tracker.update(analyzer.analyze_window(&window).normalized(), step);
                (
                    t,
                    tracker.brightness(SurfacePulse::Bass, 1.0),
                    tracker.brightness(SurfacePulse::High, 1.0),
                )
            })
            .filter(|(t, ..)| *t > 4.0)
            .collect()
    }

    #[test]
    fn shapes_flash_on_the_beat_and_rest_between_at_any_volume() {
        for volume in [1.0, 0.1] {
            let frames = play(volume);
            let peak = |from: f32, to: f32, pick: fn(&(f32, f32, f32)) -> f32| {
                frames
                    .iter()
                    .filter(|f| (from..to).contains(&(f.0 % 0.5)))
                    .map(pick)
                    .fold((f32::MAX, 0.0f32), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let (_, bass_on_beat) = peak(0.0, 0.15, |f| f.1);
            let (bass_between, _) = peak(0.35, 0.5, |f| f.1);
            let (_, high_on_hat) = peak(0.25, 0.4, |f| f.2);
            println!("{volume}: bass {bass_on_beat} / {bass_between}, hat {high_on_hat}");
            assert!(bass_on_beat > 0.75, "{volume}: {bass_on_beat}");
            assert!(bass_between < 0.4, "{volume}: {bass_between}");
            assert!(high_on_hat > 0.75, "{volume}: {high_on_hat}");
        }
    }

    #[test]
    fn silence_rests_and_shapes_without_pulse_stay_lit() {
        let mut tracker = PulseTracker::default();
        for _ in 0..100 {
            tracker.update(AudioMeters::ZERO, 0.016);
        }
        assert_eq!(tracker.brightness(SurfacePulse::Bass, 1.0), REST_BRIGHTNESS);
        assert_eq!(tracker.brightness(SurfacePulse::Off, 1.0), 1.0);
    }
}
