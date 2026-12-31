//! How the strands of Whip Dance move. Two whips of light hang in the dark, each a bundle of strands that starts
//! in one point, inside a box that holds them. No drawing here: it only says where every strand is at each step
//! of the clock.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use crate::hits::{Ear, Hits};
use crate::poi::{
    BETWEEN_HITS, BETWEEN_TICKS, RATE, STEP, V, add, ease, mix, packed, random, wander,
};

const WHIPS: usize = 2;
/// Strands of both whips together, with Complexity at the left, in the middle and at the right.
const STRANDS: [f32; 3] = [16.0, 176.0, MOST as f32];
/// The most strands there can be. With the longest trails, that still draws 60 pictures a second in 4K.
pub const MOST: usize = 320;
/// Places that are stored along each strand.
pub const NODES: usize = 16;
/// The strands are worked out every so many steps.
pub const EVERY: i64 = 2;
/// How much moves without music.
const BASE: f32 = 0.30;
/// How hard highs flick the end of a strand, in radians a second.
const FLICK: f32 = 62.0;
/// Steps that a strand can be late.
const LATE: usize = 150;
/// How far away the camera is, the same as in the shader.
const AWAY: f32 = 4.3;

fn mul(a: V, k: f32) -> V {
    a.map(|v| v * k)
}

fn unit(a: V) -> V {
    let long = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
    mul(a, 1.0 / long.max(1e-6))
}

/// Turns `v` around the axis `k` (1 long).
fn turned(v: V, k: V, angle: f32) -> V {
    let (s, c) = angle.sin_cos();
    let cross = [
        k[1] * v[2] - k[2] * v[1],
        k[2] * v[0] - k[0] * v[2],
        k[0] * v[1] - k[1] * v[0],
    ];
    let along = (k[0] * v[0] + k[1] * v[1] + k[2] * v[2]) * (1.0 - c);
    std::array::from_fn(|i| v[i] * c + cross[i] * s + k[i] * along)
}

/// What the box is, in the order of `WHIP_BOXES` in `ui_config.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxKind {
    /// It stays at the edges of the picture.
    Edges,
    /// It drifts, turns, and gets smaller and larger.
    Moving,
    None,
}

impl BoxKind {
    pub fn from_setting(value: f32) -> Self {
        match value.round() as i32 {
            ..=0 => Self::Edges,
            1 => Self::Moving,
            _ => Self::None,
        }
    }
}

/// What the faders ask for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wanted {
    /// A strand fades in between two whole numbers.
    pub strands: f32,
    pub kind: BoxKind,
    /// 0 to 1, where 1 is as large as the picture.
    pub size: f32,
}

/// How many strands there are, from the fader (0 to 100).
pub fn strands(setting: f32) -> f32 {
    let at = (setting * 0.02).clamp(0.0, 2.0);
    let [few, middle, most] = STRANDS;
    if at < 1.0 {
        few * (middle / few).powf(at)
    } else {
        middle * (most / middle).powf(at - 1.0)
    }
}

/// The box that holds the strands, as it is seen in the picture. Half its size is `half`, in meters.
#[derive(Debug, Clone, Copy)]
struct Walls {
    middle: [f32; 2],
    half: [f32; 2],
    tilt: f32,
}

impl Walls {
    /// A little inside a 16:9 picture.
    const REST: [f32; 2] = [2.42, 1.34];

