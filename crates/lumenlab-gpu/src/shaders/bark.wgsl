// Under the Bark. Pale threads branch through dead wood. Banded fans open at the roots of the threads, and
// where threads of two clusters meet. After a while a cluster dries and crumbles, the wood rests, and it
// comes back in another shape.
//
// The wood, for each cell:
//   x: below 0 it rests. 0 to 1 a thread is on its way. From 1 on it is here: 1 + the age of its
//      cluster. All threads of a cluster share this clock, or scraps would start each other forever
//   y: which neighbor feeds it, 1 to 8, or 0 for a root. Plus 16 times the number of its cluster
//   z: how much flows through it, counted in cells that it feeds. For a root, how far its fans have grown
//   w: how much threads of two clusters meet here
// The troops, for each place of a small group of fans:
//   x: the cell it stands on, y: its age, or below 0 while it rests, z: how often it came back,
//   w: how much of it has crumbled, 0 to 1
//
// The pictures are kept and stepped in `bark.rs`.
struct Uniforms {
    // Complexity and Ruffles, 0 to 2. At 1 it is as approved.
    settings: vec2<f32>,
    // How far the picture is on its way to the next step, 0 to 1.
    ahead: f32,
    gen_time: f32,
    // Kick, bass, mids and highs, 0 to 1.
    music: vec4<f32>,
    resolution: vec2<f32>,
    step: f32,
    unused: f32,
    // The bass of the last second, newest first, one value for each step.
    bass: array<vec4<f32>, 16>,
    // The same for the mids, for a little more than three seconds.
    mids: array<vec4<f32>, 48>,
    // And for the highs, for half a second.
    highs: array<vec4<f32>, 8>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var stored: texture_2d<f32>;
@group(0) @binding(2) var troops: texture_2d<f32>;
@group(0) @binding(3) var random_strip: texture_2d<f32>;
// x: how far it is from each cell to its root along the threads, in cells. y: how fresh a side shoot is here.
@group(0) @binding(4) var reach_map: texture_2d<f32>;
@group(1) @binding(0) var thread_map: texture_2d<f32>;
@group(1) @binding(1) var eaten_map: texture_2d<f32>;
@group(1) @binding(2) var soft: sampler;
// The bare wood, and how its eaten parts are frayed. They never change, so they are drawn once.
@group(1) @binding(3) var wood_map: texture_2d<f32>;
@group(1) @binding(4) var fray_map: texture_2d<f32>;

const PI: f32 = 3.14159265359;
const CLUSTER: f32 = 0.43;
const CLUSTERS: vec2<i32> = vec2<i32>(7, 5);
const FIRST_CLUSTER: vec2<i32> = vec2<i32>(-2, -1);
const FANS: i32 = 9;
const BUTTON: f32 = 0.105;
const TROOPS: vec2<i32> = vec2<i32>(20, 12);
const FIRST_TROOP: vec2<i32> = vec2<i32>(-5, -1);
/// Seconds that a dry fan takes to crumble.
const CRUMBLE: f32 = 9.0;

fn pixel_size() -> f32 { return 1.0 / u.resolution.y; }

@vertex
fn vs_all(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

/// From a place, where the picture is 1 high and up is positive, to the screen.
fn on_screen(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>((p - 0.5) * 2.0 * vec2<f32>(u.resolution.y / u.resolution.x, 1.0), 0.0, 1.0);
}

fn corner(i: u32) -> vec2<f32> {
    let n = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u)[i];
    return vec2<f32>(f32(n & 1u), f32(n >> 1u)) * 2.0 - 1.0;
}

fn at(cell: vec2<i32>) -> vec4<f32> {
    return textureLoad(stored, clamp(cell, vec2<i32>(0), vec2<i32>(textureDimensions(stored)) - 1), 0);
}

fn reach_at(cell: vec2<i32>) -> f32 {
    return textureLoad(reach_map, clamp(cell, vec2<i32>(0), vec2<i32>(textureDimensions(reach_map)) - 1), 0).x;
}

fn shoot_at(cell: vec2<i32>) -> f32 { return textureLoad(reach_map, cell, 0).y; }

fn cells() -> vec2<f32> { return vec2<f32>(textureDimensions(stored)); }

/// Where a place is in the wood, in cells, and back.
fn cell_at(p: vec2<f32>) -> vec2<f32> { return (p - 0.5) * vec2<f32>(1.0, -1.0) * cells().y + 0.5 * cells(); }
fn place_at(cell: vec2<f32>) -> vec2<f32> { return (cell - 0.5 * cells()) * vec2<f32>(1.0, -1.0) / cells().y + 0.5; }

fn way(stored_code: f32) -> vec2<i32> {
    let code = stored_code % 16.0;
    // Around the clock, without a switch: DirectX gives up on loops with one inside.
    let turn = (code - 1.0) * 0.25 * PI;
    return vec2<i32>(round(vec2<f32>(cos(turn), sin(turn)))) * i32(step(0.5, code));
}
fn is_fed(code: f32) -> bool { return code % 16.0 > 0.5; }
fn owner(code: f32) -> f32 { return floor(code / 16.0); }

/// How old a cluster and its threads get, in seconds of quiet growth.
fn life(owner_number: f32) -> f32 { return 34.0 + 34.0 * cell_random(vec2<i32>(i32(owner_number), 7), 16).x; }

/// When the threads at a cell dry up. Not everywhere at once.
fn end_of(cell: vec2<i32>, owner_number: f32) -> f32 {
    return life(owner_number) + 5.0 * grain_noise(vec2<f32>(cell) * 0.045, 19);
}

/// For how long a cluster sends out threads. Some stay small, so that bare wood is left.
fn search(owner_number: f32) -> f32 {
    return (6.0 + 11.0 * cell_random(vec2<i32>(i32(owner_number), 8), 16).x) * by_complexity(0.45, 1.0, 1.7);
}

/// A value for Complexity at 0, 50 and 100.
fn by_complexity(low: f32, middle: f32, high: f32) -> f32 {
    let c = u.settings.x;
    return mix(mix(low, middle, min(c, 1.0)), high, max(c - 1.0, 0.0));
}

/// How long the wood rests before threads come back.
fn rests() -> f32 { return by_complexity(3.0, 1.0, 0.25); }

/// Everything lives a little faster with the bass.
fn pace() -> f32 { return 0.75 + 0.35 * u.music.y; }

/// How fast the rims move out. Nearly all of it happens on the beat.
fn surge() -> f32 { return 0.55 + 3.4 * u.music.y * u.music.y; }

/// The bass some seconds ago, 0 to 1.
fn bass_before(seconds: f32) -> f32 {
    let x = clamp(seconds * 60.0 + 1.0 - u.ahead, 0.0, 62.0);
    let i = i32(x);
    return mix(u.bass[i / 4][i % 4], u.bass[(i + 1) / 4][(i + 1) % 4], fract(x));
}

/// Cells that food travels in a second.
const FOOD_SPEED: f32 = 115.0;

/// How much food is in a thread, so far from its root. Mids send it out, and it keeps its shape on the
/// way. A long note gives a row of lumps.
fn food_at(reach: f32, owner_number: f32) -> f32 {
    let x = clamp(reach / FOOD_SPEED * 60.0 + 1.0 - u.ahead, 0.0, 190.0);
    let i = i32(x);
    let sent = mix(u.mids[i / 4][i % 4], u.mids[(i + 1) / 4][(i + 1) % 4], fract(x));
    let lumps = strip((reach - u.gen_time * FOOD_SPEED) / 11.0, i32(owner_number) & 1023);
    return smoothstep(0.06, 0.9, sent) * mix(0.25, 1.0, smoothstep(-0.35, 0.3, lumps));
}

/// The highs some seconds ago, 0 to 1.
fn highs_before(seconds: f32) -> f32 {
    let x = clamp(seconds * 60.0 + 1.0 - u.ahead, 0.0, 30.0);
    let i = i32(x);
    return mix(u.highs[i / 4][i % 4], u.highs[(i + 1) / 4][(i + 1) % 4], fract(x));
}

/// Seconds that a spark or a glint lasts.
const SPARK: f32 = 0.42;

/// How bright a spark of this age is. It was as strong as the highs when it began.
fn spark_now(age: f32) -> f32 {
    let left = 1.0 - age / SPARK;
    return smoothstep(0.10, 0.55, highs_before(age)) * left * sqrt(left) * smoothstep(0.0, 0.03, age);
}

// ---- Clusters ----

struct Cluster { middle: vec2<f32>, size: f32, faces: f32 };

fn cluster(id: vec2<i32>) -> Cluster {
    let a = cell_random(id, 11);
    let b = cell_random(id, 12);
    var c: Cluster;
    c.middle = (vec2<f32>(id) + 0.5 + 0.62 * (a - 0.5)) * CLUSTER;
    // Few large ones, many small ones.
    c.size = mix(0.075, 0.25, b.x * b.x);
    c.faces = -0.5 * PI + (b.y - 0.5) * 2.4;
    return c;
}

/// x: 1 if this cell is the root of a cluster, y: the number of that cluster, z: a random value of it.
fn root_here(cell: vec2<i32>) -> vec3<f32> {
    let id = vec2<i32>(floor(place_at(vec2<f32>(cell) + 0.5) / CLUSTER));
    var found = vec3<f32>(0.0);
    for (var n = 0; n < 9; n++) {
        let other = id + vec2<i32>(n % 3, n / 3) - 1;
        if (all(vec2<i32>(floor(cell_at(cluster(other).middle))) == cell)) {
            found = vec3<f32>(1.0, f32(cell_bits(other, 15) & 4095u), cell_random(other, 13).x);
        }
    }
    return found;
}

// ---- The threads grow ----

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> Grown {
    let root = root_here(vec2<i32>(pixel.xy));
    // They wake one after the other, so that some are old when others start.
    return Grown(vec4<f32>(-62.0 * root.z * root.x, 16.0 * root.y, 0.0, 0.0), vec2<f32>(0.0));
}

struct Grown {
    @location(0) wood: vec4<f32>,
    @location(1) reach: vec2<f32>,
};

@fragment
fn fs_grow(@builtin(position) pixel: vec4<f32>) -> Grown {
    let cell = vec2<i32>(pixel.xy);
    let now = grow(cell);
    var reach = 0.0;
    if (is_fed(now.y)) {
        let o = way(now.y);
        // It is measured once, when the thread arrives.
        reach = select(reach_at(cell), reach_at(cell + o) + length(vec2<f32>(o)), at(cell).x < 1.0 && now.x >= 1.0);
    }
    return Grown(now, vec2<f32>(reach, shoot(cell, reach)));
}

/// Food makes side branches shoot out. A shoot starts where a thin thread leaves a cord, runs outward and
/// forks with the threads, and thins out again in a few seconds.
fn shoot(cell: vec2<i32>, reach: f32) -> f32 {
    let me = at(cell);
    if (me.x < 1.0 || !is_fed(me.y)) { return 0.0; }
    let was = shoot_at(cell) * (1.0 - 1.0 * u.step);
    let parent = cell + way(me.y);
    let cord = at(parent);
    var aim = 0.0;
    if (is_fed(cord.y)) {
        if (me.z > 0.28 * cord.z && shoot_at(parent) > 0.12) { aim = 0.985 * shoot_at(parent); }
        let leaves = me.z > 9.0 && me.z < 160.0 && cord.z > 1.9 * me.z;
        let chosen = cell_random(cell, 90 + (i32(floor(u.gen_time * 2.0)) & 1023)).x < 0.22;
        if (leaves && chosen && food_at(reach, owner(me.y)) > 0.4) { aim = 1.0; }
    }
    return max(was, min(aim, was + 7.0 * u.step));
}

fn grow(cell: vec2<i32>) -> vec4<f32> {
    var was = at(cell);
    let size = vec2<i32>(textureDimensions(stored));
    let root = root_here(cell);

    if (was.x < 1.0) {
        was.w -= was.w * 0.25 * u.step;
        was.z = 0.0;
        if (was.x < 0.0) {
            was.x = min(was.x + u.step * pace(), 0.0);
            return was;
        }
        if (root.x > 0.5) {
            was.x = min(was.x + u.step * pace() / (0.5 + 3.0 * root.z), 1.0);
            return was;
        }
        // The best neighbor pulls a thread over. Threads like to go straight on.
        var best = 0.0;
        var from_code = 0.0;
        var clock = 1.0;
        for (var k = 1; k <= 8; k++) {
            let o = way(f32(k));
            let n = cell + o;
            let there = at(n);
            // Old clusters don't search any more, until mids feed them again.
            let real = all(n >= vec2<i32>(0)) && all(n < size) && there.x >= 1.0 && there.x - 1.0 < min(search(owner(there.y)) * (1.0 + 1.1 * u.music.z), 28.0);
            let side = vec2<f32>(o);
            let its = vec2<f32>(way(there.y));
            var straight = 0.5;
            if (is_fed(there.y)) { straight = 0.5 + 0.5 * dot(normalize(side), normalize(its)); }
            let luck = 0.5 + 0.5 * grain_cell(cell * 8 + vec2<i32>(k, 0), 21 + i32(owner(there.y)));
            // Fed threads turn aside more, so they branch.
            let pull = (mix(0.12, 0.62, u.music.z) + 0.88 * straight * straight) * (0.15 + luck * luck) / length(side);
            if (real && pull > best) { best = pull; from_code = f32(k) + 16.0 * owner(there.y); clock = there.x; }
        }
        if (best > 0.0) {
            // Hard and soft places in the wood.
            let p = place_at(vec2<f32>(cell) + 0.5);
            let soft = 0.55 + 0.45 * grain_noise(p * vec2<f32>(9.0, 26.0), 22);
            was.x += u.step * (13.0 + 22.0 * u.music.z) * best * (0.35 + soft);
            was.y = from_code;
            if (was.x >= 1.0) { was = vec4<f32>(clock, from_code, 0.0, was.w); }
        }
        return was;
    }

    was.x += u.step * pace();
    let most = life(owner(was.y));
    if (root.x > 0.5) {
        // The root keeps the time until its fans are gone. Then it comes back with another number.
        if (was.x - 1.0 > most + CRUMBLE * 1.6) {
            let again = (floor(owner(was.y) / 4096.0) + 1.0) % 16.0;
            return vec4<f32>((-2.0 - 9.0 * cell_random(cell, 17 + i32(again)).x) * rests(), 16.0 * (root.y + 4096.0 * again), 0.0, was.w);
        }
    } else if (was.x - 1.0 > end_of(cell, owner(was.y))) {
        return vec4<f32>((-5.0 - 5.0 * cell_random(cell, 18).x) * rests(), was.y, 0.0, was.w);
    }
    if (root.x > 0.5) {
        was.z += u.step * surge();
        return was;
    }
    var flow = 1.0;
    var meet = 0.0;
    var around = 0.0;
    for (var k = 1; k <= 8; k++) {
        let o = way(f32(k));
        let n = cell + o;
        let there = at(n);
        around += there.w * 0.125;
        let real = all(n >= vec2<i32>(0)) && all(n < size) && there.x >= 1.0;
        let its = way(there.y);
        if (real && is_fed(there.y) && all(its + o == vec2<i32>(0)) && owner(there.y) == owner(was.y)) { flow += there.z; }
        if (real && owner(there.y) != owner(was.y)) { meet = 1.0; }
    }
    // Fans need food, so cords grow toward the places where threads meet.
    flow += 5.0 * smoothstep(0.08, 0.3, was.w);
    was.z = mix(was.z, flow, 1.0 - exp(-14.0 * u.step));
    was.w = mix(was.w, around, 0.2) + u.step * (0.9 * meet - 0.25 * was.w);
    return was;
}

// ---- Small groups of fans, where threads of two clusters meet ----

fn foot_of(state: vec4<f32>) -> vec2<i32> {
    let n = i32(state.x + 0.5);
    return vec2<i32>(n % 1024, n / 1024);
}

@fragment
fn fs_troop(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(pixel.xy);
    let id = texel + FIRST_TROOP;
    var was = textureLoad(troops, texel, 0);
    if (was.y <= 0.0) {
        was.y = min(was.y + u.step * pace(), 0.0);
        if (was.y < 0.0) { return was; }
        let wanted = (vec2<f32>(id) + 0.2 + 0.6 * cell_random(id, 51)) * BUTTON;
        let middle = vec2<i32>(floor(cell_at(wanted)));
        let size = vec2<i32>(textureDimensions(stored));
        var most = 0.0;
        for (var m = 0; m < 25; m++) {
            let cell = middle + (vec2<i32>(m % 5, m / 5) - 2) * 2;
            let there = at(cell);
            let good = smoothstep(0.1, 0.3, there.w) * (1.0 + 0.15 * sqrt(max(there.z, 0.0)));
            let real = all(cell >= vec2<i32>(0)) && all(cell < size) && there.x >= 2.5 && there.x < life(owner(there.y)) - 8.0;
            if (real && good > most) { most = good; was.x = f32(cell.x + 1024 * cell.y); }
        }
        if (most > 0.55) { was.y = 0.001; was.w = 0.0; }
        return was;
    }
    was.y += u.step * surge();
    // Without its thread it dries out.
    if (was.w > 0.0 || at(foot_of(was)).x < 1.0) { was.w += u.step * pace() / CRUMBLE; }
    if (was.w >= 1.0) { return vec4<f32>(was.x, -2.0 - 6.0 * cell_random(id, 57).x, (was.z + 1.0) % 64.0, 0.0); }
    return was;
}

// ---- Wood ----

fn wood(p: vec2<f32>) -> vec3<f32> {
    let bend = 0.05 * grain_noise(p * vec2<f32>(1.7, 2.3), 31) + 0.012 * grain_noise(p * vec2<f32>(6.0, 9.0), 32);
    let q = vec2<f32>(p.x + 0.16 * p.y, p.y - 0.16 * p.x + bend);
    let wide = grain_noise(q * vec2<f32>(2.2, 15.0), 33);
    let fibre = grain_noise(q * vec2<f32>(9.0, 110.0), 34);
    let fine = grain_noise(q * vec2<f32>(26.0, 330.0), 35) * (1.0 - smoothstep(0.3, 0.7, pixel_size() * 330.0));
    let cloud = grain_noise(p * 3.1, 36) + 0.5 * grain_noise(p.yx * 7.3, 37);
    // Cracks run with the grain and break across it.
    let along = abs(grain_noise(q * vec2<f32>(3.4, 21.0), 38));
    let across = abs(grain_noise(q * vec2<f32>(17.0, 6.5) + 3.0 * wide, 39));
    let crack = max(1.0 - smoothstep(0.0, 0.10, along), 0.6 * (1.0 - smoothstep(0.0, 0.07, across)) * smoothstep(-0.1, 0.5, cloud));
    var c = mix(vec3<f32>(0.050, 0.046, 0.050), vec3<f32>(0.135, 0.135, 0.150), clamp(0.5 + 0.45 * wide + 0.25 * cloud, 0.0, 1.0));
    c = mix(c, vec3<f32>(0.13, 0.085, 0.06), 0.45 * smoothstep(0.0, 0.8, grain_noise(p * vec2<f32>(4.0, 7.0), 40)));
    c *= 1.0 + 0.32 * fibre + 0.25 * fine;
    return c * (1.0 - 0.8 * crack);
}

fn node(cell: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(cell) + 0.5 + 0.62 * (cell_random(cell, 41) - 0.5);
}

/// How far it is from q to a curve from a to c that bends toward b.
fn to_curve(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>, c: vec2<f32>) -> f32 {
    var least = 1e6;
    var last = a;
    for (var i = 1; i <= 4; i++) {
        let t = f32(i) * 0.25;
        let next = mix(mix(a, b, t), mix(b, c, t), t);
        let line = next - last;
        let s = clamp(dot(q - last, line) / max(dot(line, line), 1e-6), 0.0, 1.0);
        least = min(least, length(q - last - s * line));
        last = next;
    }
    return least;
}

// ---- Threads ----

/// How much wider a thread is where it is full of food.
const SWOLLEN: f32 = 0.65;

struct Thread {
    @builtin(position) position: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) ab: vec4<f32>,
    @location(2) @interpolate(flat) c: vec2<f32>,
    // Half of its width in cells, how strong it is, and how much of it is there.
    @location(3) @interpolate(flat) body: vec3<f32>,
    // The food at its start and its end.
    @location(4) @interpolate(flat) food: vec2<f32>,
};

