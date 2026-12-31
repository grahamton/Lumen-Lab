//! Where the lights of the toys are, worked out on the processor in steps of the pattern clock.
use std::collections::VecDeque;
use std::f32::consts::TAU;

/// Steps a second, and how many of them make one stored moment.
pub const RATE: i64 = 240;
pub type V = [f32; 3];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V, k: f32) -> V {
    a.map(|v| v * k)
}
fn length(a: V) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn unit(a: V) -> V {
    mul(a, 1.0 / length(a).max(1e-6))
}

/// A random value from 0 to 1 that is always the same for the same numbers.
pub fn random(i: usize, salt: u32) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x8da6_b343) ^ salt.wrapping_mul(0xcb1a_b31f);
    h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
    h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
    ((h ^ (h >> 15)) >> 8) as f32 / 16_777_216.0
}

/// Slow wandering from -1 to 1 that doesn't repeat.
fn wander(t: f64, salt: f64) -> f32 {
    let s = |rate: f64, at: f64| (t * rate + at * salt).sin();
    ((s(1.0, 1.7) + s(0.618, 4.1) * 0.8 + s(1.41, 2.3) * 0.5) / 2.3) as f32
}

/// Packs a hue (0 to 1) and a brightness (0 to 1) in one number.
fn packed(hue: f32, light: f32) -> f32 {
    (light.clamp(0.0, 1.0) * 255.0).round() + hue.rem_euclid(1.0) * 0.99
}

/// Whips, and the strands of all of them together.
const WHIPS: usize = 2;
pub const FIBERS: usize = 176;
pub const NODES: usize = 16;

/// Turns `v` around the axis `k` (1 long).
fn turned(v: V, k: V, angle: f32) -> V {
    let (s, c) = angle.sin_cos();
    let cross = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    let along = (k[0] * v[0] + k[1] * v[1] + k[2] * v[2]) * (1.0 - c);
    [0, 1, 2].map(|i| v[i] * c + cross[i] * s + k[i] * along)
}

/// Strands of light that start in one point for each whip. The point drifts and turns. The farther out on a
/// strand, the later it follows, and waves run outward along it, so it bends everywhere and never sticks out
/// like a spoke. In meters, with the middle of the picture at 0.
pub struct Whip {
    /// The point of each whip and how it is turned, the newest first.
    past: [VecDeque<(V, [V; 3])>; WHIPS],
    at: Vec<[V; NODES]>,
    /// Where the strands would be without walls.
    free: Vec<[V; NODES]>,
    /// How bright each place is, 0 to 1. Less where many strands press against a wall.
    light: Vec<[f32; NODES]>,
    hue: f64,
    kick: Hits,
    bass: Hits,
    highs: Hits,
    /// The flick of each strand: how far its end is bent, in radians, how much longer it is, and
    /// the push behind that, which itself builds up softly.
    flicks: Vec<[f32; 4]>,
    /// How far mids have opened the bundles, 0 to 1.
    open: f32,
    /// How much hits have thrown the whips around lately, 0 to 1. `stir` is where that is heading.
    pub busy: f32,
    stir: f32,
    thrown: [Thrown; WHIPS],
}

/// Finds hits in one part of the music, `between` seconds apart at least, the same way as Filament does in the app.
#[derive(Default)]
struct Hits {
    /// How loud it was lately, seconds since its last hit, and the lowest it went since then, or
    /// nothing while that hit still sounds.
    loud: f32,
    rested: f32,
    low: Option<f32>,
    count: usize,
}

impl Hits {
    fn hear(&mut self, sound: f32, between: f32, dt: f32) -> Option<f32> {
        self.rested += dt;
        let hard = ((sound - 0.12) / 0.6).clamp(0.0, 1.0);
        self.loud = hard.max(self.loud * (-dt / 0.8).exp());
        if self.low.is_some() || hard < 0.2 || hard < 0.6 * self.loud {
            self.low = Some(self.low.unwrap_or(1.0).min(hard));
        }
        if hard < 0.25 || self.low.is_none_or(|low| hard - low < 0.12) {
            return None;
        }
        self.low = None;
        if self.rested < between {
            return None;
        }
        self.rested = 0.0;
        self.count += 1;
        Some(hard)
    }
}

