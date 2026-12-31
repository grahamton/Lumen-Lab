//! Finds the hits in the music, for the patterns that do something on the beat.

/// Bass notes play between the beats, so they only count after this many seconds without a kick.
const NO_KICK: f32 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hit {
    /// 0 to 1.
    pub hard: f32,
    /// Whether it was the kick, and not a bass note.
    pub is_kick: bool,
}

/// How hard a level hits, 0 to 1.
pub(crate) fn hardness(level: f32) -> f32 {
    ((level - 0.12) / 0.6).clamp(0.0, 1.0)
}

/// Listens for the kick, and for bass notes in music that has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hits {
    kick: Ear,
    bass: Ear,
    /// Seconds since the last kick.
    no_kick: f32,
}

impl Hits {
    pub fn new() -> Self {
        Self {
            kick: Ear::new(),
            bass: Ear::new(),
            no_kick: 9.0,
        }
    }

    /// The hit at this step, if there is one. `room`: seconds of the room since the last step.
    pub fn hear(&mut self, kick: f32, bass: f32, room: f32) -> Option<Hit> {
        self.no_kick += room;
        // Both always listen, so that no old note counts when the kick stops.
        let (beat, note) = (self.kick.hear(kick, room), self.bass.hear(bass, room));
        if let Some(hard) = beat {
            self.no_kick = 0.0;
            return Some(Hit {
                hard,
                is_kick: true,
            });
        }
        let hard = note.filter(|_| self.no_kick > NO_KICK)?;
        Some(Hit {
            hard,
            is_kick: false,
        })
    }
}

/// Listens to one part of the music.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ear {
    /// How loud it was lately, and the lowest it went since the last hit, or nothing while that hit
    /// still sounds.
    loud: f32,
    low: Option<f32>,
}

impl Ear {
    pub fn new() -> Self {
        Self {
            loud: 0.0,
            low: Some(0.0),
        }
    }

    /// How hard it hits at this step, if it does. `room`: seconds of the room since the last step.
    pub fn hear(&mut self, level: f32, room: f32) -> Option<f32> {
        let hard = hardness(level);
        self.loud = hard.max(self.loud * (-room / 0.8).exp());
        if self.low.is_some() || hard < 0.2 || hard < 0.6 * self.loud {
            self.low = Some(self.low.unwrap_or(1.0).min(hard));
        }
        // It has to rise. A note that dies away is not another hit.
        if hard < 0.25 || self.low.is_none_or(|low| hard - low < 0.12) {
            return None;
        }
        self.low = None;
        Some(hard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bass_notes_between_the_beats_only_count_without_a_kick() {
        // Two kicks a second, and a bass note 0.35 s after every one.
        let play = |kick: f32| {
            let mut hits = Hits::new();
            let note = |t: f32, at: f32| (-(t * 2.0 + at).fract() * 4.5).exp();
            (0..2400)
                .filter_map(|i| {
                    let t = i as f32 / 120.0;
                    let kick = kick * note(t, 0.0);
                    hits.hear(kick, kick.max(note(t, 0.3)), 1.0 / 120.0)
                        .map(|hit| (t % 0.5, hit.is_kick))
                })
                .collect::<Vec<_>>()
        };
        let beats = play(1.0);
        assert!(beats.len().abs_diff(40) <= 1, "{beats:?}");
        assert!(
            beats.iter().all(|(late, is_kick)| *is_kick && *late < 0.03),
            "{beats:?}"
        );
        let notes = play(0.0);
        assert!(notes.len().abs_diff(40) <= 1, "{notes:?}");
        assert!(notes.iter().all(|(_, is_kick)| !is_kick));
    }
}