/// Comes in as it grows and dries up at the end.
fn alive(cell: vec2<i32>, me: vec4<f32>) -> f32 {
    let age = me.x - 1.0;
    let most = end_of(cell, owner(me.y));
    return smoothstep(0.0, 0.95, me.z) * (1.0 - smoothstep(most - 5.0, most, age));
}

@vertex
fn vs_thread(@builtin(vertex_index) i: u32) -> Thread {
    let wide = i32(textureDimensions(stored).x);
    let n = i32(i / 6u);
    let cell = vec2<i32>(n % wide, n / wide);
    let me = at(cell);
    var out: Thread;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if (me.x < 1.0 || !is_fed(me.y)) { return out; }
    let parent = cell + way(me.y);
    let a = node(cell);
    let b = node(parent);
    let above = parent + way(at(parent).y);
    let end = mix(b, node(above), 0.5);
    let start = select(mix(a, b, 0.5), a, me.z < 1.5);
    let pixel = pixel_size() * cells().y;
    let there = alive(cell, me);
    let fresh = shoot_at(cell);
    let strong = max(smoothstep(4.0, 60.0, me.z), 0.9 * fresh);
    let slim = 0.036 * pow(max(me.z, 1.0), 0.36);
    out.body = vec3<f32>((slim * (1.0 + 1.2 * fresh) + 0.095 * fresh) * (0.4 + 0.6 * there), strong, there);
    let near = 0.5 * (reach_at(cell) + reach_at(parent));
    let whose = owner(me.y);
    out.food = vec2<f32>(food_at(select(near, reach_at(cell), me.z < 1.5), whose), food_at(0.5 * (reach_at(parent) + reach_at(above)), whose));
    let widest = out.body.x * (1.0 + SWOLLEN * max(out.food.x, out.food.y));
    let margin = max(widest + pixel, step(0.001, strong) * (2.0 * widest + 0.5));
    let low = min(start, min(b, end)) - margin;
    let high = max(start, max(b, end)) + margin;
    out.q = mix(low, high, 0.5 + 0.5 * corner(i % 6u));
    out.ab = vec4<f32>(start, b);
    out.c = end;
    out.position = on_screen(place_at(out.q));
    return out;
}

