//! The shared beat: the tempo, how far we are in the beat and which beat of the bar it is.
//! Everything that has to land on a beat reads [`Tempo::at`].
//!
//! It is worked out from the clock of the computer each time and never added up frame by frame,
//! so it can't drift from uneven frames. Overall speed, Pattern speed and Freeze don't change it,
//! as the song plays on. It is not saved: a beat of yesterday fits no song of today.

use std::time::{Duration, Instant};

pub const BEATS_PER_BAR: u8 = 4;
/// Beats per minute until somebody taps.
pub const DEFAULT_TEMPO: f64 = 120.0;
pub const MIN_TEMPO: f64 = 30.0;
pub const MAX_TEMPO: f64 = 300.0;
/// How far one nudge moves the beat.
pub const NUDGE_SECS: f64 = 0.02;

/// Tapping sets the beat from this tap on: one bar.
const TAPS_TO_START: usize = 4;
/// More taps than this do not make the tempo more exact in practice.
const MAX_TAPS: usize = 64;
/// Tapping starts over after a pause this long.
const PAUSE: Duration = Duration::from_millis(2500);
/// A tap this soon after the last one is the same tap.
const BOUNCE: Duration = Duration::from_millis(150);
/// A tap that is off by more than this part of a beat does not count.
const SLOPPY: f64 = 0.15;
/// How exact a steady hand is, in seconds.
const HAND: f64 = 0.008;

/// A moment in the music.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    /// Beats since a beat one. It never jumps while nobody changes the tempo.
    pub beats: f64,
    /// Which beat of the bar, `0` for beat one.
    pub in_bar: u8,
    /// How far in this beat, `0.0..1.0`.
    pub part: f64,
}

/// What a button, a key or a MIDI pad does to the beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempoAction {
    Tap,
    /// This is beat one.
    BeatOne,
}

impl TempoAction {
    /// The name that a MIDI pad is linked to. Settings are named like this too.
    pub fn midi_target(self) -> &'static str {
        match self {
            Self::Tap => "tempo.tap",
            Self::BeatOne => "tempo.beatOne",
        }
    }

    pub fn from_midi_target(target: &str) -> Option<Self> {
        [Self::Tap, Self::BeatOne]
            .into_iter()
            .find(|action| action.midi_target() == target)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tempo {
    grid: Option<Grid>,
    taps: Vec<Instant>,
    /// Whether the taps of now have set the beat already.
    tapped_in: bool,
}

/// Where all beats are.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grid {
    /// The time of a beat one.
    one: Instant,
    beat_secs: f64,
}

impl Grid {
    fn beats(&self, at: Instant) -> f64 {
        secs_between(self.one, at) / self.beat_secs
    }

    fn time_of(&self, beats: f64) -> Instant {
        moved(self.one, beats * self.beat_secs)
    }
}

impl Tempo {
    /// Whether there is a beat to follow.
    pub fn is_set(&self) -> bool {
        self.grid.is_some()
    }

    /// Beats per minute, 120 while nobody has tapped.
    pub fn bpm(&self) -> f64 {
        self.grid
            .map_or(DEFAULT_TEMPO, |grid| 60.0 / grid.beat_secs)
    }

    /// Such as `124` or `97.6`.
    pub fn label(&self) -> String {
        let rounded = (self.bpm() * 10.0).round() / 10.0;
        format!("{rounded}")
    }

    /// Where the music is at a moment, or `None` while nobody has tapped.
    pub fn at(&self, at: Instant) -> Option<Beat> {
        let beats = self.grid?.beats(at);
        Some(Beat {
            beats,
            in_bar: beats.floor().rem_euclid(f64::from(BEATS_PER_BAR)) as u8,
            part: beats - beats.floor(),
        })
    }

    /// Which of the four lights is on. While somebody starts to tap, they count the taps.
    pub fn light(&self, at: Instant) -> Option<u8> {
        let counts = !self.tapped_in
            && (self.taps.last()).is_some_and(|last| at.saturating_duration_since(*last) <= PAUSE);
        if counts {
            return Some(((self.taps.len() - 1) % usize::from(BEATS_PER_BAR)) as u8);
        }
        self.at(at).map(|beat| beat.in_bar)
    }

