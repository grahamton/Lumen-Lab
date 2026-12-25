//! How the threads of Filament move. No drawing here: it only says where every thread is at each step of
//! the clock. Every bundle, thread and fork rolls its own dice, so that a beat which lands a step earlier
//! at another frame rate does not change all the others.

pub const POINTS: usize = 64;
/// Steps a second of the pattern clock.
pub const RATE: u32 = 120;
const STEP: f32 = 1.0 / RATE as f32;

/// One place on a thread: x and y in picture heights, light, and thickness (1 is an ordinary thread).
pub type Point = [f32; 4];

fn mix(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

/// How far along the thread a point is, 0 to 1.
fn part(n: usize) -> f32 {
    n as f32 / (POINTS - 1) as f32
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The same numbers every run.
#[derive(Clone)]
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        let mut x = self.0;
        x = (x ^ (x >> 16)).wrapping_mul(0x21f0_aaad);
        x = (x ^ (x >> 15)).wrapping_mul(0x735a_2d97);
        ((x ^ (x >> 15)) >> 8) as f32 / (1 << 24) as f32
    }
    fn between(&mut self, from: f32, to: f32) -> f32 {
        mix(from, to, self.roll())
    }
}

/// Smooth noise from -1 to 1. Exact numbers go in, as the clock runs for days.
fn noise(x: f64, y: f64) -> f32 {
    let slope = |ix: i32, iy: i32| {
        let mut h =
            (ix as u32).wrapping_mul(0x8da6_b343) ^ (iy as u32).wrapping_mul(0xd816_3841) ^ 0x5bd1;
        h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        let slope = |bits: u32| (bits & 0xffff) as f32 / 32767.5 - 1.0;
        slope(h) * (x - f64::from(ix)) as f32 + slope(h >> 16) * (y - f64::from(iy)) as f32
    };
    let (ix, iy) = (x.floor(), y.floor());
    let ease = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (fx, fy) = (ease((x - ix) as f32), ease((y - iy) as f32));
    let (ix, iy) = (ix as i32, iy as i32);
    1.5 * mix(
        mix(slope(ix, iy), slope(ix + 1, iy), fx),
        mix(slope(ix, iy + 1), slope(ix + 1, iy + 1), fx),
        fy,
    )
}

/// A number that rests, then glides to a new value.
#[derive(Clone, Copy, Default)]
struct Glide {
    from: f32,
    to: f32,
    age: f32,
    lasts: f32,
}

impl Glide {
    fn at(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            age: 0.0,
            lasts: 1.0,
        }
    }
    fn now(&self) -> f32 {
        mix(self.from, self.to, smooth(0.0, 1.0, self.age / self.lasts))
    }
    fn go(&mut self, to: f32, lasts: f32) {
        *self = Self {
            from: self.now(),
            to,
            age: 0.0,
            lasts,
        };
    }
}

/// Threads strung between two of the bright points. They all make the same movement, one after the other,
/// so together they twist like a ribbon.
#[derive(Clone)]
struct Bundle {
    dice: Dice,
    seed: f32,
    /// For both ends: the point it holds, the one it held before, and how far it is on its way.
    ends: [(usize, usize, Glide); 2],
    wait: f32,
    light: f32,
    /// How far bass has swept it sideways lately, one place for each step.
    swept: [f32; SWEPT],
    /// How fast it sweeps, and to where.
    speed: f32,
    aim: f32,
}

#[derive(Clone)]
struct Thread {
    dice: Dice,
    bundle: usize,
    /// How far it follows behind the first one, 0 to 1.
    behind: f32,
    seed: f32,
    light: f32,
    /// How far the wiggles have grown, along the thread.
    grown: [f32; POINTS],
    shortcut: f32,
    shortcut_at: f32,
}

/// A small fork that shoots out of a thread and dies.
#[derive(Clone)]
struct Fork {
    dice: Dice,
    parent: usize,
    at: usize,
    turn: f32,
    long: f32,
    seed: f32,
    age: f32,
    life: f32,
}