/// How much of a thread is here, how much food is in it, how round it is, and how dark the wood beside it.
@fragment
fn fs_thread(in: Thread) -> @location(0) vec4<f32> {
    let pixel = pixel_size() * cells().y;
    let away = to_curve(in.q, in.ab.xy, in.ab.zw, in.c);
    let whole = in.c - in.ab.xy;
    let along = clamp(dot(in.q - in.ab.xy, whole) / max(dot(whole, whole), 1e-4), 0.0, 1.0);
    let food = mix(in.food.x, in.food.y, along);
    let half_wide = in.body.x * (1.0 + SWOLLEN * food);
    let strong = in.body.y;
    let cover = clamp((half_wide - away) / pixel + 0.5, 0.0, 1.0) * min(1.0, half_wide / pixel * 1.6);
    let round = strong * sqrt(max(0.0, 1.0 - away * away / (half_wide * half_wide)));
    let shade = strong * (1.0 - smoothstep(half_wide * 0.8, half_wide * 2.0 + 0.5, away));
    return vec4<f32>(cover * mix(0.5, 1.0, max(strong, food)), cover * food, round, shade) * in.body.z;
}

/// x: how much the wood is eaten, y: how young the threads are.
fn eaten_at(cell: vec2<i32>) -> vec2<f32> {
    let me = at(cell);
    let most = end_of(cell, owner(me.y));
    let age = me.x - 1.0;
    return vec2<f32>(smoothstep(8.0, 26.0, age) * (1.0 - smoothstep(most - 8.0, most, age)), 1.0 - smoothstep(4.0, 20.0, age));
}