    /// Where a strand ends up that wants to be at `at`. It lies flat against a wall and slides along it.
    /// Also how hard it presses, in meters. `inset` is how far from the wall it stays, so that strands lie
    /// side by side.
    fn hold(&self, at: V, start: V, inset: f32) -> (V, f32) {
        // Worked out as the camera sees it, so that the walls are straight in the picture.
        let near = AWAY / (AWAY - at[2]);
        let (s, c) = self.tilt.sin_cos();
        let inside = |x: f32, y: f32| {
            let (x, y) = (x - self.middle[0], y - self.middle[1]);
            [x * c + y * s, y * c - x * s]
        };
        let q = inside(at[0] * near, at[1] * near);
        let from = inside(start[0], start[1]);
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

/// The box as it glides from one setting to the next. A mover can change its size from frame to frame.
#[derive(Debug, Clone, Copy)]
struct Cage {
    size: f32,
    moves: f32,
    open: f32,
}

impl Cage {
    fn aim(wanted: Wanted) -> [f32; 3] {
        [
            wanted.size,
            f32::from(wanted.kind == BoxKind::Moving),
            f32::from(wanted.kind == BoxKind::None),
        ]
    }

    fn step(&mut self, wanted: Wanted) {
        let [size, moves, open] = Self::aim(wanted);
        self.size += (size - self.size) * STEP / 0.07;
        self.moves += (moves - self.moves) * STEP / 0.6;
        self.open += (open - self.open) * STEP / 0.4;
    }

    /// Where the whips have room, and what holds their strands.
    fn walls(&self, t: f64) -> (Walls, Walls) {
        // A new picture, also the small one of a look, starts with the box near the middle. Otherwise a
        // small box can be outside of what a mirror shows.
        let t = t + 9.0;
        let moving = [
            1.95 + 0.70 * wander(t * 0.62, 3.3),
            1.14 + 0.32 * wander(t * 0.74, 7.1),
        ];
        let drift = [0.75 * wander(t * 0.55, 1.9), 0.28 * wander(t * 0.68, 5.7)];
        let small = mix(0.28, 1.0, self.size);
        let still = 1.0 - self.open;
        let half = std::array::from_fn(|k| {
            let half = mix(Walls::REST[k], moving[k], self.moves) * small;
            mix(half, Walls::REST[k], self.open)
        });
        let room = Walls {
            middle: drift.map(|v| v * self.moves * still),
            half,
            tilt: 0.42 * wander(t * 0.47, 8.8) * self.moves * still,
        };
        // Without a box its walls are far outside the picture.
        let holds = Walls {
            half: half.map(|v| v * (1.0 + 4.0 * self.open)),
            ..room
        };
        (room, holds)
    }
}

/// What a hit does to one whip: a crack around its point, and a lunge of the point itself.
#[derive(Debug, Clone, Copy)]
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
    fn hit(&mut self, hard: f32, dice: usize) {
        // Mostly on in the same way, in one large sweep. Turning back each time would tangle the strands.
        self.same += 1;
        if self.same > 5 && random(dice, 40) > 0.70 {
            self.same = 0;
            self.way = -self.way;
        }
        self.push = 13.0 * hard * self.way;
        self.pull = 1.25 * hard;
        let (s, c) = (TAU * random(dice, 41)).sin_cos();
        self.speed[0] += 1.9 * hard * c;
        self.speed[1] += 1.2 * hard * s;
    }

    fn step(&mut self) {
        self.push *= (-STEP / 0.17).exp();
        // Going slack faster than this would run the strands backward, which makes kinks.
        self.pull *= (-STEP / 0.25).exp();
        self.taut += (self.pull - self.taut) * STEP / 0.04;
        // It takes a moment to get going, so that nothing jumps.
        self.spin += (self.push - self.spin) * STEP / 0.035;
        for k in 0..2 {
            self.speed[k] -= (25.0 * self.off[k] + 10.0 * self.speed[k]) * STEP;
            self.off[k] += self.speed[k] * STEP;
        }
    }
}

/// How an end is flicked: how far it is bent, in radians, how much longer it is, and the push behind that,
/// which itself builds up softly.
#[derive(Debug, Clone, Copy, Default)]
struct Flick {
    bend: f32,
    longer: f32,
    push: f32,
    kick: f32,
}

impl Flick {
    fn step(&mut self) {
        self.kick -= self.kick * STEP / 0.05;
        self.push += (self.kick - self.push) * STEP / 0.03;
        let (b, l) = (self.bend, self.longer);
        self.bend += (self.push - 9.0 * b - 15.0 * l) * STEP;
        self.longer += (15.0 * b - 9.0 * l) * STEP;
    }
}

#[derive(Debug, Clone)]
struct Strand {
    // What makes it different from the others. This never changes.
    /// Strands of a tuft move together.
    tuft: usize,
    /// Which way it leaves the point, to the side and toward the camera.
    place: f32,
    lean: f32,
    own: V,
    long: f32,
    late: f32,
    phase: f64,
    inset: f32,
    hue: f32,

