//! How the threads move. No drawing here: it only says where every thread is at each step of the clock.
pub const POINTS: usize = 64;
/// Steps a second of the pattern clock.
pub const RATE: u32 = 120;
const STEP: f32 = 1.0 / RATE as f32;

/// One place on a thread: x and y in picture heights, light, and thickness (1 is an ordinary thread).
pub type Point = [f32; 4];

fn mix(a: f32, b: f32, x: f32) -> f32 {
    a + (b - a) * x
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The same numbers every run.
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

/// Smooth noise from -1 to 1.
fn noise(x: f32, y: f32) -> f32 {
    let slope = |ix: i32, iy: i32| {
        let mut h =
            (ix as u32).wrapping_mul(0x8da6_b343) ^ (iy as u32).wrapping_mul(0xd816_3841) ^ 0x5bd1;
        h = (h ^ (h >> 13)).wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        let slope = |bits: u32| (bits & 0xffff) as f32 / 32767.5 - 1.0;
        slope(h) * (x - ix as f32) + slope(h >> 16) * (y - iy as f32)
    };
    let (ix, iy) = (x.floor(), y.floor());
    let ease = |f: f32| f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let (fx, fy) = (ease(x - ix), ease(y - iy));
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
struct Bundle {
    seed: f32,
    /// For both ends: the point it holds, the one it held before, and how far it is on its way.
    ends: [(usize, usize, Glide); 2],
    wait: f32,
    light: f32,
}

struct Thread {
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
struct Fork {
    parent: usize,
    at: usize,
    turn: f32,
    long: f32,
    seed: f32,
    age: f32,
    life: f32,
}

const BUNDLES: usize = 7;
const EACH: usize = 7;
const FORKS: usize = 26;
const SOURCES: usize = 7;

pub struct Threads {
    dice: Dice,
    bundles: Vec<Bundle>,
    threads: Vec<Thread>,
    forks: Vec<Fork>,
    aspect: f32,
    energy: f32,
    /// Runs faster with more energy, so that nothing jumps when the energy changes.
    clock: f32,
    /// Count of steps so far.
    pub step: u32,
    paths: Vec<[[f32; 2]; POINTS]>,
}

impl Threads {
    pub fn new(aspect: f32) -> Self {
        let mut dice = Dice(11);
        let bundles = (0..BUNDLES)
            .map(|i| Bundle {
                seed: i as f32 * 23.7 + 4.1,
                ends: [i, i + 3].map(|s| (s % SOURCES, s % SOURCES, Glide::at(1.0))),
                wait: dice.between(3.0, 8.0),
                light: 0.0,
            })
            .collect();
        // First threads of all bundles first, so a thread is always worked out after the one it follows.
        let threads = (0..BUNDLES * EACH)
            .map(|i| Thread {
                bundle: i % BUNDLES,
                behind: (i / BUNDLES) as f32 / (EACH - 1) as f32,
                seed: i as f32 * 17.31 + 3.7,
                light: 0.0,
                grown: [0.5; POINTS],
                shortcut: 0.5,
                shortcut_at: dice.between(0.5, 4.0),
            })
            .collect();
        let forks = (0..FORKS)
            .map(|i| Fork {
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
            dice,
            bundles,
            threads,
            forks,
            aspect,
            energy: 0.0,
            clock: 40.0,
            step: 0,
            paths: vec![[[0.0; 2]; POINTS]; BUNDLES * EACH + FORKS],
        }
    }

    pub fn count(&self) -> usize {
        self.paths.len()
    }

    /// Color at the start, seed, whether it is a fork, and how much the color changes along it.
    pub fn info(&self, i: usize) -> Point {
        let hue = |b: usize| {
            let seed = self.bundles[b].seed;
            // Cold when it is quiet, warmer with more energy.
            let base =
                0.2 + 0.16 * noise(self.clock * 0.05, seed) + 0.42 * (b as f32 * 0.618).fract();
            base + 0.15 * self.energy
        };
        match self.threads.get(i) {
            Some(t) => [hue(t.bundle) + 0.06 * t.behind, t.seed, 0.0, 0.3],
            None => {
                let fork = &self.forks[i - self.threads.len()];
                let along = fork.at as f32 / (POINTS - 1) as f32;
                let hue = hue(self.threads[fork.parent].bundle) + 0.3 * (along - 0.5);
                [hue, fork.seed, 1.0, 0.1]
            }
        }
    }

    fn source(&self, i: usize, clock: f32) -> [f32; 2] {
        let f = i as f32;
        // Big, slow loops over the whole picture and a bit outside of it.
        let (x, y) = (
            f * 2.399 + clock * 0.13,
            f * 4.3 + clock * (0.17 + 0.013 * f),
        );
        [
            self.aspect * (0.5 + 0.44 * x.sin() + 0.1 * noise(clock * 0.11, f * 7.7)),
            0.5 + 0.4 * y.cos() + 0.12 * noise(clock * 0.12, f * 3.3 + 50.0),
        ]
    }

    pub fn sources(&self) -> Vec<[f32; 2]> {
        (0..SOURCES).map(|i| self.source(i, self.clock)).collect()
    }

    /// How bright a source is, from the threads that end there.
    pub fn source_light(&self, i: usize) -> f32 {
        let lit = self.bundles.iter().map(|b| {
            let ends = b.ends.iter().map(|(to, before, jump)| {
                f32::from(*to == i) * jump.now() + f32::from(*before == i) * (1.0 - jump.now())
            });
            ends.sum::<f32>() * b.light
        });
        lit.sum::<f32>().min(1.0)
    }

    /// One step. `energy` is 0 for a few lazy threads and 1 for all of them. `on` false puts all out.
    pub fn advance(&mut self, energy: f32, on: bool) {
        self.step += 1;
        self.energy = energy;
        self.clock += STEP * mix(0.75, 1.7, energy);
        let sources = self.sources();
        let clock = self.clock;
        for (i, b) in self.bundles.iter_mut().enumerate() {
            let wanted = on && (i as f32) < mix(2.0, BUNDLES as f32, energy);
            b.light += (f32::from(wanted) - b.light) * STEP / 0.35;
            if b.light < 0.003 && !wanted {
                b.light = 0.0;
            }
            for end in &mut b.ends {
                end.2.age += STEP;
            }
            b.wait -= STEP;
            if b.wait < 0.0 {
                // One end lets go and strikes another point, not one close by.
                b.wait = self.dice.between(3.0, 9.0) * mix(1.3, 0.55, energy);
                let which = usize::from(self.dice.roll() < 0.5);
                let (old, stays) = (b.ends[which].0, b.ends[1 - which].0);
                let start = (self.dice.roll() * SOURCES as f32) as usize;
                let far = |s: &usize| {
                    let gap = |a: usize| sources[*s][a] - sources[stays][a];
                    *s != old && gap(0).hypot(gap(1)) > 0.55
                };
                if let Some(to) = (0..SOURCES).map(|s| (s + start) % SOURCES).find(far) {
                    let mut jump = Glide::at(0.0);
                    jump.go(1.0, self.dice.between(0.2, 0.5));
                    b.ends[which] = (to, old, jump);
                }
            }
        }
        for i in 0..self.threads.len() {
            let dice = &mut self.dice;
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
                t.shortcut_at = dice.between(0.9, mix(5.0, 2.2, energy));
                t.shortcut = dice.roll();
            }
            for (n, grown) in t.grown.iter_mut().enumerate() {
                let u = n as f32 / (POINTS - 1) as f32;
                *grown += (1.0 - *grown) * STEP * 0.6;
                if t.shortcut_at < 0.0 {
                    let near = 1.0 - smooth(0.08, 0.3, (u - t.shortcut).abs());
                    *grown += (0.08 - *grown) * STEP * 22.0 * near;
                }
            }
            let [start, end] = b.ends.map(|(to, before, jump)| {
                [0, 1].map(|a| mix(sources[before][a], sources[to][a], jump.now()))
            });
            // The same movement, a little later for every next thread.
            let late = clock - t.behind * 1.15;
            let sway = |which: f32, axis: f32| {
                let seed = b.seed + which * 11.3 + axis * 5.7;
                0.75 * noise(late * 0.27, seed) + 0.2 * noise(late * 0.7, seed + 40.0)
            };
            let pull = [0, 1].map(|a| {
                let way = end[a] - start[a];
                let axis = a as f32;
                [
                    start[a] + way * 0.3 + sway(0.0, axis),
                    start[a] + way * 0.7 + sway(1.0, axis),
                ]
            });
            let mut path = [[0.0; 2]; POINTS];
            for (n, place) in path.iter_mut().enumerate() {
                let u = n as f32 / (POINTS - 1) as f32;
                let v = 1.0 - u;
                let bend = |a: usize| {
                    v * v * v * start[a]
                        + 3.0 * v * v * u * pull[a][0]
                        + 3.0 * v * u * u * pull[a][1]
                        + u * u * u * end[a]
                };
                let free = (4.0 * u * v).powf(1.6) * t.grown[n] * mix(0.7, 1.1, energy);
                let wiggle = |axis: f32| {
                    0.05 * noise(u * 4.5 + axis * 9.0, late * 0.4 + b.seed)
                        + 0.02 * noise(u * 11.0 + axis * 9.0, clock * 0.7 + t.seed)
                        + 0.012 * noise(u * 24.0 + axis * 9.0, clock * 1.6 + t.seed)
                };
                *place = [bend(0) + free * wiggle(0.0), bend(1) + free * wiggle(1.0)];
            }
            self.paths[i] = path;
        }
        for i in 0..self.forks.len() {
            let dice = &mut self.dice;
            let f = &mut self.forks[i];
            f.age += STEP;
            if f.age > f.life {
                f.life = 0.0;
                let parent = (dice.roll() * self.threads.len() as f32) as usize;
                let often = mix(0.25, 3.2, energy * energy);
                if on && dice.roll() < STEP * often && self.threads[parent].light > 0.5 {
                    f.parent = parent;
                    f.at = dice.between(6.0, POINTS as f32 - 7.0) as usize;
                    let side = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
                    f.turn = side * dice.between(0.35, 1.2);
                    f.long = dice.between(0.07, mix(0.16, 0.36, energy));
                    f.life = dice.between(0.18, 0.55);
                    f.seed = dice.between(0.0, 900.0);
                    f.age = 0.0;
                }
            }
            let f = &self.forks[i];
            let parent = &self.paths[f.parent];
            let at = parent[f.at];
            let (a, b) = (parent[f.at.max(1) - 1], parent[(f.at + 1).min(POINTS - 1)]);
            let way = (b[1] - a[1]).atan2(b[0] - a[0]) + f.turn;
            let (s, c) = way.sin_cos();
            self.paths[self.threads.len() + i] = std::array::from_fn(|n| {
                let u = n as f32 / (POINTS - 1) as f32;
                let far = u * f.long;
                let side = far.min(0.08)
                    * (0.9 * noise(u * 3.5, f.seed + f.age * 1.5)
                        + 0.35 * noise(u * 10.0, f.seed + 9.0 + f.age * 3.0));
                [at[0] + far * c - side * s, at[1] + far * s + side * c]
            });
        }
    }

    /// Where a thread is now.
    pub fn points(&self, i: usize) -> [Point; POINTS] {
        std::array::from_fn(|n| {
            let u = n as f32 / (POINTS - 1) as f32;
            let [x, y] = self.paths[i][n];
            if let Some(t) = self.threads.get(i) {
                let uneven = 1.0 + 0.45 * noise(u * 3.0 + t.seed, self.clock * 0.4 + 9.5);
                let ends = mix(0.35, 1.0, smooth(0.0, 0.06, u.min(1.0 - u)));
                // The first of a bundle burns, the rest are fine silk.
                let size = if t.behind == 0.0 {
                    mix(2.3, 1.7, self.energy)
                } else {
                    0.62
                };
                let light = t.light * if t.behind == 0.0 { 1.0 } else { 0.5 };
                [x, y, light, size * uneven * ends]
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
}
