//! Turns audio levels into clear pulses for shapes that follow the music.

use lumenlab_core::{AudioState, HitLevels, SurfacePulse};
use lumenlab_io::AudioMeters;

/// Seconds for a band's remembered range to close in on its current level.
const RANGE_SECS: f32 = 4.0;
/// Minimum dynamic swing (~8 dB on the 70 dB meter scale) needed to reach a full hit, so steady
/// room hum or microphone wobble does not auto-range into fake pulses.
const MIN_RANGE: f32 = 0.12;
/// Raw normalized band level below which a band is treated as silent.
const QUIET_FLOOR: f32 = 0.05;
/// Brightness a pulsing shape keeps between beats.
const REST_BRIGHTNESS: f32 = 0.12;
/// How fast a played hit dies away: to a tenth in about 0.3 seconds, as a kick drum does.
const PLAYED_RATE: f32 = 8.0;
/// How fast a shape is fully lit again after a played hit with the music off. Slow, so that it is
/// still darker when the next hit comes, and lights up with it.
const RELIGHT_RATE: f32 = 1.0;

/// Follows each band's recent quietest and loudest level, so songs pulse fully at any volume.
#[derive(Debug, Default)]
pub struct PulseTracker {
    /// In the order of `HitPart`.
    bands: [Band; 4],
    /// What is left of a hit that the user played, 0 to 1.
    played: f32,
}

#[derive(Debug, Default)]
struct Band {
    seen: bool,
    low: f32,
    high: f32,
    pulse: f32,
}

impl PulseTracker {
    /// Plays a kick by hand. It works without music, and whatever the faders in Music say.
    pub fn play_hit(&mut self) {
        self.played = 1.0;
    }

    pub fn update(&mut self, meters: AudioMeters, dt_secs: f32) {
        self.played *= (-PLAYED_RATE * dt_secs).exp();
        for (band, level) in
            self.bands
                .iter_mut()
                .zip([meters.beat, meters.low, meters.mid, meters.high])
        {
            if level < QUIET_FLOOR {
                band.pulse = 0.0;
                if band.seen {
                    let ease = (dt_secs / RANGE_SECS).min(1.0);
                    band.low = level.min(band.low + (level - band.low) * ease);
                    band.high = level.max(band.high + (level - band.high) * ease);
                }
                continue;
            }
            if !band.seen {
                band.seen = true;
                band.low = level;
                band.high = level;
                band.pulse = 0.0;
                continue;
            }
            let ease = (dt_secs / RANGE_SECS).min(1.0);
            band.low = level.min(band.low + (level - band.low) * ease);
            band.high = level.max(band.high + (level - band.high) * ease);
            let position =
                ((level - band.low) / (band.high - band.low).max(MIN_RANGE)).clamp(0.0, 1.0);
            // Squared, so the beat stands out from what plays around it.
            band.pulse = position * position;
        }
    }

    /// Unclamped driving strength per band (values > 1.0 mean Hit strength is clipping).
    pub fn raw_levels(&self, audio: &AudioState) -> HitLevels {
        if !audio.enabled {
            return [0.0; 4];
        }
        let parts = audio.reactivity;
        let reactivity = [parts.bass, parts.bass, parts.mid, parts.high];
        std::array::from_fn(|i| {
            (f64::from(self.bands[i].pulse) * audio.sensitivity * reactivity[i]).max(0.0)
        })
    }

    /// How strongly each part of the music hits now, clamped to `0.0..=1.0`.
    pub fn levels(&self, audio: &AudioState) -> HitLevels {
        let mut levels = self.raw_levels(audio).map(|level| level.clamp(0.0, 1.0));
        // A kick drum is heard in the bass too.
        for level in &mut levels[..2] {
            *level = level.max(f64::from(self.played));
        }
        levels
    }