/// Once for each cell, as every pixel needs many of them.
@fragment
fn fs_eaten(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(eaten_at(vec2<i32>(pixel.xy)), 0.0, 0.0);
}

struct Wood {
    @location(0) color: vec4<f32>,
    @location(1) fray: vec4<f32>,
};

@fragment
fn fs_wood(@builtin(position) pixel: vec4<f32>) -> Wood {
    let p = (pixel.xy - 0.5 * u.resolution) * vec2<f32>(1.0, -1.0) / u.resolution.y + 0.5;
    let fray = vec2<f32>(grain_noise(p * vec2<f32>(14.0, 40.0), 43), grain_noise(p * vec2<f32>(17.0, 31.0) + 5.0, 44));
    // It is dark, so it is stored four times as bright.
    return Wood(vec4<f32>(4.0 * wood(p), 1.0), vec4<f32>(0.5 + 0.5 * fray, 0.0, 0.0));
}

/// Behind every fan.
@vertex
fn vs_ground(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 1.0, 1.0);
}

@fragment
fn fs_ground(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let p = (pixel.xy - 0.5 * u.resolution) * vec2<f32>(1.0, -1.0) / u.resolution.y + 0.5;
    let under = 0.25 * textureLoad(wood_map, vec2<i32>(pixel.xy), 0).rgb;
    // Soft and frayed, as the wood is only known for each cell.
    let fray = 7.0 * textureLoad(fray_map, vec2<i32>(pixel.xy), 0).xy - 3.5;
    let q = cell_at(p) + fray;
    var here = vec2<f32>(0.0);
    for (var n = 0; n < 6; n++) {
        let turn = f32(n) * 2.3999632;
        let near = q + vec2<f32>(cos(turn), sin(turn)) * 4.0 * sqrt((f32(n) + 0.5) / 6.0);
        here += textureSampleLevel(eaten_map, soft, near / cells(), 0.0).xy / 6.0;
    }
    let t = textureLoad(thread_map, vec2<i32>(pixel.xy), 0);
    // Eaten wood is pale and dry.
    var c = mix(under, under * 1.35 + vec3<f32>(0.055, 0.045, 0.030), here.x);
    c *= 1.0 - 0.55 * t.w;
    let young = here.y;
    let empty = mix(vec3<f32>(0.80, 0.73, 0.60), vec3<f32>(1.0, 0.97, 0.89), max(young, 0.35));
    // Food shows through the skin like honey.
    let honey = mix(vec3<f32>(0.76, 0.50, 0.24), vec3<f32>(1.0, 0.84, 0.58), smoothstep(0.35, 1.0, t.z));
    let pale = mix(empty, honey, 0.55 * smoothstep(0.05, 0.85, t.y));
    let lit = mix(1.0, 0.55 + 0.45 * t.z, t.w);
    return vec4<f32>(mix(c, pale * lit, t.x * (0.8 + 0.2 * young)), 1.0);
}