/// The last thread of a bundle is swept this many steps after the first.
const SWEPT: usize = 48;
/// The least time from one hit of the bass to the next, in seconds of the room.
const BETWEEN_HITS: f32 = 0.22;
/// How far the hardest hit sweeps the middle of a thread, in picture heights.
const SWEEP: f32 = 0.75;
const BUNDLES: usize = 7;
const EACH: usize = 7;
const FORKS: usize = 26;
pub const SOURCES: usize = 7;

#[derive(Clone)]
pub struct Threads {
    bundles: Vec<Bundle>,
    threads: Vec<Thread>,
    forks: Vec<Fork>,
    aspect: f32,
    /// 0 for a few lazy threads, 1 for all of them.
    energy: f32,
    /// How loud the bass was lately, seconds since its last hit, and the lowest it went since
    /// then, or nothing while that hit still sounds.
    loud: f32,
    rested: f32,
    low: Option<f32>,
    hits: u32,
    highs: f32,
    /// Runs faster with more energy, so that nothing jumps when the energy changes.
    clock: f64,
    /// Count of steps so far.
    pub step: u32,
    paths: Vec<[[f32; 2]; POINTS]>,
}

impl Threads {
    pub fn new(aspect: f32, energy: f32) -> Self {
        let bundles = (0..BUNDLES)
            .map(|i| {
                let mut dice = Dice(1000 + i as u32 * 7919);
                Bundle {
                    seed: i as f32 * 23.7 + 4.1,
                    ends: [i, i + 3].map(|s| (s % SOURCES, s % SOURCES, Glide::at(1.0))),
                    wait: dice.between(3.0, 8.0),
                    light: 0.0,
                    swept: [0.0; SWEPT],
                    speed: 0.0,
                    aim: 0.0,
                    dice,
                }
            })
            .collect();
        // First threads of all bundles first, so a thread is always worked out after the one it follows.
        let threads = (0..BUNDLES * EACH)
            .map(|i| {
                let mut dice = Dice(200_000 + i as u32 * 7919);
                Thread {
                    bundle: i % BUNDLES,
                    behind: (i / BUNDLES) as f32 / (EACH - 1) as f32,
                    seed: i as f32 * 17.31 + 3.7,
                    light: 0.0,
                    grown: [0.5; POINTS],
                    shortcut: 0.5,
                    shortcut_at: dice.between(0.5, 4.0),
                    dice,
                }
            })
            .collect();
        let forks = (0..FORKS)
            .map(|i| Fork {
                dice: Dice(3_000_000 + i as u32 * 7919),
                parent: 0,
                at: 0,
                turn: 0.0,
                long: 0.0,
                seed: i as f32 * 5.9 + 1.3,
                age: 1.0,
                life: 0.0,
            })
            .collect();
        Self {
            bundles,
            threads,
            forks,
            aspect,
            energy,
            loud: 0.0,
            rested: 9.0,
            low: Some(0.0),
            hits: 0,
            highs: 0.0,
            clock: 40.0,
            step: SWEPT as u32,
            paths: vec![[[0.0; 2]; POINTS]; BUNDLES * EACH + FORKS],
        }
    }

    pub fn count(&self) -> usize {
        self.paths.len()
    }

    /// Color at the start, seed, how much light it leaves behind, and how much the color changes along it.
    fn info(&self, i: usize) -> Point {
        let hue = |b: usize| {
            let seed = self.bundles[b].seed;
            // Cold when it is quiet, warmer with more energy.
            let base = 0.2
                + 0.16 * noise(self.clock * 0.05, f64::from(seed))
                + 0.42 * (b as f32 * 0.618).fract();
            base + 0.15 * self.energy
        };
        // More threads leave less each.
        let leaves = 1.0 - 0.45 * self.energy;
        match self.threads.get(i) {
            Some(t) => [hue(t.bundle) + 0.06 * t.behind, t.seed, leaves, 0.3],
            None => {
                let fork = &self.forks[i - self.threads.len()];
                let along = fork.at as f32 / (POINTS - 1) as f32;
                let hue = hue(self.threads[fork.parent].bundle) + 0.3 * (along - 0.5);
                [hue, fork.seed, leaves, 0.1]
            }
        }
    }