    /// How bright a shape following `part` should be, `0.0..=1.0`. With the music off it is fully
    /// lit, except for a while after a played hit.
    pub fn brightness(&self, part: SurfacePulse, audio: &AudioState) -> f32 {
        let (band, reactivity, played) = match part {
            SurfacePulse::Off => return 1.0,
            SurfacePulse::Bass => (&self.bands[0], audio.reactivity.bass, self.played),
            SurfacePulse::Mid => (&self.bands[2], audio.reactivity.mid, 0.0),
            SurfacePulse::High => (&self.bands[3], audio.reactivity.high, 0.0),
        };
        let lit = |level: f32| REST_BRIGHTNESS + (1.0 - REST_BRIGHTNESS) * level;
        if !audio.enabled {
            let follows = played.powf(RELIGHT_RATE / PLAYED_RATE);
            return 1.0 + (lit(played) - 1.0) * follows;
        }
        let strength = (audio.sensitivity * reactivity) as f32;
        lit((band.pulse * strength).clamp(0.0, 1.0).max(played))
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
        let audio = AudioState {
            enabled: true,
            ..Default::default()
        };
        let step = 0.012;
        (0..500)
            .map(|i| {
                let t = 0.1 + i as f32 * step;
                let window: [f32; FFT_SIZE] =
                    std::array::from_fn(|n| volume * song(t - (FFT_SIZE - n) as f32 / RATE));
                tracker.update(analyzer.analyze_window(&window).normalized(), step);
                (
                    t,
                    tracker.brightness(SurfacePulse::Bass, &audio),
                    tracker.brightness(SurfacePulse::High, &audio),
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
    fn each_band_has_its_own_strength() {
        let mut tracker = PulseTracker::default();
        for band in &mut tracker.bands {
            band.pulse = 0.4;
        }
        let mut audio = AudioState {
            enabled: true,
            sensitivity: 1.0,
            ..Default::default()
        };
        audio.reactivity.bass = 0.0;
        audio.reactivity.high = 2.0;
        let levels = tracker.levels(&audio).map(|level| (level * 10.0).round());
        // The kick goes with the bass.
        assert_eq!(levels, [0.0, 0.0, 4.0, 8.0]);
        assert_eq!(
            tracker.brightness(SurfacePulse::Bass, &audio),
            REST_BRIGHTNESS
        );
        let [mid, high] =
            [SurfacePulse::Mid, SurfacePulse::High].map(|part| tracker.brightness(part, &audio));
        assert!(high > mid + 0.2, "{high} {mid}");
    }

    #[test]
    fn a_played_hit_is_a_kick_without_music_and_dies_away() {
        let mut tracker = PulseTracker::default();
        let audio = AudioState::default();
        assert!(!audio.enabled);
        tracker.play_hit();
        assert_eq!(tracker.levels(&audio), [1.0, 1.0, 0.0, 0.0]);
        assert_eq!(tracker.brightness(SurfacePulse::Bass, &audio), 1.0);
        assert_eq!(tracker.brightness(SurfacePulse::High, &audio), 1.0);
        for _ in 0..30 {
            tracker.update(AudioMeters::ZERO, 1.0 / 60.0);
        }
        assert!(tracker.levels(&audio)[0] < 0.03);
        // Half a second later the shape is still darker, so the next hit shows.
        let between = tracker.brightness(SurfacePulse::Bass, &audio);
        assert!(between < 0.6, "{between}");
        for _ in 0..600 {
            tracker.update(AudioMeters::ZERO, 1.0 / 60.0);
        }
        assert!(tracker.brightness(SurfacePulse::Bass, &audio) > 0.99);
    }

    #[test]
    fn silence_rests_and_shapes_without_pulse_stay_lit() {
        let mut tracker = PulseTracker::default();
        for _ in 0..100 {
            tracker.update(AudioMeters::ZERO, 0.016);
        }
        let mut audio = AudioState {
            enabled: true,
            ..Default::default()
        };
        assert_eq!(
            tracker.brightness(SurfacePulse::Bass, &audio),
            REST_BRIGHTNESS
        );
        assert_eq!(tracker.brightness(SurfacePulse::Off, &audio), 1.0);
        audio.enabled = false;
        assert_eq!(tracker.brightness(SurfacePulse::Bass, &audio), 1.0);
    }

    #[test]
    fn steady_room_noise_does_not_auto_range_into_hits() {
        let mut tracker = PulseTracker::default();
        let audio = AudioState {
            enabled: true,
            ..Default::default()
        };
        // Simulate steady mic room hum wobbling by ~3 dB (~0.04 normalized).
        let mut peak = 0.0f64;
        for i in 0..300 {
            let wobble = 0.14 + 0.02 * ((i as f32 * 0.23).sin());
            tracker.update(
                AudioMeters {
                    beat: wobble,
                    low: wobble,
                    mid: wobble,
                    high: wobble,
                },
                0.016,
            );
            if i > 60 {
                for lvl in tracker.levels(&audio) {
                    peak = peak.max(lvl);
                }
            }
        }
        assert!(
            peak < 0.15,
            "steady room hum should stay quiet, got peak hit {peak}"
        );
    }

    #[test]
    fn hit_strength_scales_and_flags_clipping_in_raw_levels() {
        let mut tracker = PulseTracker::default();
        for i in 0..40 {
            let lvl = if i % 10 == 0 { 0.8 } else { 0.1 };
            tracker.update(
                AudioMeters {
                    beat: lvl,
                    low: 0.1,
                    mid: 0.1,
                    high: 0.1,
                },
                0.05,
            );
        }
        tracker.update(
            AudioMeters {
                beat: 0.8,
                low: 0.1,
                mid: 0.1,
                high: 0.1,
            },
            0.05,
        );
        let mut audio = AudioState {
            enabled: true,
            sensitivity: 0.5,
            ..Default::default()
        };
        let half = tracker.raw_levels(&audio)[0];
        audio.sensitivity = 2.0;
        let hot = tracker.raw_levels(&audio)[0];
        assert!(half > 0.3 && half < 0.6, "half strength got {half}");
        assert!(hot > 1.2, "2x strength should exceed 1.0 (clip), got {hot}");
        assert_eq!(tracker.levels(&audio)[0], 1.0);
    }
}