/// What a hit of the bass does to one whip: a crack around its point, and a lunge of the point itself.
#[derive(Clone, Copy)]
struct Thrown {
    way: f32,
    /// Hits since it last turned back.
    same: u32,
    push: f32,
    spin: f32,
    /// A hit pulls the strands tight, 0 to 1, so their ends snap forward on the beat. `pull` is where
    /// that is heading.
    pull: f32,
    taut: f32,
    off: [f32; 2],
    speed: [f32; 2],
}

impl Thrown {
    fn step(&mut self, dt: f32) {
        self.push *= (-dt / 0.17).exp();
        // Going slack faster than this would run the strands backward, which makes kinks.
        self.pull *= (-dt / 0.25).exp();
        self.taut += (self.pull - self.taut) * dt / 0.04;
        // It takes a moment to get going, so that nothing jumps.
        self.spin += (self.push - self.spin) * dt / 0.035;
        for k in 0..2 {
            self.speed[k] -= (25.0 * self.off[k] + 10.0 * self.speed[k]) * dt;
            self.off[k] += self.speed[k] * dt;
        }
    }
}

/// How far away the camera is, the same as in the shader.
const AWAY: f32 = 4.3;

/// The box that holds the strands, as it is seen in the picture. Half its size is `half`.
#[derive(Clone, Copy)]
pub struct Walls {
    pub middle: [f32; 2],
    pub half: [f32; 2],
    pub tilt: f32,
}

impl Walls {
    /// A little inside a 16:9 picture.
    pub const REST: Self = Self {
        middle: [0.0; 2],
        half: [2.42, 1.34],
        tilt: 0.0,
    };

    /// Drifts, turns, and gets smaller and larger. In the app a hand or a mover can do this.
    pub fn moving(t: f64) -> Self {
        let half = [
            1.95 + 0.70 * wander(t * 0.62, 3.3),
            1.14 + 0.32 * wander(t * 0.74, 7.1),
        ];
        Self {
            middle: [0.75 * wander(t * 0.55, 1.9), 0.28 * wander(t * 0.68, 5.7)],
            half,
            tilt: 0.42 * wander(t * 0.47, 8.8),
        }
    }

    /// Where a strand ends up that wants to be at `at`. It lies flat against a wall and slides along it.
    /// Also how hard it presses, in meters. `inset` is how far from the wall it stays, so that strands lie side by side.
    fn hold(&self, at: V, start: [f32; 2], inset: f32) -> (V, f32) {
        // Worked out as the camera sees it, so that the walls are straight in the picture.
        let near = AWAY / (AWAY - at[2]);
        let (s, c) = self.tilt.sin_cos();
        let inside = |p: [f32; 2]| {
            let q = [p[0] - self.middle[0], p[1] - self.middle[1]];
            [q[0] * c + q[1] * s, q[1] * c - q[0] * s]
        };
        let q = inside([at[0] * near, at[1] * near]);
        let from = inside(start);
        let soft = |x: f32| 0.5 * (x + (x * x + 0.012).sqrt());
        let held = |k: usize, v: f32| {
            let most = (self.half[k] - inset).max(0.1);
            let v = most - soft(most - v);
            soft(v + most) - most
        };
        let over = [0, 1].map(|k| (q[k] - held(k, q[k])).abs());
        // What has no room goes sideways.
        let aside = |k: usize| 0.45 * over[1 - k] * (2.0 * (q[k] - from[k])).tanh();
        let q = [held(0, q[0] + aside(0)), held(1, q[1] + aside(1))];
        let at = [
            (q[0] * c - q[1] * s + self.middle[0]) / near,
            (q[1] * c + q[0] * s + self.middle[1]) / near,
            at[2],
        ];
        (at, over[0] + over[1])
    }
}

/// How hard highs flick the end of a strand, in radians a second.
const FLICK: f32 = 62.0;

