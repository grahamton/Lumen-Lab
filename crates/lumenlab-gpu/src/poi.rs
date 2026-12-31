//! How the lights of Poi Flowers move. People stand in the dark and swing two glowing balls on cords, and
//! their hands move in circles too, which draws flowers. No drawing here: it only says where every ball is at
//! each step of the clock. `whip.rs` uses the same clock and small tools.

use std::f32::consts::TAU;

use crate::hits::{Ear, Hits};

/// Steps a second of the pattern clock.
pub const RATE: u32 = 240;
pub(crate) const STEP: f32 = 1.0 / RATE as f32;
/// The most people there can be, with a ball in each hand.
const PEOPLE: usize = 5;
pub const POIS: usize = 2 * PEOPLE;
/// What is stored of each ball: its hand, itself, and how far it has turned.
pub const PARTS: usize = 3;
/// The turn of a ball starts again after this much. The same as in the shader.
const ROUND: f64 = 628.318_530_717_958_6;
/// How far the hand goes around while the poi goes around once. Against it, that makes flowers with three,
/// four and five petals. With it, loops inside a circle, or one large circle.
const MOVES: [f32; 7] = [-0.5, -1.0 / 3.0, -0.25, -1.0 / 3.0, 0.5, -0.5, 1.0];
/// Seconds it takes a pair of poi to turn back.
const TURNING: f32 = 0.44;
/// The least time between two hits, and between two ticks of the highs, in seconds of the room.
pub(crate) const BETWEEN_HITS: f32 = 0.22;
pub(crate) const BETWEEN_TICKS: f32 = 0.09;

/// Where people stand when there are one to five of them: to the side, and toward the camera, in meters.
/// Those farther back are dimmer, so that the middle stays clear.
const PLACES: [[[f32; 2]; PEOPLE]; PEOPLE] = [
    [
        [0.0, 0.7],
        [1.3, 0.0],
        [0.0, -1.7],
        [0.9, -1.8],
        [0.0, -1.9],
    ],
    [
        [-0.95, 0.2],
        [0.95, 0.2],
        [0.0, -1.7],
        [0.9, -1.8],
        [0.0, -1.9],
    ],
    [
        [-1.32, 0.0],
        [1.32, 0.0],
        [0.0, -1.7],
        [1.0, -1.8],
        [0.0, -1.9],
    ],
    [
        [-1.4, 0.0],
        [1.4, 0.0],
        [-0.8, -1.8],
        [0.8, -1.8],
        [0.0, -1.9],
    ],
    [
        [-1.3, 0.0],
        [1.3, 0.0],
        [-2.1, -1.8],
        [2.1, -1.8],
        [0.0, -1.9],
    ],
];

pub(crate) type V = [f32; 3];

pub(crate) fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn mix(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

/// From 0 to 1 with a soft start and end.
pub(crate) fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// A random value from 0 to 1 that is always the same for the same numbers.
pub(crate) fn random(i: usize, salt: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ salt.wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Slow wandering from -1 to 1 that doesn't repeat.
pub(crate) fn wander(t: f64, salt: f64) -> f32 {
    let s = |rate: f64, at: f64| (t * rate + at * salt).sin();
    ((s(1.0, 1.7) + s(0.618, 4.1) * 0.8 + s(1.41, 2.3) * 0.5) / 2.3) as f32
}

/// Packs a hue (0 to 1) and a brightness (0 to 1) in one number.
pub(crate) fn packed(hue: f32, light: f32) -> f32 {
    (light.clamp(0.0, 1.0) * 255.0).round() + hue.rem_euclid(1.0) * 0.99
}

/// How the lights shine, in the order of `POI_LIGHTS` in `ui_config.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Light {
    /// Highs make them flash, which leaves dashes in the ribbon.
    Dashes,
    Steady,
    Blink,
    /// Flashes, gaps and steady light take turns, for each ball on its own.
    Stutter,
}

impl Light {
    pub fn from_setting(value: f32) -> Self {
        match value.round() as i32 {
            ..=0 => Self::Dashes,
            1 => Self::Steady,
            2 => Self::Blink,
            _ => Self::Stutter,
        }
    }
}

/// What the faders ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    /// 1 to 5. A person fades in between two whole numbers.
    pub people: f32,
    /// How much they circle each other, 0 to 1.
    pub orbit: f32,
    pub light: Light,
}