    fn source(&self, i: usize, clock: f64) -> [f32; 2] {
        let f = i as f64;
        // Big, slow loops over the whole picture and a bit outside of it.
        let (x, y) = (
            f * 2.399 + clock * 0.13,
            f * 4.3 + clock * (0.17 + 0.013 * f),
        );
        [
            self.aspect * (0.5 + 0.44 * x.sin() as f32 + 0.1 * noise(clock * 0.11, f * 7.7)),
            0.5 + 0.4 * y.cos() as f32 + 0.12 * noise(clock * 0.12, f * 3.3 + 50.0),
        ]
    }

    fn sources(&self) -> Vec<[f32; 2]> {
        (0..SOURCES).map(|i| self.source(i, self.clock)).collect()
    }

    /// How bright a source is, from the threads that end there.
    fn source_light(&self, i: usize) -> f32 {
        let lit = self.bundles.iter().map(|b| {
            let ends = b.ends.iter().map(|(to, before, jump)| {
                f32::from(*to == i) * jump.now() + f32::from(*before == i) * (1.0 - jump.now())
            });
            ends.sum::<f32>() * b.light
        });
        lit.sum::<f32>().min(1.0)
    }

    /// One step. `base` is how much is going on without music, 0 to 1. `music` is the kick, bass, mids and
    /// highs. `pace`: seconds of the pattern in each second of the room.
    pub fn advance(&mut self, base: f32, music: [f32; 4], pace: f32) {
        self.step += 1;
        let room = STEP / pace.max(1.0);
        let [_, bass, mids, highs] = music.map(|band| band.clamp(0.0, 1.0));
        // Mids bring more threads, and any music brings some.
        let wanted = base + (1.0 - base) * (0.55 * mids + 0.2 * bass);
        self.energy += (wanted - self.energy) * (1.0 - (-room / 0.35).exp());
        let quick = if highs > self.highs { 0.02 } else { 0.18 };
        self.highs += (highs - self.highs) * (1.0 - (-room / quick).exp());
        let hit = self.hit(bass, room);

        let (energy, highs) = (self.energy, self.highs);
        self.clock += f64::from(STEP * mix(0.75, 1.7, energy));
        let sources = self.sources();
        let clock = self.clock;
        for (i, b) in self.bundles.iter_mut().enumerate() {
            let wanted = (i as f32) < mix(2.0, BUNDLES as f32, energy);
            b.light += (f32::from(wanted) - b.light) * STEP / 0.35;
            if b.light < 0.003 && !wanted {
                b.light = 0.0;
            }
            for end in &mut b.ends {
                end.2.age += STEP;
            }
            b.wait -= STEP;
            if let Some(hard) = hit {
                // From side to side with the beat, and neighbors against each other.
                let side = if (self.hits as usize + i).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                b.aim = side * hard * SWEEP;
                // One bundle after the other lets go on the beat.
                if self.hits as usize % BUNDLES == i {
                    b.wait = b.wait.min(0.0);
                }
            }
            // A spring that does not swing over, and what it goes to dies away.
            b.aim *= (-STEP / 0.45).exp();
            let last = b.swept[(self.step as usize - 1) % SWEPT];
            b.speed += (81.0 * (b.aim - last) - 18.0 * b.speed) * STEP;
            b.swept[self.step as usize % SWEPT] = last + b.speed * STEP;

            if b.wait <= 0.0 {
                // One end lets go and strikes another point, not one close by.
                b.wait = b.dice.between(3.0, 9.0) * mix(1.3, 0.55, energy);
                let which = usize::from(b.dice.roll() < 0.5);
                let (old, stays) = (b.ends[which].0, b.ends[1 - which].0);
                let start = (b.dice.roll() * SOURCES as f32) as usize;
                let far = |s: &usize| {
                    let gap = |a: usize| sources[*s][a] - sources[stays][a];
                    *s != old && gap(0).hypot(gap(1)) > 0.55
                };
                let lasts = b.dice.between(0.2, 0.5);
                // Not while that end is still on its way.
                let rests = b.ends[which].2.now() >= 1.0;
                let to = (0..SOURCES).map(|s| (s + start) % SOURCES).find(far);
                if let Some(to) = to.filter(|_| rests) {
                    let mut jump = Glide::at(0.0);
                    jump.go(1.0, lasts);
                    b.ends[which] = (to, old, jump);
                }
            }
        }
        for i in 0..self.threads.len() {
            let t = &mut self.threads[i];
            let b = &self.bundles[t.bundle];
            let many = mix(1.0, EACH as f32, energy.powf(1.2));
            let shown = ((many - (i / BUNDLES) as f32).clamp(0.0, 1.0)) * b.light;
            t.light += (shown - t.light) * STEP / 0.3;
            if shown == 0.0 && t.light < 0.003 {
                t.light = 0.0;
            }
            // The wiggles grow until the thread takes a shortcut past them.
            t.shortcut_at -= STEP;
            if t.shortcut_at < -0.12 {
                t.shortcut_at = t.dice.between(0.9, mix(5.0, 2.2, energy));
                t.shortcut = t.dice.roll();
            }
            for (n, grown) in t.grown.iter_mut().enumerate() {
                *grown += (1.0 - *grown) * STEP * 0.6;
                if t.shortcut_at < 0.0 {
                    let near = 1.0 - smooth(0.08, 0.3, (part(n) - t.shortcut).abs());
                    *grown += (0.08 - *grown) * STEP * 22.0 * near;
                }
            }
            let [start, end] = b.ends.map(|(to, before, jump)| {
                [0, 1].map(|a| mix(sources[before][a], sources[to][a], jump.now()))
            });
            // The same movement, a little later for every next thread.
            let late = clock - f64::from(t.behind) * 1.15;
            let sway = |which: f64, axis: f64| {
                let seed = f64::from(b.seed) + which * 11.3 + axis * 5.7;
                0.75 * noise(late * 0.27, seed) + 0.2 * noise(late * 0.7, seed + 40.0)
            };
            let long = (end[0] - start[0]).hypot(end[1] - start[1]).max(0.01);
            let ago = (t.behind * (SWEPT - 1) as f32) as usize;
            let swept = b.swept[(self.step as usize + SWEPT - ago) % SWEPT] / long;
            let across = [-(end[1] - start[1]) * swept, (end[0] - start[0]) * swept];
            let pull = [0, 1].map(|a| {
                let way = end[a] - start[a];
                let axis = a as f64;
                [
                    start[a] + way * 0.3 + sway(0.0, axis) + across[a],
                    start[a] + way * 0.7 + sway(1.0, axis) + across[a],
                ]
            });
            let (seed, bundle_seed) = (f64::from(t.seed), f64::from(b.seed));
            let mut path = [[0.0; 2]; POINTS];
            for (n, place) in path.iter_mut().enumerate() {
                let u = part(n);
                let v = 1.0 - u;
                let bend = |a: usize| {
                    v * v * v * start[a]
                        + 3.0 * v * v * u * pull[a][0]
                        + 3.0 * v * u * u * pull[a][1]
                        + u * u * u * end[a]
                };
                let free = (4.0 * u * v).powf(1.6) * t.grown[n] * mix(0.7, 1.1, energy);
                let along = f64::from(u);
                // Highs make it crackle.
                let wiggle = |axis: f64| {
                    0.05 * noise(along * 4.5 + axis * 9.0, late * 0.4 + bundle_seed)
                        + (0.02 + 0.012 * highs)
                            * noise(along * 11.0 + axis * 9.0, clock * 0.7 + seed)
                        + (0.012 + 0.02 * highs)
                            * noise(along * 24.0 + axis * 9.0, clock * 1.6 + seed)
                };
                *place = [bend(0) + free * wiggle(0.0), bend(1) + free * wiggle(1.0)];
            }
            self.paths[i] = path;
        }
        for i in 0..self.forks.len() {
            let f = &mut self.forks[i];
            f.age += STEP;
            if f.age > f.life {
                f.life = 0.0;
                let parent = (f.dice.roll() * self.threads.len() as f32) as usize;
                let often = mix(0.25, 3.2, energy * energy) + 9.0 * highs;
                if f.dice.roll() < STEP * often && self.threads[parent].light > 0.5 {
                    f.parent = parent;
                    f.at = f.dice.between(6.0, POINTS as f32 - 7.0) as usize;
                    let side = if f.dice.roll() < 0.5 { -1.0 } else { 1.0 };
                    f.turn = side * f.dice.between(0.35, 1.2);
                    f.long = f.dice.between(0.07, mix(0.16, 0.36, energy));
                    f.life = f.dice.between(0.18, 0.55);
                    f.seed = f.dice.between(0.0, 900.0);
                    f.age = 0.0;
                }
            }
            let f = &self.forks[i];
            let parent = &self.paths[f.parent];
            let at = parent[f.at];
            let (a, b) = (parent[f.at.max(1) - 1], parent[(f.at + 1).min(POINTS - 1)]);
            let way = (b[1] - a[1]).atan2(b[0] - a[0]) + f.turn;
            let (s, c) = way.sin_cos();
            let (seed, age) = (f64::from(f.seed), f64::from(f.age));
            self.paths[self.threads.len() + i] = std::array::from_fn(|n| {
                let u = part(n);
                let far = u * f.long;
                let side = far.min(0.08)
                    * (0.9 * noise(f64::from(u) * 3.5, seed + age * 1.5)
                        + 0.35 * noise(f64::from(u) * 10.0, seed + 9.0 + age * 3.0));
                [at[0] + far * c - side * s, at[1] + far * s + side * c]
            });
        }
    }