/// Steps that a strand can be late.
const LATE: usize = 150;

impl Whip {
    pub fn new() -> Self {
        // The second one starts upside down, so that together they reach everywhere.
        let past = [1.0, -1.0].map(|side| {
            let turned = [[side, 0.0, 0.0], [0.0, side, 0.0], [0.0, 0.0, 1.0]];
            VecDeque::from(vec![([0.0; 3], turned); LATE + 2])
        });
        Self {
            past,
            at: vec![[[0.0; 3]; NODES]; FIBERS],
            free: vec![[[0.0; 3]; NODES]; FIBERS],
            light: vec![[1.0; NODES]; FIBERS],
            hue: 0.0,
            kick: Hits::default(),
            bass: Hits::default(),
            highs: Hits::default(),
            flicks: vec![[0.0; 4]; FIBERS],
            open: 0.0,
            busy: 0.0,
            stir: 0.0,
            thrown: [1.0, -1.0].map(|way| Thrown {
                way,
                same: 0,
                push: 0.0,
                spin: 0.0,
                pull: 0.0,
                taut: 0.0,
                off: [0.0; 2],
                speed: [0.0; 2],
            }),
        }
    }

    fn tuft(f: usize) -> usize {
        if random(f, 5) > 0.95 {
            1000 + f
        } else {
            f % WHIPS * 13 + f / WHIPS * 7 % 13
        }
    }