// ---- Sparks ----

struct Spark {
    @builtin(position) position: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) @interpolate(flat) light: vec3<f32>,
};

/// Highs make the tips of the threads spark. Each spark jumps a little way ahead of its thread.
@vertex
fn vs_spark(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Spark {
    var out: Spark;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    let n = i32(instance);
    let turn = u.gen_time / SPARK + cell_random(vec2<i32>(n, 0), 81).x;
    let age = fract(turn) * SPARK;
    let power = spark_now(age);
    if (power < 0.01) { return out; }
    let round = i32(floor(turn)) & 4095;
    let cell = vec2<i32>(cell_random(vec2<i32>(n, round), 82) * cells());
    let me = at(cell);
    if (me.x < 1.0 || !is_fed(me.y) || me.z > 1.5) { return out; }
    let b = cell_random(vec2<i32>(n, round), 83);
    let ahead = -vec2<f32>(way(me.y));
    let q = node(cell) + ahead * 2.6 * (1.0 - exp(-7.0 * age));
    let size = mix(0.0070, 0.0210, b.x * b.x);
    out.q = corner(i);
    out.light = mix(vec3<f32>(0.62, 0.82, 1.0), vec3<f32>(1.0, 0.93, 0.80), step(0.6, b.y)) * power * alive(cell, me);
    out.position = on_screen(place_at(q) + out.q * size);
    out.position.z = 1.0;
    return out;
}

@fragment
fn fs_spark(in: Spark) -> @location(0) vec4<f32> {
    let d = length(in.q);
    let far = max(1.0 - d, 0.0);
    let glow = 0.60 * far * far * far + 1.5 * (1.0 - smoothstep(0.08, 0.22, d));
    // It only adds light.
    return vec4<f32>(in.light * glow, 0.0);
}

// ---- Fans ----

/// Soft noise along a line. `which` is where on the long strip this fan reads.
fn strip(x: f32, which: i32) -> f32 {
    let cell = floor(x);
    let f = x - cell;
    let n = i32(cell) + which * 157;
    // Each place has its own value and the next one.
    let ab = textureLoad(random_strip, vec2<i32>(n & 4095, 0), 0).xy;
    return mix(ab.x, ab.y, f * f * (3.0 - 2.0 * f));
}

fn fan_color(band: f32, which: i32, full: f32) -> vec3<f32> {
    let slate = vec3<f32>(0.25, 0.295, 0.37);
    let umber = vec3<f32>(0.115, 0.080, 0.085);
    let rust = vec3<f32>(0.41, 0.185, 0.095);
    let ochre = vec3<f32>(0.72, 0.56, 0.34);
    let tan_gray = vec3<f32>(0.55, 0.50, 0.46);
    // Wide and calm at the root, thin and crowded at the rim.
    let s = band * (0.55 + 0.75 * band * band);
    let slow = strip(s * 10.0, which);
    // Some stretches are calm and some are crowded. Small fans have room for few lines.
    let crowded = smoothstep(-0.45, 0.35, strip(s * 5.0 + 11.0, which + 15)) * mix(0.35, 1.0, smoothstep(0.02, 0.12, full));
    let quick = strip(s * 27.0, which + 1) * (0.55 + 0.45 * crowded);
    let fine = strip(s * 68.0, which + 2) * crowded;
    var c = mix(slate, ochre, smoothstep(-0.25, 0.35, slow));
    c = mix(c, tan_gray, 0.75 * smoothstep(0.45, 0.95, band));
    c = mix(c, rust, 0.85 * smoothstep(0.1, 0.5, quick));
    c = mix(c, umber, 0.88 * smoothstep(0.12, 0.45, -quick));
    c = mix(c, umber, 0.6 * smoothstep(0.2, 0.6, fine) * smoothstep(0.25, 0.7, band));
    c = mix(c, vec3<f32>(0.72, 0.68, 0.62), 0.5 * smoothstep(0.25, 0.7, -fine) * smoothstep(0.25, 0.7, band));
    return c;
}

/// How far a fan reaches to each side. Some are narrow, some almost close behind the root.
fn opening(turn: f32, which: i32) -> f32 {
    let wide = 1.75 + 0.75 * cell_random(vec2<i32>(which, 0), 71).x;
    let side = clamp(abs(turn) / wide, 0.0, 1.0);
    return pow(1.0 - side * side * side, 0.6);
}

/// Where the rim is, without its teeth. Round at the left end of Ruffles, deeply notched at the right.
fn rim_of(turn: f32, size: f32, which: i32) -> f32 {
    let lobe = 1.0 - pow(1.0 - abs(strip(turn * 1.5 + 9.0, which + 3)), 4.0);
    return size * opening(turn, which) * (0.82 + 0.19 * lobe + max(1.0 - u.settings.y, 0.0) * (0.15 - 0.19 * lobe) + max(u.settings.y - 1.0, 0.0) * 0.34 * (lobe - 0.75) + 0.07 * u.settings.y * strip(turn * 5.0 + 40.0, which + 4)) + 1e-4;
}

/// How the fan waves in one direction from its root: x wide waves, y small ones.
fn waves(turn: f32, which: i32) -> vec2<f32> {
    return vec2<f32>(strip(turn * 2.1 + 20.0, which + 8) + 0.55 * strip(turn * 4.7 + 33.0, which + 11), strip(turn * 11.0 + 51.0, which + 12));
}

/// How high the fan stands, for a size of 1. It dips behind the root and waves more and more to the rim.
fn curl(wave: vec2<f32>, t: f32, lift: f32) -> f32 {
    let droop = 0.34 * t - 0.30 * t * t * t;
    return droop + u.settings.y * (0.30 * lift * wave.x * t * t * t + 0.035 * wave.y * t * t * t * t * t);
}

struct Fan {
    @builtin(position) position: vec4<f32>,
    @location(0) p: vec2<f32>,
    @location(1) @interpolate(flat) root: vec2<f32>,
    // Which way it faces, its size now, its size when grown, how much has crumbled.
    @location(2) @interpolate(flat) body: vec4<f32>,
    @location(3) @interpolate(flat) which: i32,
};

/// A fan grows for a long time, fast at first.
fn grown_after(age: f32, slow: f32) -> f32 {
    let x = max(age, 0.0) / slow;
    return 1.0 - exp(-x * x / (x + 0.35));
}

@vertex
fn vs_fan(@builtin(vertex_index) i: u32, @builtin(instance_index) instance: u32) -> Fan {
    var out: Fan;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    let small = 3 * TROOPS.x * TROOPS.y;
    var n = i32(instance);
    var faces = 0.0;
    var full = 0.0;
    var ready = 0.0;
    var gone = 0.0;
    if (n < small) {
        let m = n % 3;
        let texel = vec2<i32>((n / 3) % TROOPS.x, TROOPS.y - 1 - (n / 3) / TROOPS.x);
        let state = textureLoad(troops, texel, 0);
        if (state.y <= 0.0) { return out; }
        let id = texel + FIRST_TROOP;
        let again = i32(state.z);
        let a = cell_random(id, 51 + 100 * again);
        let b = cell_random(id, 52 + 100 * again);
        let large = mix(0.022, 0.070, b.y * b.y) * (0.6 + 0.4 * smoothstep(-0.3, 0.3, grain_noise(vec2<f32>(id) * 0.5, 54)));
        faces = -0.5 * PI + (b.x - 0.5) * 2.2;
        let across = vec2<f32>(-sin(faces), cos(faces));
        out.root = place_at(node(foot_of(state)));
        out.which = i32(cell_bits(id, 53 + again) & 4095u) + 21 * m;
        full = large;
        if (m == 0) { out.root -= across * large * 0.8; faces -= 0.4; full *= 0.5 + 0.4 * a.x; }
        if (m == 1) { out.root += across * large * 0.7; faces += 0.4; full *= 0.45 + 0.5 * a.y; }
        let foot = foot_of(state);
        let fed = food_at(reach_at(foot) + 5.0 * f32(2 - m), owner(at(foot).y)) * (1.0 - smoothstep(0.0, 0.3, state.w));
        ready = grown_after(state.y - 1.5 * f32(2 - m), 5.0) * (1.0 + 0.42 * fed);
        gone = state.w;
    } else {
        n -= small;
        let k = n / FANS;
        n = n % FANS;
        let id = vec2<i32>(k % CLUSTERS.x, CLUSTERS.y - 1 - k / CLUSTERS.x) + FIRST_CLUSTER;
        let c = cluster(id);
        let cell = vec2<i32>(floor(cell_at(c.middle)));
        if (any(cell < vec2<i32>(0)) || any(cell >= vec2<i32>(textureDimensions(stored)))) { return out; }
        let state = at(cell);
        let age = state.x - 1.0;
        if (age <= 0.0) { return out; }
        let again = i32(owner(state.y) / 4096.0);
        let r = cell_random(id * 16 + vec2<i32>(n, 0), 61 + 100 * again);
        let s = cell_random(id * 16 + vec2<i32>(n, 1), 62 + 100 * again);
        let part = f32(n) / 8.0;
        let ahead = vec2<f32>(cos(c.faces), sin(c.faces));
        let across = vec2<f32>(-ahead.y, ahead.x);
        if (cell_random(id, 14 + 100 * again).x < 0.3) {
            faces = c.faces + (fract(f32(n) * 0.618 + r.x * 0.2) - 0.5) * 4.6;
            out.root = c.middle + vec2<f32>(cos(faces), sin(faces)) * c.size * 0.4 * (1.0 - part) * s.x + (r - 0.5) * c.size * 0.35;
            full = c.size * mix(1.0, 0.36, part) * mix(0.75, 1.15, s.y);
        } else {
            // Rows from the front to the back. Those behind lie on top.
            let row = f32(n / 3);
            let place = f32(n % 3) - 1.0 + 0.5 * (row % 2.0);
            faces = c.faces + place * 0.55 + (r.x - 0.5) * 0.9;
            out.root = c.middle + c.size * (across * (place * 0.85 + (r.y - 0.5) * 0.6) + ahead * (0.75 - 0.62 * row + (s.x - 0.5) * 0.45));
            full = c.size * mix(0.38, 1.05, s.y);
        }
        ready = grown_after(state.z - 1.0 - 1.3 * f32(n) * (0.5 + r.y), 7.0 + 32.0 * full);
        // Fewer fans in each cluster to the left of the middle.
        ready *= clamp(by_complexity(3.0, 9.0, 9.0) - f32(n), 0.0, 1.0);
        gone = clamp((age - life(owner(state.y)) - 0.6 * CRUMBLE * s.x) / CRUMBLE, 0.0, 1.0);
        out.which = i32(cell_bits(id * 16 + vec2<i32>(n, 2), 63 + again) & 4095u);
    }
    let size = full * ready;
    if (size < 0.002 || gone >= 1.0) { return out; }
    out.body = vec4<f32>(faces, size, full, gone);
    let ahead = vec2<f32>(cos(faces), sin(faces));
    let at_corner = corner(i);
    // Behind the root there is little of it.
    let far = 1.32 * size + 0.028 + 0.34 * size;
    let along = select(-min(far, 0.8 * size + 0.026 + 0.34 * size), far, at_corner.x > 0.0);
    out.p = out.root + ahead * along + vec2<f32>(-ahead.y, ahead.x) * at_corner.y * far;
    out.position = on_screen(out.p);
    // Later fans lie in front.
    out.position.z = 1.0 - f32(instance + 1u) / 2048.0;
    return out;
}

/// The part of a fan that surely hides everything behind it, so that this has not to be drawn.
@fragment
fn fs_fan_hides(in: Fan) {
    let d = in.p - in.root;
    let ahead = vec2<f32>(cos(in.body.x), sin(in.body.x));
    let turn = atan2(dot(d, vec2<f32>(-ahead.y, ahead.x)), dot(d, ahead));
    // Teeth cut into the rim.
    let teeth = 0.013 * min(1.0, in.body.y * 14.0);
    if (in.body.w > 0.0 || length(d) > rim_of(turn, in.body.y, in.which) - teeth) { discard; }
}

/// A surge runs from the root to the rim, so what the bass did a moment ago is further out. Every fan
/// answers a little later or sooner than the next.
fn swell(t: f32, which: i32) -> f32 {
    let late = 0.07 * cell_random(vec2<i32>(which, 3), 71).x;
    return bass_before(late + 0.15 * t) * t * (1.0 - 0.35 * t);
}

/// One fan, and the shadow that it throws on what lies under it.
@fragment
fn fs_fan(in: Fan) -> @location(0) vec4<f32> {
    let p = in.p;
    let root = in.root;
    let faces = in.body.x;
    let size = in.body.y;
    let full = in.body.z;
    let gone = in.body.w;
    let which = in.which;
    let d = p - root;
    let r = length(d);
    if (r > size * 1.70 + 0.030) { return vec4<f32>(0.0); }
    let ahead = vec2<f32>(cos(faces), sin(faces));
    let aside = vec2<f32>(-ahead.y, ahead.x);
    let turn = atan2(dot(d, aside), dot(d, ahead));

    // The surge stretches the fan: bands, folds and rim all move out where it is now.
    let push = 0.25 * size * (1.0 - smoothstep(0.0, 0.5, gone));
    let at_rim = swell(1.0, which);
    let even_rim = rim_of(turn, size, which);
    let outside = r - push * at_rim - even_rim;

    // Soft light from the whole sky: a wide, weak shadow and a narrow one close to the rim. Well inside a
    // whole fan nobody sees it.
    var shadow = 0.0;
    if (outside > -0.02 || gone > 0.0) {
        let e = p + vec2<f32>(-0.003, 0.010) * min(1.0, size * 9.0) - root;
        let gap = length(e) - push * at_rim - rim_of(atan2(dot(e, aside), dot(e, ahead)), size, which);
        let lift = 1.0 + 0.5 * u.settings.y * strip(turn * 2.1 + 20.0, which + 8);
        let reach = (0.010 + 0.15 * size) * lift * (1.0 + 0.45 * at_rim);
        let near = 0.004 + 0.022 * size;
        shadow = (1.0 - smoothstep(0.15, 0.9, gone)) * (0.62 * (1.0 - smoothstep(-0.4 * reach, reach, gap)) + 0.30 * (1.0 - smoothstep(-near, near * 1.4, gap)));
        // Further out than any tooth.
        if (outside > 0.016) { return vec4<f32>(0.0, 0.0, 0.0, shadow); }
    }

    // Teeth of the rim are as large on a small fan as on a large one, and come in patches.
    let ragged = u.settings.y * (0.25 + 1.1 * smoothstep(-0.35, 0.6, strip(turn * 2.7 + 80.0, which + 13)));
    let tooth = strip(turn * size * 95.0 + 90.0, which + 5) + 0.6 * strip(turn * size * 230.0 + 30.0, which + 14);
    let rim = even_rim + 0.0034 * ragged * tooth * min(1.0, size * 14.0);
    let rest = r - push * swell(clamp(r / rim, 0.0, 1.0), which);
    let beyond = rest - rim;

    var cover = clamp(0.5 - beyond / pixel_size(), 0.0, 1.0);
    if (cover <= 0.0) { return vec4<f32>(0.0, 0.0, 0.0, shadow); }

    let t = clamp(rest / rim, 0.0, 1.0);
    // It crumbles in patches, from the rim inward.
    var char_edge = 0.0;
    if (gone > 0.0) {
        let holes = 0.5 + 0.32 * grain_noise(p * 45.0 + 7.0, which) + 0.2 * grain_noise(p.yx * 130.0, which + 1) + 0.12 * grain_noise(p * 330.0, which + 2) - 0.35 * (t - 0.5);
        let line = gone * 1.75 - 0.38;
        cover *= smoothstep(line, line + 0.05, holes);
        char_edge = 1.0 - smoothstep(line + 0.03, line + 0.2, holes);
    }
    let hair_seen = 1.0 - smoothstep(0.25, 0.7, pixel_size() * 420.0);
    let hair = grain_noise(vec2<f32>(turn * size * 330.0 + 17.0, r * 60.0), which + 6) * hair_seen;

    // Which way the surface leans, from how the curl rises outward and sideways.
    // It breathes slowly, and a surge opens the waves.
    let wave = swell(t, which);
    let opens = 1.0 + 0.22 * sin(u.gen_time * 0.6 + f32(which % 97)) + 0.9 * wave;
    let here = waves(turn, which);
    let height = curl(here, t, opens);
    let out_rise = (curl(here, t + 0.02, opens) - height + 0.30 * (swell(t + 0.02, which) - wave)) / 0.02;
    let side_rise = (curl(waves(turn + 0.03, which), t, opens) - height) / (0.03 * max(t, 0.12));
    let out = d / max(r, 1e-5);
    let around = vec2<f32>(-out.y, out.x);
    let normal = normalize(vec3<f32>(-(out * out_rise + around * side_rise) * 1.15, 1.0));

    // Where it curls away from the eye, the rings crowd together.
    // Bands stay where the rim left them, so a fan that is still small shows only its first ones.
    let laid = t * size / full;
    let ring = laid + 0.10 * height * t + 0.012 * strip(turn * 9.0 + 60.0, which + 7) + 0.009 * hair;
    var own = fan_color(ring, which, full);
    let ridges = strip(ring * 34.0, which + 9);
    own *= 1.0 + 0.16 * hair + 0.10 * ridges;

    // The living edge. It is wide where the rim turns up and shows its pale underside.
    let lively = 0.5 + 0.5 * strip(turn * 2.3 + 70.0, which + 10);
    let turned_up = min(u.settings.y, 1.5) * smoothstep(0.15, 0.6, strip(turn * 2.1 + 20.0, which + 8)) * smoothstep(0.03, 0.08, size);
    let thick = (0.0014 + 0.014 * size) * (0.35 + 1.0 * lively) + 0.022 * size * turned_up;
    let wide = 1.75 + 0.75 * cell_random(vec2<i32>(which, 0), 71).x;
    let behind = smoothstep(0.62, 1.0, abs(turn) / wide);
    let edge = smoothstep(-1.5 * thick, -0.45 * thick, beyond + 0.0022 * hair + 0.0014 * tooth * ragged) * (0.5 + 0.5 * smoothstep(0.0, 0.6, lively)) * (1.0 - 0.9 * behind);
    own = mix(own, vec3<f32>(0.90, 0.85, 0.77) * (0.92 + 0.14 * hair), edge);

    // Highs: drops on the rim catch the light, each at another moment.
    var glint = 0.0;
    if (edge > 0.02 && gone <= 0.0) {
        let spot = turn * size * 75.0;
        let drop = vec2<i32>(i32(floor(spot)), which);
        let moment = u.gen_time / SPARK + cell_random(drop, 84).x;
        let pick = cell_random(drop, 85 + (i32(floor(moment)) & 1023));
        let off = vec2<f32>((fract(spot) - 0.5) / 75.0, beyond + 0.45 * thick);
        let drop_size = max(0.0024 + 0.0034 * pick.y, 1.2 * pixel_size());
        glint = step(pick.x, 0.30) * spark_now(fract(moment) * SPARK) * exp(-dot(off, off) / (drop_size * drop_size));
    }

    // Cool sky from above, warm wood from below, and hollows that get little of either.
    let sky = 0.5 + 0.5 * dot(normal, normalize(vec3<f32>(-0.45, 0.85, 0.55)));
    let light = mix(vec3<f32>(0.42, 0.36, 0.32), vec3<f32>(1.32, 1.36, 1.44), smoothstep(0.22, 1.0, sky));
    let hollow = mix(0.55, 1.0, smoothstep(-0.16, 0.12, height - 0.05 * (1.0 - t))) * mix(0.40, 1.0, smoothstep(0.0, 0.5, t));
    own *= light * hollow * (1.0 - 0.6 * behind * (1.0 - 0.5 * t));
    // Velvet: the hairs catch light where the surface leans away.
    own += vec3<f32>(0.105, 0.115, 0.135) * (1.0 - normal.z) * 2.2 * sky * (0.7 + 0.6 * hair) * hollow;
    own += vec3<f32>(1.25, 1.40, 1.55) * glint;
    // Dry fans lose their color before they fall apart.
    let dry = smoothstep(0.0, 0.45, gone);
    own = mix(own, vec3<f32>(0.75, 0.70, 0.62) * dot(own, vec3<f32>(0.3, 0.5, 0.2)), 0.75 * dry) * (1.0 - 0.7 * char_edge);
    return vec4<f32>(own * cover, 1.0 - (1.0 - shadow) * (1.0 - cover));
}