    /// How hard the bass hits at this step, if it does. `room`: seconds since the last step.
    fn hit(&mut self, bass: f32, room: f32) -> Option<f32> {
        self.rested += room;
        let hard = ((bass - 0.12) / 0.6).clamp(0.0, 1.0);
        self.loud = hard.max(self.loud * (-room / 0.8).exp());
        if self.low.is_some() || hard < 0.2 || hard < 0.6 * self.loud {
            self.low = Some(self.low.unwrap_or(1.0).min(hard));
        }
        // It has to rise. A note that dies away is not another hit.
        if hard < 0.25 || self.low.is_none_or(|low| hard - low < 0.12) {
            return None;
        }
        // One that comes too early is left out. It must not sweep late, off the beat.
        self.low = None;
        if self.rested < BETWEEN_HITS {
            return None;
        }
        self.rested = 0.0;
        self.hits += 1;
        Some(hard)
    }

    /// Where a thread is now.
    fn points(&self, i: usize) -> [Point; POINTS] {
        std::array::from_fn(|n| {
            let u = part(n);
            let [x, y] = self.paths[i][n];
            if let Some(t) = self.threads.get(i) {
                let along = f64::from(u * 3.0 + t.seed);
                let uneven = 1.0 + 0.45 * noise(along, self.clock * 0.4 + 9.5);
                let ends = mix(0.35, 1.0, smooth(0.0, 0.06, u.min(1.0 - u)));
                // The first of a bundle burns, the rest are fine silk.
                let (light, size) = if t.behind == 0.0 {
                    (1.0, mix(2.3, 1.7, self.energy))
                } else {
                    (0.5, 0.62)
                };
                [x, y, t.light * light, size * uneven * ends]
            } else {
                let f = &self.forks[i - self.threads.len()];
                if f.life == 0.0 {
                    return [x, y, 0.0, 1.0];
                }
                let reach = smooth(0.0, 0.09, f.age) * 1.3;
                let tip = 1.0 - smooth(reach - 0.3, reach, u);
                let fades = 1.0 - smooth(f.life * 0.4, f.life, f.age);
                let light = tip * fades * self.threads[f.parent].light;
                [x, y, light * (1.0 - 0.6 * u), mix(0.8, 0.35, u)]
            }
        })
    }