    /// How much of it is there, 0 to 1.
    there: f32,
    flick: Flick,
    /// Where it would be without walls, and where it is.
    free: [V; NODES],
    at: [V; NODES],
    /// How bright each place is, 0 to 1. Less where many strands press against a wall.
    light: [f32; NODES],
}

impl Strand {
    fn new(f: usize) -> Self {
        let tuft = if random(f, 5) > 0.95 {
            1000 + f
        } else {
            f % WHIPS * 13 + f / WHIPS * 7 % 13
        };
        Self {
            tuft,
            place: 4.2 * (random(tuft, 2) - 0.5),
            lean: 0.55 * (2.0 * random(tuft, 3) - 1.0),
            own: [6, 7, 8].map(|salt| random(f, salt) - 0.5),
            long: 1.05 + 1.75 * random(tuft, 1) + 0.40 * (random(f, 1) - 0.5),
            late: 0.45 + 0.45 * random(tuft, 4) + 0.10 * random(f, 4),
            phase: f64::from(random(tuft, 10)) * 40.0 + f64::from(random(f, 11)) * 0.35,
            inset: 0.16 * random(f, 9),
            // Tufts are a little apart in color, so that they can be told from each other. The whips are
            // almost opposite.
            hue: 0.16 * (random(tuft, 31) - 0.5) + 0.42 * (f % WHIPS) as f32,
            there: 0.0,
            flick: Flick::default(),
            free: [[0.0; 3]; NODES],
            at: [[0.0; 3]; NODES],
            light: [0.0; NODES],
        }
    }
}

/// The point of a whip and how it is turned.
type Pose = (V, [V; 3]);

/// Strands of light that start in one point for each whip. The point drifts and turns. The farther out on a
/// strand, the later it follows, and waves run outward along it, so it bends everywhere and never sticks out
/// like a spoke. In meters, with the middle of the picture at 0.
#[derive(Debug, Clone)]
pub struct Whip {
    /// Steps so far.
    pub step: i64,
    heard: Hits,
    highs: Ear,
    /// Seconds of the room since the last hit and the last tick of the highs, and how many there were.
    rested: [f32; 2],
    hits: usize,
    ticks: usize,
    /// The newest first.
    past: [VecDeque<Pose>; WHIPS],
    strands: Vec<Strand>,
    /// How many strands there are, following the fader.
    count: f32,
    cage: Cage,
    hue: f64,
    /// How far mids have opened the bundles, 0 to 1.
    open: f32,
    /// How much hits have thrown the whips around lately, 0 to 1. `stir` is where that is heading.
    pub busy: f32,
    stir: f32,
    thrown: [Thrown; WHIPS],
}

impl Whip {
    /// `step` is where the clock starts, so that it can settle before 0.
    pub fn new(step: i64, wanted: Wanted) -> Self {
        let [size, moves, open] = Cage::aim(wanted);
        Self {
            step,
            heard: Hits::new(),
            highs: Ear::new(),
            rested: [9.0; 2],
            hits: 0,
            ticks: 0,
            // The second one starts upside down, so that together they reach everywhere.
            past: [1.0, -1.0].map(|side| {
                let turned = [[side, 0.0, 0.0], [0.0, side, 0.0], [0.0, 0.0, 1.0]];
                VecDeque::from(vec![([0.0; 3], turned); LATE + 2])
            }),
            strands: (0..MOST).map(Strand::new).collect(),
            count: wanted.strands,
            cage: Cage { size, moves, open },
            hue: 0.0,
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

    /// How bright each strand is drawn. Many of them would add up to white, and a few would be lost.
    pub fn gain(&self) -> f32 {
        (STRANDS[1] / self.count).powf(0.6).min(2.2)
    }

    /// One step. `music` is the kick, bass, mids and highs. `pace`: seconds of the pattern in each second of
    /// the room. The strands are only worked out if `draws`, as that takes most of the time.
    pub fn advance(&mut self, wanted: Wanted, music: [f32; 4], pace: f32, draws: bool) {
        self.step += 1;
        let t = self.step as f64 / f64::from(RATE);
        let room = STEP / pace.max(1.0);
        let [kick, bass, mids, highs] = music.map(|band| band.clamp(0.0, 1.0));

        let hit = self.hit(kick, bass, room);
        self.flick(highs, room);
        self.stir = hit.unwrap_or(0.0).max(self.stir * (-STEP / 1.6).exp());
        self.busy += (self.stir - self.busy) * STEP / 0.30;
        // Bundles open like a hand while a chord sounds, and close slower.
        let slow = if mids > self.open { 0.14 } else { 0.38 };
        self.open += (mids - self.open) * STEP / slow;
        for (w, thrown) in self.thrown.iter_mut().enumerate() {
            if let Some(hard) = hit {
                thrown.hit(hard, self.hits * WHIPS + w);
            }
            thrown.step();
        }
        self.hue = (self.hue + f64::from(STEP * (0.10 + 0.26 * BASE))).fract();
        self.count += (wanted.strands - self.count) * STEP / 0.35;
        self.cage.step(wanted);
        let (room, holds) = self.cage.walls(t);
        self.swing(t, &room);

        if self.step % EVERY != 0 || !draws {
            return;
        }
        let comes = EVERY as f32 * STEP / 0.35;
        for (f, strand) in self.strands.iter_mut().enumerate() {
            let there = (wanted.strands - f as f32).clamp(0.0, 1.0);
            strand.there += (there - strand.there) * comes;
            if there == 0.0 && strand.there < 0.002 {
                strand.there = 0.0;
            }
        }
        self.bend(t, &holds);
    }

    /// Moves and turns the points of the whips.
    fn swing(&mut self, t: f64, room: &Walls) {
        let calm = 1.0 - self.busy;
        let wide = 0.45 + 0.55 * BASE;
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
            let mut angle =
                STEP * (TAU * (0.06 + 0.66 * BASE) * way * (0.35 + 0.65 * calm) + thrown.spin);
            // The second one slowly turns away from the first, so that no side stays empty when it is quiet.
            if w > 0 {
                let heading = past[0].1[0];
                let away = heading[1] * first[0] - heading[0] * first[1];
                angle += 0.8 * STEP * away * calm;
            }
            let pose = past[0].1.map(|v| unit(turned(v, axis, angle)));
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
            past.push_front((point, pose));
            past.truncate(LATE + 2);
        }
    }

    /// Works out where every strand is.
    fn bend(&mut self, t: f64, holds: &Walls) {
        let calm = 1.0 - self.busy;
        let wide_open = self.open;
        // Strands of a tuft stand this far apart.
        let spread = 0.10 + 0.42 * wide_open;
        let out: [f32; NODES] = std::array::from_fn(|n| n as f32 / (NODES - 1) as f32);
        let behind = out.map(|out| out.powf(0.85) * LATE as f32);
        // All leave the point as one bundle that sways like hair under water. The tufts open up farther out.
        let opens = out.map(|out| {
            let open = ease(out / (0.55 - 0.10 * wide_open));
            (0.16 + 0.84 * open) * (1.0 + 0.42 * wide_open)
        });
        let sways: [[f32; NODES]; WHIPS] = std::array::from_fn(|w| {
            out.map(|out| {
                let at = t * 1.2 - f64::from(out) * 2.2 + w as f64 * 9.1;
                (0.45 + 0.55 * calm) * wander(at, 5.9)
            })
        });
        // Only the outer end flicks.
        let ends = out.map(|out| ease((out - 0.5) / 0.5));

        for (f, strand) in self.strands.iter_mut().enumerate() {
            if strand.there == 0.0 {
                // It comes back where it belongs, and not where it was.
                strand.light = [0.0; NODES];
                continue;
            }
            let is_new = strand.light[0] == 0.0;
            let past = &self.past[f % WHIPS];
            let start = past[0].0;
            let slack = 1.0 - 0.42 * self.thrown[f % WHIPS].taut.min(1.0);
            let own = mul(strand.own, spread);
            let w = f as f64 * 0.37;
            let curl = [1.6, 1.4].map(|rate| 0.05 * wander(t * rate + w, 1.3 + rate * 2.0));
            let step = strand.long / (NODES - 1) as f32;
            // Where the strand has got to, seen from its point.
            let mut reached = [0.0; 3];
            for n in 0..NODES {
                let out = out[n];
                let back = behind[n] * strand.late * slack;
                let (whole, part) = (back as usize, back.fract());
                let (p0, r0) = &past[whole];
                let (p1, r1) = &past[whole + 1];
                let between = |a: V, b: V| -> V { std::array::from_fn(|k| mix(a[k], b[k], part)) };
                if n > 0 {
                    // Waves run outward along it. While the whips are thrown, the throw is the movement, and
                    // waves on top of it would tangle.
                    let at = t * 1.7 + strand.phase - f64::from(out) * 4.2;
                    let wave = (0.30 + 0.65 * calm) * wander(at, 3.7) * (0.30 + 0.70 * out);
                    let flick = strand.flick.bend * ends[n];
                    let step = step * (1.0 + 0.6 * strand.flick.longer * ends[n]).max(0.2);
                    let angle = strand.place * opens[n] + sways[f % WHIPS][n] + wave + flick;
                    let (s, c) = angle.sin_cos();
                    // Strands of a tuft leave together and split up farther out.
                    let aim = unit(add([c, s, strand.lean * opens[n]], mul(own, 0.35 + out)));
                    let [x, y, z]: [V; 3] =
                        std::array::from_fn(|k| mul(between(r0[k], r1[k]), aim[k]));
                    reached = add(reached, mul(unit(add(add(x, y), z)), step));
                }
                let bent = out * out * out;
                let at = add(between(*p0, *p1), reached);
                let at = add(at, [curl[0] * bent, curl[1] * bent, 0.0]);
                // The ends have some weight, which rounds off sharp corners in their paths.
                let secs = EVERY as f32 * STEP;
                let follow = if is_new {
                    1.0
                } else {
                    secs / (secs + 0.055 * out)
                };
                let free = &mut strand.free[n];
                *free = std::array::from_fn(|k| mix(free[k], at[k], follow));
                let (held, press) = holds.hold(*free, start, strand.inset);
                strand.at[n] = held;
                strand.light[n] = 1.0 / (1.0 + 3.0 * press);
            }
        }
    }

    /// How hard the music hits at this step, if it does.
    fn hit(&mut self, kick: f32, bass: f32, room: f32) -> Option<f32> {
        self.rested[0] += room;
        let hit = self.heard.hear(kick, bass, room)?;
        // One that comes too early is left out. It must not throw late, off the beat.
        if self.rested[0] < BETWEEN_HITS {
            return None;
        }
        self.rested[0] = 0.0;
        self.hits += 1;
        Some(hit.hard)
    }

    /// Highs flick the ends of whole tufts, others each time. An end that goes out and back on one line leaves
    /// a sharp point, so it goes around in a loop, and starts softly.
    fn flick(&mut self, highs: f32, room: f32) {
        self.rested[1] += room;
        let tick = (self.highs.hear(highs, room)).filter(|_| self.rested[1] >= BETWEEN_TICKS);
        if tick.is_some() {
            self.rested[1] = 0.0;
            self.ticks += 1;
        }
        for (f, strand) in self.strands.iter_mut().enumerate() {
            if let Some(hard) = tick {
                let dice = self.ticks * 2000 + strand.tuft;
                if random(dice, 50) < 0.27 {
                    let side = if random(dice, 51) < 0.5 { -1.0 } else { 1.0 };
                    let own = 0.75 + 0.5 * random(dice, 52) + 0.25 * random(f, 53);
                    // Stronger while the whips are thrown, or it would not be seen.
                    strand.flick.kick += FLICK * (1.0 + 0.6 * self.busy) * hard * side * own;
                }
            }
            strand.flick.step();
        }
    }

    /// Which strands are there, even a little.
    pub fn there(&self) -> impl Iterator<Item = bool> + '_ {
        self.strands.iter().map(|strand| strand.there > 0.0)
    }