    /// `base` is how much moves without music.
    pub fn step(
        &mut self,
        t: f64,
        base: f32,
        [kick, bass, mids, highs]: [f32; 4],
        walls: Option<Walls>,
    ) {
        let energy = base;
        let dt = 1.0 / RATE as f32;
        // The kick throws the whips. Bass notes play between the beats, so they only do it in music that
        // has had no kick for a while.
        let beat = self.kick.hear(kick, 0.22, dt);
        let note = self.bass.hear(bass, 0.22, dt);
        let hit = beat.or(note.filter(|_| self.kick.rested > 1.2));
        // Highs flick the ends of whole tufts, others each time. An end that goes out and back on one
        // line leaves a sharp point, so it goes around in a loop, and starts softly. It is stronger
        // while bass throws the whips, or it would not be seen.
        let tick = self.highs.hear(highs, 0.09, dt);
        for (f, [bend, longer, push, kick]) in self.flicks.iter_mut().enumerate() {
            if let Some(hard) = tick {
                let dice = self.highs.count * 2000 + Self::tuft(f);
                if random(dice, 50) < 0.27 {
                    let side = if random(dice, 51) < 0.5 { -1.0 } else { 1.0 };
                    let own = 0.75 + 0.5 * random(dice, 52) + 0.25 * random(f, 53);
                    *kick += FLICK * (1.0 + 0.6 * self.busy) * hard * side * own;
                }
            }
            *kick -= *kick * dt / 0.05;
            *push += (*kick - *push) * dt / 0.03;
            let (b, l) = (*bend, *longer);
            *bend += (*push - 9.0 * b - 15.0 * l) * dt;
            *longer += (15.0 * b - 9.0 * l) * dt;
        }
        self.stir = hit.unwrap_or(0.0).max(self.stir * (-dt / 1.6).exp());
        self.busy += (self.stir - self.busy) * dt / 0.30;
        let calm = 1.0 - self.busy;
        // Bundles open like a hand while a chord sounds, and close slower.
        let slow = if mids > self.open { 0.14 } else { 0.38 };
        self.open += (mids.clamp(0.0, 1.0) - self.open) * dt / slow;
        let wide_open = self.open;
        // Strands of a tuft stand this far apart.
        let spread = 0.10 + 0.42 * wide_open;
        for (w, thrown) in self.thrown.iter_mut().enumerate() {
            if let Some(hard) = hit {
                // Mostly on in the same way, in one large sweep. Turning back each time would tangle the strands.
                let dice = (self.kick.count + self.bass.count) * WHIPS + w;
                thrown.same += 1;
                if thrown.same > 5 && random(dice, 40) > 0.70 {
                    thrown.same = 0;
                    thrown.way = -thrown.way;
                }
                thrown.push = 13.0 * hard * thrown.way;
                thrown.pull = 1.25 * hard;
                let (s, c) = (TAU * random(dice, 41)).sin_cos();
                thrown.speed[0] += 1.9 * hard * c;
                thrown.speed[1] += 1.2 * hard * s;
            }
            thrown.step(dt);
        }
        self.hue += f64::from(dt * (0.10 + 0.26 * energy));
        let wide = 0.45 + 0.55 * energy;
        let room = walls.unwrap_or(Walls::REST);
        let first = self.past[0][0].1[0];
        for (w, past) in self.past.iter_mut().enumerate() {
            let own = w as f64 * 11.3;
            let side = 1.0 - 2.0 * w as f32;
            // It swings one way, slows down, and turns back. That is what throws the strands.
            let way = side * (2.0 * wander(t * 0.80 + own, 6.1) + 0.25).tanh();
            let axis = unit([
                0.8 * wander(t * 0.41 + own, 2.2),
                0.8 * wander(t * 0.37 + own, 8.3),
                1.0,
            ]);
            let thrown = &self.thrown[w];
            let angle =
                dt * (TAU * (0.06 + 0.66 * energy) * way * (0.35 + 0.65 * calm) + thrown.spin);
            // The second one slowly turns away from the first, so that no side stays empty when it is quiet.
            let heading = past[0].1[0];
            let away = heading[1] * first[0] - heading[0] * first[1];
            let angle = angle + if w > 0 { 0.8 * dt * away * calm } else { 0.0 };
            let turned = past[0].1.map(|v| unit(turned(v, axis, angle)));
            // Each has its own side of the box, but they do meet. They go where the box goes.
            let point = [
                room.middle[0]
                    + room.half[0] * (-0.36 * side + 0.42 * wide * wander(t * 0.95 + own, 5.3))
                    + thrown.off[0],
                room.middle[1]
                    + room.half[1] * 0.50 * wide * wander(t * 1.15 + own, 9.7)
                    + thrown.off[1],
                0.30 * wide * wander(t * 0.8 + own, 3.9),
            ];
            past.push_front((point, turned));
            past.truncate(LATE + 2);
        }
        if (t * RATE as f64).round() as i64 % 2 != 0 {
            return;
        }
        for f in 0..FIBERS {
            let past = &self.past[f % WHIPS];
            let start = past[0].0;
            let slack = 1.0 - 0.42 * self.thrown[f % WHIPS].taut.min(1.0);
            let tuft = Self::tuft(f);
            let place = 4.2 * (random(tuft, 2) - 0.5);
            let lean = 0.55 * (2.0 * random(tuft, 3) - 1.0);
            let own = [6, 7, 8].map(|salt| spread * (random(f, salt) - 0.5));
            let long = 1.05 + 1.75 * random(tuft, 1) + 0.40 * (random(f, 1) - 0.5);
            let late = 0.45 + 0.45 * random(tuft, 4) + 0.10 * random(f, 4);
            let phase = f64::from(random(tuft, 10)) * 40.0 + f64::from(random(f, 11)) * 0.35;
            let w = f as f64 * 0.37;
            let curl = [1.6, 1.4].map(|rate| 0.05 * wander(t * rate + w, 1.3 + rate * 2.0));
            let step = long / (NODES - 1) as f32;
            // Where the strand has got to, seen from its point.
            let mut reached = [0.0; 3];
            for n in 0..NODES {
                let out = n as f32 / (NODES - 1) as f32;
                let back = out.powf(0.85) * late * slack * LATE as f32;
                let (whole, part) = (back as usize, back.fract());
                let (p0, r0) = &past[whole];
                let (p1, r1) = &past[whole + 1];
                let mix = |a: V, b: V| add(mul(a, 1.0 - part), mul(b, part));
                if n > 0 {
                    // All leave the point as one bundle that sways like hair under water. The tufts
                    // open up farther out, and waves run outward along them.
                    let open = (out / (0.55 - 0.10 * wide_open)).min(1.0);
                    let open = 0.16 + 0.84 * open * open * (3.0 - 2.0 * open);
                    let open = open * (1.0 + 0.42 * wide_open);
                    let far = f64::from(out);
                    let sway = (0.45 + 0.55 * calm)
                        * wander(t * 1.2 - far * 2.2 + (f % WHIPS) as f64 * 9.1, 5.9);
                    // While they are thrown, the throw is the movement. Waves on top of it would tangle.
                    let wave = (0.30 + 0.65 * calm) * wander(t * 1.7 + phase - far * 4.2, 3.7);
                    // Only the outer end flicks.
                    let end = ((out - 0.5) / 0.5).max(0.0);
                    let end = end * end * (3.0 - 2.0 * end);
                    let flick = self.flicks[f][0] * end;
                    let step = step * (1.0 + 0.6 * self.flicks[f][1] * end).max(0.2);
                    let (s, c) =
                        (place * open + sway + wave * (0.30 + 0.70 * out) + flick).sin_cos();
                    // Strands of a tuft leave together and split up farther out.
                    let aim = unit(add([c, s, lean * open], mul(own, 0.35 + out)));
                    let aim = [0, 1, 2].map(|k| mul(mix(r0[k], r1[k]), aim[k]));
                    let aim = unit(add(add(aim[0], aim[1]), aim[2]));
                    reached = add(reached, mul(aim, step));
                }
                let mut at = add(mix(*p0, *p1), reached);
                at = add(at, mul([curl[0], curl[1], 0.0], out * out * out));
                // The ends have some weight, which rounds off sharp corners in their paths.
                let follow = 2.0 * dt / (2.0 * dt + 0.055 * out);
                let free = &mut self.free[f][n];
                *free = add(*free, mul(add(at, mul(*free, -1.0)), follow));
                at = *free;
                if let Some(walls) = &walls {
                    let (held, press) = walls.hold(at, [start[0], start[1]], 0.16 * random(f, 9));
                    at = held;
                    self.light[f][n] = 1.0 / (1.0 + 3.0 * press);
                }
                self.at[f][n] = at;
            }
        }
    }

