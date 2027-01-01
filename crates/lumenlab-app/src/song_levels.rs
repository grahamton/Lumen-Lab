//! Writes down how loud the parts of a song are, as a pattern in the app would hear them. The
//! workbench uses it to try out a new pattern with a real song.
//! `lumenlab --song-levels <sound> <levels>`, where the sound is raw, 48 kHz, one channel, 32-bit floats.

use std::path::{Path, PathBuf};

use lumenlab_core::AudioState;
use lumenlab_io::{AudioMeters, FFT_SIZE, FftAnalyzer};

use crate::pulse::PulseTracker;

const FLAG: &str = "--song-levels";
/// Samples between two looks at the sound, which is every 12 milliseconds, and between two frames.
const LISTEN: usize = 576;
const FRAME: usize = 800;

/// The sound and where its levels go, if this process was started for that.
pub fn files() -> Option<(PathBuf, PathBuf)> {
    let mut args = std::env::args_os().skip(1);
    args.find(|arg| arg == FLAG)?;
    Some((args.next()?.into(), args.next()?.into()))
}

pub fn write(sound: &Path, levels: &Path) -> std::io::Result<()> {
    let samples: Vec<f32> = (std::fs::read(sound)?.as_chunks::<4>().0.iter())
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect();
    let lines: String = (hear(&samples).iter())
        .map(|[kick, bass, mids, highs]| format!("{kick:.4} {bass:.4} {mids:.4} {highs:.4}\n"))
        .collect();
    std::fs::write(levels, lines)
}

/// Kick, bass, mids and highs, 60 times a second. The bass has the kick in it, as in `bridge.rs`.
fn hear(samples: &[f32]) -> Vec<[f64; 4]> {
    let audio = AudioState {
        enabled: true,
        ..Default::default()
    };
    let (mut analyzer, mut tracker) = (FftAnalyzer::new(), PulseTracker::default());
    let (mut meters, mut end) = (AudioMeters::ZERO, 0);
    (0..samples.len() / FRAME)
        .map(|frame| {
            while end + LISTEN <= frame * FRAME {
                end += LISTEN;
                let window: [f32; FFT_SIZE] = std::array::from_fn(|i| {
                    (end + i)
                        .checked_sub(FFT_SIZE)
                        .map_or(0.0, |at| samples[at])
                });
                meters = analyzer.analyze_window(&window).normalized();
            }
            tracker.update(meters, 1.0 / 60.0);
            let [kick, bass, mids, highs] = tracker.levels(&audio);
            [kick, kick.max(bass), mids, highs]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drum_is_loud_on_the_beat_and_quiet_between() {
        // Two hits a second.
        let drum: Vec<f32> = (0..48_000 * 6)
            .map(|n| {
                let since = (n % 24_000) as f32 / 48_000.0;
                0.7 * (std::f32::consts::TAU * 55.0 * since).sin() * (-14.0 * since).exp()
            })
            .collect();
        let heard = hear(&drum);
        assert_eq!(heard.len(), 360);
        for beat in heard[120..].chunks(30) {
            let loudest = beat[..10].iter().map(|l| l[0]).fold(0.0, f64::max);
            assert!(loudest > 0.7 && beat[28][0] < 0.3, "{beat:?}");
            assert!(beat.iter().all(|l| l[1] >= l[0]));
        }
    }
}