    pub fn act(&mut self, action: TempoAction, at: Instant) {
        match action {
            TempoAction::Tap => self.tap(at),
            TempoAction::BeatOne => self.beat_one(at),
        }
    }

    /// Tap along. The fourth tap sets the tempo, with the first one on beat one, and each further
    /// tap makes it more exact.
    pub fn tap(&mut self, at: Instant) {
        if let Some(last) = self.taps.last() {
            let gap = at.saturating_duration_since(*last);
            if gap < BOUNCE {
                return;
            }
            if gap > PAUSE {
                self.start_over();
            }
        }
        self.taps.push(at);
        if self.taps.len() > MAX_TAPS {
            self.taps.remove(0);
        }
        if self.taps.len() < TAPS_TO_START {
            return;
        }
        let Some(fit) = Fit::new(&self.taps) else {
            return;
        };
        if fit.lost {
            // Two taps in a row that don't fit are a new tempo.
            let new = self.taps.split_off(self.taps.len() - 2);
            self.start_over();
            self.taps = new;
            return;
        }
        let beat_secs = fit.beat_secs.clamp(60.0 / MAX_TEMPO, 60.0 / MIN_TEMPO);
        // Beat one stays where it is while the tempo gets more exact.
        let in_bar = match self.grid {
            Some(grid) if self.tapped_in => grid.beats(fit.last).round(),
            _ => fit.last_beat,
        };
        let in_bar = in_bar.rem_euclid(f64::from(BEATS_PER_BAR));
        self.grid = Some(Grid {
            one: moved(fit.last, -in_bar * beat_secs),
            beat_secs,
        });
        self.tapped_in = true;
    }

    /// Puts beat one here. The tempo stays.
    pub fn beat_one(&mut self, at: Instant) {
        if let Some(grid) = &mut self.grid {
            grid.one = at;
        }
    }

    /// Moves the beat a little: later, or earlier if `secs` is negative.
    pub fn nudge(&mut self, secs: f64) {
        self.start_over();
        if let Some(grid) = &mut self.grid {
            grid.one = moved(grid.one, secs);
        }
    }

    /// Twice as fast with `2.0`, or half as fast with `0.5`. The beat one of this bar stays.
    pub fn multiply(&mut self, by: f64, at: Instant) {
        self.start_over();
        if !self.can_multiply(by) {
            return;
        }
        if let Some(grid) = &mut self.grid {
            let bar = f64::from(BEATS_PER_BAR);
            grid.one = grid.time_of((grid.beats(at) / bar).floor() * bar);
            grid.beat_secs /= by;
        }
    }

    pub fn can_multiply(&self, by: f64) -> bool {
        // The middle of the range has room for rounding.
        self.is_set() && (MIN_TEMPO - 0.01..=MAX_TEMPO + 0.01).contains(&(self.bpm() * by))
    }

    fn start_over(&mut self) {
        self.taps.clear();
        self.tapped_in = false;
    }
}

/// The steady beat that taps are closest to.
struct Fit {
    beat_secs: f64,
    /// The time of the beat nearest to the last tap.
    last: Instant,
    /// Its number, counted from the first tap.
    last_beat: f64,
    /// The last two taps are both off.
    lost: bool,
}