/// Something that a hit starts, which builds up softly and dies away.
#[derive(Debug, Clone, Copy, Default)]
struct Swell {
    from: f32,
    mid: f32,
    now: f32,
}

impl Swell {
    fn step(&mut self, hit: Option<f32>, rise: f32, fall: f32) {
        self.from = hit.unwrap_or(0.0).max(self.from * (-STEP / fall).exp());
        // Twice, as a push that starts at once leaves a corner in the ribbon.
        self.mid += (self.from - self.mid) * STEP * 2.0 / rise;
        self.now += (self.mid - self.now) * STEP * 2.0 / rise;
    }
}

#[derive(Debug, Clone, Copy)]
struct Person {
    /// Where they stand, without wandering, and how much of them is there, 0 to 1.
    place: [f32; 2],
    there: f32,
    /// Which way their poi go around, where that is heading, and seconds and hits since it changed.
    way: f32,
    turn: f32,
    turned: f32,
    same: u32,
    /// Which of the moves they make.
    made: f32,
}

#[derive(Debug, Clone, Copy)]
struct Ball {
    /// How far the hand and the ball have gone around, in radians.
    arm: f64,
    cord: f64,
    /// How much it flashes.
    blink: f32,
    hand: V,
    at: V,
}

/// In meters, with the middle of the picture at 0.
#[derive(Debug, Clone)]
pub struct Poi {
    /// Steps so far.
    pub step: i64,
    heard: Hits,
    highs: Ear,
    /// Seconds of the room since the last hit and the last tick of the highs, and how many there were.
    rested: [f32; 2],
    hits: usize,
    ticks: usize,
    /// How lively the music was lately, the push of a hit, and how far it throws the balls outward.
    lively: Swell,
    push: Swell,
    out: Swell,
    /// How far mids open the flowers.
    open: f32,
    /// How much they walk in a circle, and how far around it they are.
    circles: f32,
    around: f64,
    light: Light,
    /// Seconds since the balls began to flash.
    since: f32,
    people: [Person; PEOPLE],
    balls: [Ball; POIS],
    spin: f64,
}

impl Poi {
    /// `step` is where the clock starts, so that it can settle before 0.
    pub fn new(step: i64, wanted: Wanted) -> Self {
        const ARM: [f64; POIS] = [0.0, 3.1, 1.2, 4.4, 2.2, 5.6, 0.7, 3.9, 2.9, 5.1];
        const CORD: [f64; POIS] = [0.0, 3.1, 2.0, 5.3, 0.9, 4.1, 2.6, 5.9, 1.5, 4.7];
        let mut new = Self {
            step,
            heard: Hits::new(),
            highs: Ear::new(),
            rested: [9.0; 2],
            hits: 0,
            ticks: 0,
            lively: Swell::default(),
            push: Swell::default(),
            out: Swell::default(),
            open: 0.0,
            circles: ease(wanted.orbit / 0.15),
            around: 0.0,
            light: wanted.light,
            since: 9.0,
            people: std::array::from_fn(|w| Person {
                place: [0.0; 2],
                there: 0.0,
                way: 1.0,
                turn: 1.0,
                turned: 9.0,
                same: 3 * w as u32,
                made: MOVES[w],
            }),
            balls: std::array::from_fn(|i| Ball {
                arm: ARM[i],
                cord: CORD[i],
                blink: 0.0,
                hand: [0.0; 3],
                at: [0.0; 3],
            }),
            spin: 0.0,
        };
        for w in 0..PEOPLE {
            (new.people[w].place, new.people[w].there) = new.aim(w, wanted.people);
        }
        new
    }

    /// Where a person belongs, and how much of them is there, with this many people.
    fn aim(&self, w: usize, people: f32) -> ([f32; 2], f32) {
        let people = people.clamp(1.0, PEOPLE as f32);
        let few = (people as usize).min(PEOPLE - 1);
        let part = people - few as f32;
        let rest: [f32; 2] =
            std::array::from_fn(|k| mix(PLACES[few - 1][w][k], PLACES[few][w][k], part));
        // On a circle that lies flat, seen from the side.
        let angle = self.around as f32 + TAU * w as f32 / people;
        let circle = [1.5 * angle.sin(), 1.2 * angle.cos() - 0.9];
        let place = std::array::from_fn(|k| mix(rest[k], circle[k], self.circles));
        (place, (people - w as f32).clamp(0.0, 1.0))
    }