    pub fn moment(&self) -> Vec<[f32; 4]> {
        (self.at.iter().enumerate())
            .flat_map(|(f, strand)| {
                // Tufts are a little apart in color, so that they can be told from each other.
                let own = 0.16 * (random(Self::tuft(f), 31) - 0.5);
                // The whips are almost opposite in color.
                let hue = self.hue as f32 + own + 0.42 * (f % WHIPS) as f32;
                (strand.iter().zip(&self.light[f]))
                    .map(move |(p, light)| [p[0], p[1], p[2], packed(hue, *light)])
            })
            .collect()
    }
}

/// People, with a poi in each hand.
const PEOPLE: usize = 3;
pub const POIS: usize = 2 * PEOPLE;
/// For each poi the hand, the ball, and how far the ball has turned.
pub const PARTS: usize = 3;
/// The turn of a ball starts again after this much.
pub const ROUND: f64 = 628.318_530_717_958_6;
/// How far the hand goes around while the poi goes around once. Against it, that makes flowers with three,
/// four and five petals. With it, loops inside a circle, or one large circle.
const MOVES: [f32; 7] = [-0.5, -1.0 / 3.0, -0.25, -1.0 / 3.0, 0.5, -0.5, 1.0];

/// Seconds it takes a pair of poi to turn back.
const TURNING: f32 = 0.44;

/// From 0 to 1 with a soft start and end.
fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Something that a hit starts, which builds up softly and dies away.
#[derive(Clone, Copy, Default)]
struct Swell {
    from: f32,
    mid: f32,
    now: f32,
}

impl Swell {
    fn step(&mut self, hit: Option<f32>, rise: f32, fall: f32, dt: f32) {
        self.from = hit.unwrap_or(0.0).max(self.from * (-dt / fall).exp());
        // Twice, as a push that starts at once leaves a corner in the ribbon.
        self.mid += (self.from - self.mid) * dt * 2.0 / rise;
        self.now += (self.mid - self.now) * dt * 2.0 / rise;
    }
}