    /// Adds where every strand is now to `out`, with a hue and a brightness packed in the last number.
    pub fn moment(&self, out: &mut Vec<[f32; 4]>) {
        for strand in &self.strands {
            let hue = self.hue as f32 + strand.hue;
            for ([x, y, z], light) in strand.at.iter().zip(&strand.light) {
                out.push([*x, *y, *z, packed(hue, light * strand.there)]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDDLE: Wanted = Wanted {
        strands: 176.0,
        kind: BoxKind::Edges,
        size: 1.0,
    };

    fn play(wanted: Wanted, secs: f32, music: impl Fn(f32) -> [f32; 4]) -> Whip {
        let mut whip = Whip::new(0, wanted);
        for i in 1..=(secs * RATE as f32) as u32 {
            whip.advance(wanted, music(i as f32 * STEP), 1.0, true);
        }
        whip
    }

    /// How far to the side strands reach, as the camera sees them.
    fn reach(whip: &Whip) -> f32 {
        (whip.strands.iter().filter(|strand| strand.there > 0.0))
            .flat_map(|strand| strand.at)
            .map(|[x, _, z]| (x * AWAY / (AWAY - z)).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn complexity_brings_strands_and_they_come_and_go_softly() {
        assert_eq!(strands(50.0).round(), 176.0);
        assert_eq!(strands(100.0).round(), MOST as f32);
        let few = Wanted {
            strands: strands(0.0),
            ..MIDDLE
        };
        let mut whip = play(MIDDLE, 2.0, |_| [0.0; 4]);
        assert_eq!(whip.there().filter(|there| *there).count(), 176);
        // The first moment of a new strand is dark, or a line would lead to it from nowhere.
        let many = Wanted {
            strands: 300.0,
            ..MIDDLE
        };
        for _ in 0..EVERY {
            whip.advance(many, [0.0; 4], 1.0, true);
        }
        let mut moment = Vec::new();
        whip.moment(&mut moment);
        assert!(moment[250 * NODES + 5][3] < 8.0);
        for _ in 0..4 * RATE {
            whip.advance(few, [0.0; 4], 1.0, true);
        }
        assert_eq!(whip.there().filter(|there| *there).count(), 16);
    }

    #[test]
    fn the_box_holds_the_strands_also_when_hits_throw_them() {
        let song = |t: f32| [(-(t * 2.0).fract() * 4.5).exp(); 4];
        let with = |kind, size| {
            reach(&play(
                Wanted {
                    kind,
                    size,
                    ..MIDDLE
                },
                6.0,
                song,
            ))
        };
        let edges = with(BoxKind::Edges, 1.0);
        assert!(edges < Walls::REST[0] + 0.15, "{edges}");
        let small = with(BoxKind::Edges, 0.0);
        assert!(small < 0.28 * Walls::REST[0] + 0.15, "{small}");
        // Without a box they leave the picture, and its size does nothing.
        let none = with(BoxKind::None, 1.0);
        assert!(none > edges + 0.2, "{none}");
        assert!((with(BoxKind::None, 0.0) - none).abs() < 0.05);
    }

    #[test]
    fn a_kick_throws_once_and_bass_notes_after_it_do_not() {
        let kicks = |t: f32| {
            let note = |at: f32| (-(t * 2.0 + at).fract() * 4.5).exp();
            [note(0.0), note(0.0).max(note(0.3)), 0.0, 0.0]
        };
        let hits = play(MIDDLE, 20.0, kicks).hits;
        assert!(hits.abs_diff(40) <= 1, "{hits}");
    }
}