    /// One step. `music` is the kick, bass, mids and highs. `pace`: seconds of the pattern in each second of
    /// the room.
    pub fn advance(&mut self, wanted: Wanted, music: [f32; 4], pace: f32) {
        self.step += 1;
        let t = self.step as f64 / f64::from(RATE);
        let room = STEP / pace.max(1.0);
        let [kick, bass, mids, highs] = music.map(|band| band.clamp(0.0, 1.0));
        self.light = wanted.light;
        self.spin = (self.spin + f64::from(STEP * TAU * 1.7)) % ROUND;

        let hit = self.hit(kick, bass, room);
        self.lively.step(hit, 0.50, 1.8);
        self.push.step(hit, 0.060, 0.20);
        self.out.step(hit, 0.150, 0.26);
        let lively = self.lively.now;
        let slow = if mids > self.open { 0.16 } else { 0.55 };
        self.open += (mids - self.open) * STEP / slow;
        self.flash(highs, room);

        self.circles += (ease(wanted.orbit / 0.15) - self.circles) * STEP / 0.9;
        let speed = 0.10 * wanted.orbit * (1.0 + 0.5 * lively) * self.circles;
        self.around = (self.around + f64::from(STEP * TAU * speed)) % std::f64::consts::TAU;

        let fast = TAU * (0.30 + 0.16 * lively + 1.05 * self.push.now);
        for w in 0..PEOPLE {
            let (place, there) = self.aim(w, wanted.people);
            // Nobody sees where someone walks who is not there yet.
            let walk = if self.people[w].there < 0.01 {
                1.0
            } else {
                STEP / 0.8
            };
            let hits = self.hits;
            let person = &mut self.people[w];
            for k in 0..2 {
                person.place[k] += (place[k] - person.place[k]) * walk;
            }
            person.there += (there - person.there) * STEP / 0.35;
            if there == 0.0 && person.there < 0.002 {
                person.there = 0.0;
            }
            if hit.is_some() {
                // Now and then the poi go around the other way.
                let dice = hits * PEOPLE + w;
                person.same += 1;
                if person.same > 7 && random(dice, 60) > 0.72 {
                    person.same = 0;
                    person.turn = -person.turn;
                    person.turned = 0.0;
                }
            }
            // They swing around in an open curve: while they turn, the cord is drawn in, so that they come
            // back on a smaller circle. On the same one, the ribbon would tie a knot.
            person.turned += STEP;
            let turned = ease(person.turned / TURNING);
            person.way = person.turn * (2.0 * turned - 1.0);
            let drawn_in = turned * (1.0 - ease((person.turned - TURNING) / 1.6));
            let move_ = ((t + w as f64 * 3.1) / 7.3).floor().rem_euclid(100_000.0) as usize;
            let next = MOVES[(random(move_ * PEOPLE + w, 61) * MOVES.len() as f32) as usize];
            // The hands follow a turn. Going on the old way would squeeze a circle into a line.
            person.made += (next * person.turn - person.made) * STEP / 0.6;

            let Person {
                place, way, made, ..
            } = *person;
            let body = w as f64;
            // In a circle, all go up and down a little less than on their own.
            let middle = [
                place[0] * (1.0 + 0.076 * lively) + 0.38 * wander(t * 0.42, 5.3 + body),
                0.16 * wander(t * 0.5, 3.3 + body),
                place[1] + 0.40 * wander(t * 0.36, 8.1 + body),
            ];
            for i in [2 * w, 2 * w + 1] {
                let own = i as f64 * 1.37;
                let ball = &mut self.balls[i];
                // The two of one person mirror each other.
                let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
                // Falling is faster than rising.
                let falls = 1.0 - 0.22 * (ball.cord as f32).sin() * hand * way;
                ball.cord += f64::from(STEP * fast * falls * hand * way);
                ball.arm += f64::from(STEP * fast * hand * made);
                let reach =
                    0.34 + 0.03 * lively + 0.24 * self.open + 0.08 * wander(t * 0.7, 1.9 + own);
                let cord = 0.62 + 0.04 * lively + 0.20 * self.out.now - 0.30 * drawn_in;
                let (ps, pc) = ball.arm.sin_cos();
                let (cs, cc) = ball.cord.sin_cos();
                // The plane they spin in turns with the body.
                let yaw =
                    0.48 * wander(t * 0.55, 4.4 + 2.0 * body) + 0.18 * wander(t * 0.8, 6.2 + own);
                let (ys, yc) = yaw.sin_cos();
                let lay = |far: f32, c: f64, s: f64| {
                    let x = far * c as f32;
                    [x * yc, far * s as f32, x * ys]
                };
                ball.hand = add(middle, lay(reach, pc, ps));
                ball.at = add(ball.hand, lay(cord, cc, cs));
            }
        }
    }