impl Fit {
    fn new(taps: &[Instant]) -> Option<Self> {
        let first = *taps.first()?;
        let times: Vec<f64> = taps.iter().map(|tap| secs_between(first, *tap)).collect();
        let usual_gap = median(times.windows(2).map(|pair| pair[1] - pair[0]).collect())?;
        // Which beat each tap means, so that a beat without a tap does no harm.
        let mut beat = 0.0;
        let mut points = vec![(0.0, 0.0)];
        for pair in times.windows(2) {
            beat += ((pair[1] - pair[0]) / usual_gap).round();
            points.push((beat, pair[1]));
        }

        let (start, beat_secs) = line(&points)?;
        let is_off = |&(beat, time): &(f64, f64)| {
            (time - start - beat * beat_secs).abs() > SLOPPY * beat_secs
        };
        let lost = points.iter().rev().take(2).all(is_off);
        let good: Vec<_> = points.iter().filter(|p| !is_off(p)).copied().collect();
        let (mut start, mut beat_secs) = line(&good).unwrap_or((start, beat_secs));

        // Most songs have a whole number of beats per minute. Use it as long as the taps can't
        // tell the difference, as a small error adds up to a lot in a few minutes.
        let count = good.len() as f64;
        let middle = good.iter().map(|p| p.0).sum::<f64>() / count;
        let spread = good.iter().map(|p| (p.0 - middle).powi(2)).sum::<f64>();
        let misses = good.iter().map(|p| (p.1 - start - p.0 * beat_secs).powi(2));
        let hand = (misses.sum::<f64>() / (count - 2.0).max(1.0))
            .sqrt()
            .max(HAND);
        let whole = 60.0 / (60.0 / beat_secs).round();
        if (whole - beat_secs).abs() <= 3.0 * hand / spread.sqrt() {
            start += middle * (beat_secs - whole);
            beat_secs = whole;
        }
        Some(Self {
            beat_secs,
            last: moved(first, start + beat * beat_secs),
            last_beat: beat,
            lost,
        })
    }
}

/// The start and the slope of the line through `points`. A few points that are far off do not
/// move it, as it takes the middle one of the slopes between all pairs.
fn line(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let mut slopes = Vec::new();
    for (i, a) in points.iter().enumerate() {
        for b in &points[i + 1..] {
            if b.0 > a.0 {
                slopes.push((b.1 - a.1) / (b.0 - a.0));
            }
        }
    }
    let slope = median(slopes)?;
    let start = median(points.iter().map(|p| p.1 - p.0 * slope).collect())?;
    Some((start, slope))
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let half = values.len() / 2;
    match values.len() {
        0 => None,
        n if n % 2 == 1 => Some(values[half]),
        _ => Some((values[half - 1] + values[half]) / 2.0),
    }
}

/// Seconds from `a` to `b`, negative if `b` is first.
fn secs_between(a: Instant, b: Instant) -> f64 {
    b.saturating_duration_since(a).as_secs_f64() - a.saturating_duration_since(b).as_secs_f64()
}