    /// Everything the shader needs of a step: a row for every thread, with its color and seed at the end.
    pub fn rows(&self) -> Vec<Point> {
        let mut rows = Vec::with_capacity(self.count() * (POINTS + 1));
        for i in 0..self.count() {
            rows.extend(self.points(i));
            rows.push(self.info(i));
        }
        rows
    }

    /// The bright points, as x, y and light.
    pub fn spots(&self) -> [Point; SOURCES] {
        let sources = self.sources();
        std::array::from_fn(|i| [sources[i][0], sources[i][1], self.source_light(i), 0.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(secs: f32, music: impl Fn(f32) -> [f32; 4]) -> Threads {
        let mut threads = Threads::new(16.0 / 9.0, 0.5);
        for i in 0..(secs / STEP) as u32 {
            threads.advance(0.5, music(i as f32 * STEP), 1.0);
        }
        threads
    }

    #[test]
    fn every_beat_sweeps_the_threads_but_a_rumble_does_not() {
        for bpm in [70.0, 120.0, 175.0] {
            let threads = play(20.0, |t| {
                let bass = (-(t * bpm / 60.0).fract() / bpm * 540.0).exp();
                [bass, bass, 0.0, 0.0]
            });
            let beats = (20.0 * bpm / 60.0) as u32;
            assert!(threads.hits.abs_diff(beats) <= 1, "{bpm}: {}", threads.hits);
        }
        assert_eq!(play(20.0, |_| [1.0, 1.0, 0.0, 0.0]).hits, 1);
        let fast = play(20.0, |t| {
            [0.0, f32::from((t * 15.0).fract() < 0.4), 0.0, 0.0]
        });
        assert!(fast.hits as f32 <= 20.0 / BETWEEN_HITS);
    }

    #[test]
    fn threads_stay_near_the_picture_and_mids_bring_more() {
        let lit = |threads: &Threads| threads.threads.iter().filter(|t| t.light > 0.3).count();
        let loud = play(60.0, |t| {
            let bass = f32::from((t * 2.0).fract() < 0.2);
            [bass, bass, 0.9, 0.5]
        });
        for thread in &loud.paths {
            for [x, y] in thread {
                assert!(
                    (-1.5..3.3).contains(x) && (-1.5..2.5).contains(y),
                    "{x}, {y}"
                );
            }
        }
        assert!(lit(&loud) > lit(&play(10.0, |_| [0.0; 4])));
    }

    #[test]
    fn after_days_the_movement_is_as_smooth_as_at_the_start() {
        let step = |clock: f64| {
            let mut threads = Threads::new(16.0 / 9.0, 0.5);
            threads.clock = clock;
            threads.advance(0.5, [0.0; 4], 1.0);
            let mut most = 0.0_f32;
            for _ in 0..120 {
                let before = threads.paths[0];
                threads.advance(0.5, [0.0; 4], 1.0);
                for (a, b) in before.iter().zip(&threads.paths[0]) {
                    most = most.max((a[0] - b[0]).hypot(a[1] - b[1]));
                }
            }
            most
        };
        assert!(step(400_000.0) < 0.03, "it jumps");
    }

    #[test]
    fn a_beat_at_another_frame_rate_moves_the_threads_the_same() {
        let at_fps = |fps: u32| {
            let mut threads = Threads::new(16.0 / 9.0, 0.5);
            let heard = |frame: u32| {
                let t = frame as f32 / fps as f32;
                (t * 4.0).sin().max(0.0) * f32::from(t < 0.75)
            };
            for _ in 0..720 {
                threads.advance(0.5, [0.0; 4], 1.0);
            }
            let steps = RATE / fps;
            for i in 0..180 {
                let (frame, part) = (i / steps, (i % steps + 1) as f32 / steps as f32);
                let bass = mix(heard(frame), heard(frame + 1), part);
                threads.advance(0.5, [bass, bass, 0.5 * bass, 0.0], 1.0);
            }
            threads
        };
        let (slow, fast) = (at_fps(30), at_fps(120));
        // The end of the note is not a second hit.
        assert_eq!((slow.hits, fast.hits), (1, 1));
        let mut most = 0.0_f32;
        for (i, (a, b)) in slow.paths.iter().zip(&fast.paths).enumerate() {
            let off = (a.iter().zip(b))
                .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                .fold(0.0, f32::max);
            if i < slow.threads.len() {
                most = most.max(off);
            }
        }
        assert!(most < 0.01, "{most} of the height apart");
    }
}