    /// How hard the music hits at this step, if it does.
    fn hit(&mut self, kick: f32, bass: f32, room: f32) -> Option<f32> {
        self.rested[0] += room;
        let hit = self.heard.hear(kick, bass, room)?;
        // One that comes too early is left out. It must not push late, off the beat.
        if self.rested[0] < BETWEEN_HITS {
            return None;
        }
        self.rested[0] = 0.0;
        self.hits += 1;
        Some(hit.hard)
    }

    /// Each tick of the highs makes the balls of some of the people flash.
    fn flash(&mut self, highs: f32, room: f32) {
        self.since += STEP;
        for ball in &mut self.balls {
            ball.blink *= (-STEP / 0.15).exp();
        }
        self.rested[1] += room;
        let Some(hard) = self.highs.hear(highs, room) else {
            return;
        };
        if self.rested[1] < BETWEEN_TICKS {
            return;
        }
        (self.rested[1], self.since) = (0.0, 0.0);
        self.ticks += 1;
        for (i, ball) in self.balls.iter_mut().enumerate() {
            if i % 3 == self.ticks % 3 {
                ball.blink = 0.6 + hard;
            }
        }
    }

    /// How bright each ball is. What is left between the gaps is brighter.
    fn shine(&self, i: usize) -> f32 {
        const STEADY: f32 = 0.72;
        // On and off, with soft ends. `part` is how much of the time it is on.
        let flash = |secs: f64, rate: f64, part: f32| {
            let on = 0.5 + 0.5 * (std::f64::consts::TAU * rate * secs).cos() as f32;
            (3.0 * on - 3.0 * (1.0 - part)).clamp(0.0, 1.0)
        };
        let t = self.step as f64 / f64::from(RATE);
        let light = match self.light {
            Light::Dashes => {
                let blink = self.balls[i].blink;
                let much = (1.5 * blink).min(1.0) * (4.0 * blink).min(1.0);
                let on = flash(f64::from(self.since), 24.0, 2.0 / 3.0);
                mix(STEADY, on, much)
            }
            Light::Steady => STEADY,
            Light::Blink => flash(t + i as f64 * 0.037, 13.0, 0.60),
            Light::Stutter => {
                // Short stretches of uneven length, each on, off, or flashing.
                let at = t * 5.2 + 0.32 * f64::from(wander(t * 9.0, 2.0 + i as f64));
                let dice = at.floor().rem_euclid(1e6) as usize * POIS + i;
                let of = |dice: usize| match random(dice, 71) {
                    ..0.42 => STEADY,
                    ..0.72 => flash(t, 26.0, 0.55),
                    _ => 0.0,
                };
                // Soft from one to the next.
                mix(
                    of(dice),
                    of(dice + POIS),
                    ease((at.fract() as f32 - 0.88) / 0.12),
                )
            }
        };
        // Those farther back are dimmer.
        let far = self.people[i / 2].place[1] / 1.7;
        light * (1.0 + 0.5 * far).clamp(0.5, 1.0)
    }

    /// Each ball keeps to a part of the colors, and wanders through all of them slowly.
    fn hue(&self, i: usize) -> f32 {
        const OWN: [f32; POIS] = [0.52, 0.86, 0.02, 0.30, 0.68, 0.14, 0.42, 0.94, 0.60, 0.22];
        let t = self.step as f64 / f64::from(RATE);
        OWN[i] + (0.018 * t).fract() as f32 + 0.17 * (t * 4.1 + i as f64 * 1.9).sin() as f32
    }