fn moved(at: Instant, secs: f64) -> Instant {
    let by = Duration::from_secs_f64(secs.abs());
    let new = if secs < 0.0 {
        at.checked_sub(by)
    } else {
        at.checked_add(by)
    };
    new.unwrap_or(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A moment some seconds after a start that has room before it.
    fn clock() -> impl Fn(f64) -> Instant {
        let start = Instant::now() + Duration::from_secs(1000);
        move |secs| moved(start, secs)
    }

    /// How far a moment is from the nearest beat, in seconds.
    fn miss(tempo: &Tempo, at: Instant) -> f64 {
        let part = tempo.at(at).unwrap().part;
        part.min(1.0 - part) * 60.0 / tempo.bpm()
    }

    /// What a hand does, up to about 20 ms early or late, the same in each run.
    fn hand(i: usize) -> f64 {
        ((i as f64 * 12.9898).sin() * 43_758.547).fract() * 0.02
    }

    fn tapped(at: &impl Fn(f64) -> Instant, bpm: f64, taps: usize) -> Tempo {
        let mut tempo = Tempo::default();
        for i in 0..taps {
            tempo.tap(at(i as f64 * 60.0 / bpm));
        }
        tempo
    }

    #[test]
    fn steady_taps_set_the_tempo_and_beat_one() {
        let at = clock();
        for bpm in [60.0, 97.0, 120.0, 174.0] {
            assert!(!tapped(&at, bpm, 3).is_set());
            let tempo = tapped(&at, bpm, 4);
            assert!((tempo.bpm() - bpm).abs() < 1e-6, "{bpm}: {}", tempo.bpm());
            for i in 0..12 {
                let beat = tempo.at(at((i as f64 + 0.25) * 60.0 / bpm)).unwrap();
                assert_eq!(beat.in_bar, i % 4);
                assert!((beat.part - 0.25).abs() < 1e-6);
            }
        }
        assert_eq!(tapped(&at, 124.0, 8).label(), "124");
    }

    #[test]
    fn the_lights_count_the_first_taps_and_then_the_beat() {
        let at = clock();
        let mut tempo = Tempo::default();
        assert_eq!(tempo.light(at(0.0)), None);
        for i in 0..4 {
            tempo.tap(at(f64::from(i) * 0.5));
            assert_eq!(tempo.light(at(f64::from(i) * 0.5 + 0.01)), Some(i as u8));
        }
        assert_eq!(tempo.light(at(2.1)), Some(0));
        // One tap by accident counts, and then the beat is back.
        tempo.tap(at(10.1));
        assert_eq!(tempo.light(at(10.6)), Some(0));
        assert_eq!(tempo.light(at(13.1)), Some(2));
        assert_eq!(tempo.label(), "120");
    }

    #[test]
    fn nothing_beats_before_the_first_taps() {
        let at = clock();
        let mut tempo = Tempo::default();
        assert_eq!(tempo.at(at(0.0)), None);
        assert_eq!(tempo.bpm(), DEFAULT_TEMPO);
        tempo.beat_one(at(0.0));
        tempo.nudge(NUDGE_SECS);
        tempo.multiply(2.0, at(0.0));
        assert_eq!(tempo, Tempo::default());
    }

    #[test]
    fn uneven_taps_find_the_song_and_stay_with_it_for_minutes() {
        let at = clock();
        for bpm in [88.0, 120.0, 128.0, 140.0] {
            let mut tempo = Tempo::default();
            for i in 0..16 {
                tempo.tap(at(i as f64 * 60.0 / bpm + hand(i)));
            }
            assert_eq!(tempo.bpm().round(), bpm);
            let beats = (5.0 * bpm) as usize;
            let after_five_minutes = at(beats as f64 * 60.0 / bpm);
            let off = miss(&tempo, after_five_minutes);
            assert!(off < 0.03, "{bpm}: {off}");
        }
    }

    #[test]
    fn a_tempo_between_whole_numbers_shows_with_enough_taps() {
        let at = clock();
        let mut tempo = Tempo::default();
        for i in 0..32 {
            tempo.tap(at(i as f64 * 60.0 / 97.5 + hand(i)));
        }
        assert!((tempo.bpm() - 97.5).abs() < 0.15, "{}", tempo.bpm());
    }

    #[test]
    fn one_sloppy_tap_does_not_count() {
        let at = clock();
        for sloppy in 0..8 {
            for off in [-0.2, 0.2] {
                let mut tempo = Tempo::default();
                for i in 0..8 {
                    let off = if i == sloppy { off } else { 0.0 };
                    tempo.tap(at(i as f64 * 0.5 + off));
                    if i >= 4 {
                        assert_eq!(tempo.label(), "120", "tap {i}, sloppy {sloppy}");
                        assert!(miss(&tempo, at(20.0)) < 1e-6);
                        assert_eq!(tempo.at(at(20.1)).unwrap().in_bar, 0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_missed_beat_and_a_double_press_do_no_harm() {
        let at = clock();
        let mut tempo = Tempo::default();
        for secs in [0.0, 0.5, 0.53, 1.0, 2.0, 2.5, 3.0] {
            tempo.tap(at(secs));
        }
        assert_eq!(tempo.label(), "120");
        assert_eq!(tempo.at(at(4.1)).unwrap().in_bar, 0);
    }

    #[test]
    fn tapping_starts_over_after_a_pause() {
        let at = clock();
        let mut tempo = tapped(&at, 120.0, 8);
        // Two bars and a half later, in another tempo. The old beat runs on until it is set.
        for i in 0..4 {
            assert_eq!(tempo.label(), "120");
            tempo.tap(at(10.2 + i as f64 * 0.6));
        }
        assert_eq!(tempo.label(), "100");
        assert_eq!(tempo.at(at(10.3)).unwrap().in_bar, 0);
        assert!(miss(&tempo, at(10.2)) < 1e-6);
    }

    #[test]
    fn a_new_tempo_without_a_pause_takes_over() {
        let at = clock();
        let mut tempo = tapped(&at, 120.0, 8);
        for i in 1..=8 {
            tempo.tap(at(3.5 + i as f64 * 60.0 / 90.0));
        }
        assert_eq!(tempo.label(), "90");
    }

    #[test]
    fn halve_and_double_keep_the_beat_one_of_this_bar() {
        let at = clock();
        let mut tempo = tapped(&at, 120.0, 8);
        // In beat two of the third bar, which began at 4 s.
        tempo.multiply(0.5, at(4.7));
        assert_eq!(tempo.label(), "60");
        assert!((tempo.at(at(4.0)).unwrap().beats).abs() < 1e-6);
        tempo.multiply(2.0, at(4.7));
        assert_eq!(tempo.label(), "120");
        assert_eq!(tempo.at(at(6.1)).unwrap().in_bar, 0);

        tempo.multiply(2.0, at(4.7));
        assert!(!tempo.can_multiply(2.0));
        tempo.multiply(2.0, at(4.7));
        assert_eq!(tempo.label(), "240");
        for _ in 0..5 {
            tempo.multiply(0.5, at(4.7));
        }
        assert_eq!(tempo.label(), "30");
    }

    #[test]
    fn a_nudge_moves_the_beat_and_not_the_tempo() {
        let at = clock();
        let mut tempo = tapped(&at, 120.0, 8);
        tempo.nudge(NUDGE_SECS);
        tempo.nudge(NUDGE_SECS);
        assert!((tempo.at(at(4.04)).unwrap().beats).rem_euclid(4.0) < 1e-6);
        assert_eq!(tempo.at(at(4.03)).unwrap().in_bar, 3);
        for _ in 0..3 {
            tempo.nudge(-NUDGE_SECS);
        }
        assert_eq!(tempo.at(at(3.99)).unwrap().in_bar, 0);
        assert_eq!(tempo.label(), "120");
    }

    #[test]
    fn beat_one_goes_where_it_is_set_and_more_taps_keep_it() {
        let at = clock();
        let mut tempo = tapped(&at, 120.0, 8);
        tempo.beat_one(at(3.5));
        assert_eq!(tempo.at(at(3.6)).unwrap().in_bar, 0);
        for i in 8..80 {
            tempo.tap(at(i as f64 * 0.5));
        }
        assert_eq!(tempo.label(), "120");
        assert_eq!(tempo.at(at(43.6)).unwrap().in_bar, 0);
    }

    #[test]
    fn uneven_frames_do_not_make_it_drift() {
        let at = clock();
        let tempo = tapped(&at, 128.0, 8);
        let beat_secs = 60.0 / 128.0;
        let first = tempo.at(at(0.0)).unwrap().beats;
        let (mut secs, mut frame, mut last) = (0.0, 0, first);
        let mut count = 0;
        while secs < 600.0 {
            // Mostly 60 fps, with frames that come late and some long stops.
            secs += match frame % 997 {
                0 => 0.4,
                n if n % 7 == 0 => 0.031,
                _ => 0.0167 + hand(frame) / 10.0,
            };
            frame += 1;
            let beat = tempo.at(at(secs)).unwrap();
            let expected = first + secs / beat_secs;
            assert!((beat.beats - expected).abs() < 1e-6, "{secs}");
            assert!(beat.beats > last);
            if beat.beats.floor() > last.floor() {
                count += 1;
            }
            last = beat.beats;
        }
        assert_eq!(count, 1280, "every beat of ten minutes is seen once");
    }
}