/// Poi swung in circles by hands that move in circles themselves. In meters, with the middle of the picture
/// at 0.
pub struct Poi {
    kick: Hits,
    bass: Hits,
    highs: Hits,
    /// How lively the music was lately, the push of a hit, and how far it throws the poi outward.
    lively: Swell,
    push: Swell,
    out: Swell,
    /// How far mids open the flowers.
    open: f32,
    /// How far the hand and the poi have gone around, in radians.
    arm: [f64; POIS],
    cord: [f64; POIS],
    /// Which way the poi of each person go around, where that is heading, and seconds and hits since it
    /// changed.
    way: [f32; PEOPLE],
    turn: [f32; PEOPLE],
    turned: [f32; PEOPLE],
    same: [usize; PEOPLE],
    /// Which of the moves each person makes.
    made: [f32; PEOPLE],
    /// How much each one flashes, and seconds since that began.
    blink: [f32; POIS],
    since: f32,
    at: [(V, V); POIS],
    spin: f64,
    time: f64,
}

impl Poi {
    pub fn new() -> Self {
        Self {
            kick: Hits::default(),
            bass: Hits::default(),
            highs: Hits::default(),
            lively: Swell::default(),
            push: Swell::default(),
            out: Swell::default(),
            open: 0.0,
            arm: [0.0, 3.1, 1.2, 4.4, 2.2, 5.6],
            cord: [0.0, 3.1, 2.0, 5.3, 0.9, 4.1],
            way: [1.0; PEOPLE],
            turn: [1.0; PEOPLE],
            turned: [9.0; PEOPLE],
            same: [0, 3, 6],
            made: [MOVES[0], MOVES[1], MOVES[2]],
            blink: [0.0; POIS],
            since: 0.0,
            at: [([0.0; 3], [0.0; 3]); POIS],
            spin: 0.0,
            time: 0.0,
        }
    }