    /// Where everything is now: for each ball its hand, itself, and its turn, which way it winds and how much
    /// of the person is there.
    pub fn moment(&self) -> [[[f32; 4]; PARTS]; POIS] {
        std::array::from_fn(|i| {
            let ball = &self.balls[i];
            let light = packed(self.hue(i), self.shine(i));
            let way = if i % 2 == 0 { 1.0 } else { -1.0 };
            let lit = |[x, y, z]: V| [x, y, z, light];
            [
                lit(ball.hand),
                lit(ball.at),
                [self.spin as f32, way, self.people[i / 2].there, 0.0],
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDDLE: Wanted = Wanted {
        people: 3.0,
        orbit: 0.0,
        light: Light::Dashes,
    };

    fn play(wanted: Wanted, secs: f32, music: impl Fn(f32) -> [f32; 4]) -> Poi {
        let mut poi = Poi::new(0, wanted);
        for i in 1..=(secs * RATE as f32) as u32 {
            poi.advance(wanted, music(i as f32 * STEP), 1.0);
        }
        poi
    }

    #[test]
    fn people_come_and_go_and_circle() {
        let there = |people: f32| {
            let poi = play(Wanted { people, ..MIDDLE }, 4.0, |_| [0.0; 4]);
            poi.people.map(|person| person.there)
        };
        for (count, wanted) in [(1.0, 1), (3.0, 3), (5.0, 5)] {
            let there = there(count);
            assert_eq!(there.iter().filter(|part| **part > 0.99).count(), wanted);
            assert_eq!(
                there.iter().filter(|part| **part == 0.0).count(),
                5 - wanted
            );
        }
        assert!((there(3.5)[3] - 0.5).abs() < 0.01);

        // Without Orbit they stay where they are. With it, each one comes to the front and goes back.
        let depths = |orbit: f32| {
            let wanted = Wanted { orbit, ..MIDDLE };
            let mut poi = Poi::new(0, wanted);
            let (mut near, mut far) = (f32::MIN, f32::MAX);
            for _ in 0..20 * RATE {
                poi.advance(wanted, [0.0; 4], 1.0);
                let depth = poi.people[0].place[1];
                (near, far) = (near.max(depth), far.min(depth));
            }
            near - far
        };
        assert_eq!(depths(0.0), 0.0);
        assert!(depths(1.0) > 1.5, "{}", depths(1.0));
    }

    #[test]
    fn a_kick_pushes_once_and_bass_notes_after_it_do_not() {
        let kicks = |t: f32| {
            let note = |at: f32| (-(t * 2.0 + at).fract() * 4.5).exp();
            [note(0.0), note(0.0).max(note(0.3)), 0.0, 0.0]
        };
        let hits = play(MIDDLE, 20.0, kicks).hits;
        assert!(hits.abs_diff(40) <= 1, "{hits}");
        // The hardest hit throws, and it never runs away.
        let loud = play(MIDDLE, 20.0, |t| [f32::from((t * 4.0).fract() < 0.5); 4]);
        for ball in loud.balls {
            assert!(ball.at.iter().all(|v| v.abs() < 4.0), "{:?}", ball.at);
        }
    }

    #[test]
    fn each_light_has_its_own_gaps() {
        let dark = |light: Light, highs: f32| {
            let wanted = Wanted { light, ..MIDDLE };
            let mut poi = Poi::new(0, wanted);
            let mut dark = 0;
            for i in 0..10 * RATE {
                let tick = (-(i as f32 * STEP * 4.0).fract() * 6.0).exp();
                poi.advance(wanted, [0.0, 0.0, 0.0, highs * tick], 1.0);
                dark += u32::from(poi.shine(0) < 0.1);
            }
            dark as f32 / (10 * RATE) as f32
        };
        assert_eq!(dark(Light::Steady, 1.0), 0.0);
        assert_eq!(dark(Light::Dashes, 0.0), 0.0);
        let found = [
            dark(Light::Dashes, 1.0),
            dark(Light::Blink, 0.0),
            dark(Light::Stutter, 0.0),
        ];
        assert!(
            found.iter().all(|part| (0.04..0.6).contains(part)),
            "{found:?}"
        );
    }
}