    pub fn step(&mut self, t: f64, [kick, bass, mids, highs]: [f32; 4]) {
        let dt = 1.0 / RATE as f32;
        self.time = t;
        self.spin = (self.spin + f64::from(dt * TAU * 1.7)) % ROUND;
        // As for the whip, bass notes only count in music that has had no kick for a while.
        let beat = self.kick.hear(kick, 0.22, dt);
        let note = self.bass.hear(bass, 0.22, dt);
        let hit = beat.or(note.filter(|_| self.kick.rested > 1.2));
        self.lively.step(hit, 0.50, 1.8, dt);
        self.push.step(hit, 0.060, 0.20, dt);
        self.out.step(hit, 0.150, 0.26, dt);
        let lively = self.lively.now;
        let slow = if mids > self.open { 0.16 } else { 0.55 };
        self.open += (mids.clamp(0.0, 1.0) - self.open) * dt / slow;
        // Each tick of the highs makes two of the poi flash, of different people.
        self.since += dt;
        for blink in &mut self.blink {
            *blink *= (-dt / 0.15).exp();
        }
        if let Some(hard) = self.highs.hear(highs, 0.09, dt) {
            self.since = 0.0;
            for i in 0..POIS {
                if i % PEOPLE == self.highs.count % PEOPLE {
                    self.blink[i] = 0.6 + hard;
                }
            }
        }
        let mut drawn_in = [0.0; PEOPLE];
        for w in 0..PEOPLE {
            if hit.is_some() {
                // Now and then the poi go around the other way.
                let dice = (self.kick.count + self.bass.count) * PEOPLE + w;
                self.same[w] += 1;
                if self.same[w] > 7 && random(dice, 60) > 0.72 {
                    self.same[w] = 0;
                    self.turn[w] = -self.turn[w];
                    self.turned[w] = 0.0;
                }
            }
            // They swing around in an open curve: while they turn, the cord is drawn in, so that they come
            // back on a smaller circle. On the same one, the ribbon would tie a knot.
            self.turned[w] += dt;
            let around = ease(self.turned[w] / TURNING);
            self.way[w] = self.turn[w] * (2.0 * around - 1.0);
            drawn_in[w] = around * (1.0 - ease((self.turned[w] - TURNING) / 1.6));
            let own = w as f64 * 3.1;
            let move_ = ((t + own) / 7.3).floor().rem_euclid(100_000.0) as usize;
            let next = MOVES[(random(move_ * PEOPLE + w, 61) * MOVES.len() as f32) as usize];
            // The hands follow a turn. Going on the old way would squeeze a circle into a line.
            self.made[w] += (next * self.turn[w] - self.made[w]) * dt / 0.6;
        }
        let fast = TAU * (0.30 + 0.16 * lively + 1.05 * self.push.now);
        for i in 0..POIS {
            let w = i / 2;
            let own = i as f64 * 1.37;
            let body = w as f64;
            let side = [-1.0, 1.0, 0.0][w];
            // The two of one person mirror each other.
            let hand = if i % 2 == 0 { 1.0 } else { -1.0 };
            // Falling is faster than rising.
            let falls = 1.0 - 0.22 * (self.cord[i] as f32).sin() * hand * self.way[w];
            self.cord[i] += f64::from(dt * fast * falls * hand * self.way[w]);
            self.arm[i] += f64::from(dt * fast * hand * self.made[w]);
            let middle = [
                side * (1.32 + 0.10 * lively) + 0.38 * wander(t * 0.42, 5.3 + body),
                0.16 * wander(t * 0.5, 3.3 + body),
                // The one in the middle stands farther back.
                0.40 * wander(t * 0.36, 8.1 + body) - 1.7 * (1.0 - side.abs()),
            ];
            let reach = 0.34 + 0.03 * lively + 0.24 * self.open + 0.08 * wander(t * 0.7, 1.9 + own);
            let cord = 0.62 + 0.04 * lively + 0.20 * self.out.now - 0.30 * drawn_in[w];
            let (ps, pc) = (self.arm[i] as f32).sin_cos();
            let (cs, cc) = (self.cord[i] as f32).sin_cos();
            // The plane they spin in turns with the body.
            let yaw = 0.48 * wander(t * 0.55, 4.4 + 2.0 * body) + 0.18 * wander(t * 0.8, 6.2 + own);
            let (ys, yc) = yaw.sin_cos();
            let lay = |x: f32, y: f32| [x * yc, y, x * ys];
            let held = add(middle, lay(reach * pc, reach * ps));
            self.at[i] = (held, add(held, lay(cord * cc, cord * cs)));
        }
    }

    /// How bright each one is. A flash leaves gaps in the ribbon, and what is left between them is brighter.
    fn light(&self, i: usize) -> f32 {
        let much = (1.5 * self.blink[i]).min(1.0) * (4.0 * self.blink[i]).min(1.0);
        let on = 0.5 + 0.5 * (TAU * 24.0 * self.since).cos();
        let on = (3.0 * on - 1.0).clamp(0.0, 1.0);
        // The one farther back is dimmer, so that the middle stays clear.
        let near = if i / 2 == PEOPLE - 1 { 0.5 } else { 1.0 };
        near * (0.72 * (1.0 - much) + much * on)
    }

    /// Each poi keeps to a part of the colors, and wanders through all of them slowly.
    fn hue(&self, i: usize) -> f32 {
        let t = self.time;
        let base = [0.52, 0.86, 0.02, 0.30, 0.68, 0.14][i] + (0.018 * t).fract() as f32;
        base + 0.17 * (t * 4.1 + i as f64 * 1.9).sin() as f32
    }

    pub fn moment(&self) -> Vec<[f32; 4]> {
        (0..POIS)
            .flat_map(|i| {
                let (hand, ball) = self.at[i];
                let light = packed(self.hue(i), self.light(i));
                let way = if i % 2 == 0 { 1.0 } else { -1.0 };
                [
                    [hand[0], hand[1], hand[2], light],
                    [ball[0], ball[1], ball[2], light],
                    [self.spin as f32, way, 0.0, 0.0],
                ]
            })
            .collect()
    }
}
