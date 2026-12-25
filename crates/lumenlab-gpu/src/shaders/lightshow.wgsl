// Liquid Light: dyed oil and water between two glass plates, with three colored lamps below. The plates
// press and lift, which pushes the liquids around. Oil is thick and water is thin, so water breaks into
// the oil in fingers when the plates lift.
// Lengths are in cells of the fine grid. The pressure is worked out on a grid half as fine.

/// Matches `LiquidUniformsRaw` in `lightshow.rs`.
struct U {
    /// Middle of the press (0 to 1 across the stored picture), gap there, how much wider it gets outward.
    now: vec4<f32>,
    before: vec4<f32>,
    /// Seconds of one step.
    step: f32,
    /// Surface tension.
    tension: f32,
    /// How many bubbles there are.
    bubbles: f32,
    time: f32,
    /// Kick, bass, mids and highs.
    music: vec4<f32>,
}
@group(0) @binding(0) var<uniform> g: U;
@group(0) @binding(1) var a: texture_2d<f32>;
@group(0) @binding(2) var b: texture_2d<f32>;
@group(0) @binding(3) var c: texture_2d<f32>;
@group(0) @binding(4) var d: texture_2d<f32>;

const FINE = vec2<f32>(1280.0, 768.0);
/// How thin the edge of the oil is.
const SHARP = 1.0;
/// How much thinner water is than oil.
const THIN = 12.0;
/// How much oil there should be, as the average height of it, and how much comes in new each second.
const ENOUGH = 0.46;
const DRIP = 0.12;

@vertex fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u), 0.0, 1.0);
}
fn size(t: texture_2d<f32>) -> vec2<i32> { return vec2<i32>(textureDimensions(t)); }
fn at(t: texture_2d<f32>, p: vec2<i32>) -> vec4<f32> {
    return textureLoad(t, clamp(p, vec2<i32>(0), size(t) - 1), 0);
}
fn soft(t: texture_2d<f32>, x: vec2<f32>) -> vec4<f32> {
    let q = x - 0.5;
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    return mix(mix(at(t, i), at(t, i + vec2(1, 0)), f.x), mix(at(t, i + vec2(0, 1)), at(t, i + vec2(1, 1)), f.x), f.y);
}
fn weights(f: f32) -> vec4<f32> {
    return vec4<f32>(f * (-0.5 + f * (1.0 - 0.5 * f)), 1.0 + f * f * (-2.5 + 1.5 * f),
        f * (0.5 + f * (2.0 - 1.5 * f)), f * f * (-0.5 + 0.5 * f));
}
fn sharp(t: texture_2d<f32>, x: vec2<f32>) -> vec4<f32> {
    let q = x - 0.5;
    let i = vec2<i32>(floor(q));
    let wx = weights(fract(q.x));
    let wy = weights(fract(q.y));
    var s = vec4<f32>(0.0);
    for (var y = 0; y < 4; y++) {
        for (var n = 0; n < 4; n++) { s += wx[n] * wy[y] * at(t, i + vec2(n - 1, y - 1)); }
    }
    return s;
}
fn hash(p: vec2<i32>, s: i32) -> vec2<f32> {
    let q = bitcast<vec2<u32>>(p);
    var h = (q.x * 0x8da6b343u) ^ (q.y * 0xd8163841u) ^ (bitcast<u32>(s) * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return vec2<f32>(f32(h >> 16u), f32(h & 0xffffu)) / 65536.0;
}
fn noise(p: vec2<f32>, s: i32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let w = f * f * (3.0 - 2.0 * f);
    return 2.0 * mix(mix(hash(i, s).x, hash(i + vec2(1, 0), s).x, w.x),
        mix(hash(i + vec2(0, 1), s).x, hash(i + vec2(1, 1), s).x, w.x), w.y) - 1.0;
}

/// Room between the plates. The upper one is a shallow bowl.
fn bowl(x: vec2<f32>, press: vec4<f32>) -> f32 {
    let r = (x - press.xy * FINE) / 544.0;
    return press.z + press.w * dot(r, r) / (1.0 + 0.5 * dot(r, r));
}
/// The same with uneven glass, so that no two fingers are alike.
fn gap(x: vec2<f32>, press: vec4<f32>) -> f32 {
    return bowl(x, press) * (1.0 + 0.05 * noise(x / 23.0, 5) + 0.05 * noise(x / 61.0, 6));
}

// ---- Start: a few pools of oil with water drops in them, and some loose oil drops.
@fragment fn fs_start(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let x = p.xy + 9.0 * vec2(noise(p.xy / 60.0, 1), noise(p.xy / 60.0, 2));
    var pools = array<vec3<f32>, 6>(vec3(500.0, 300.0, 178.0), vec3(770.0, 320.0, 190.0), vec3(620.0, 510.0, 165.0),
        vec3(300.0, 440.0, 108.0), vec3(850.0, 530.0, 128.0), vec3(1010.0, 290.0, 84.0));
    var e = 1e5;
    for (var i = 0; i < 6; i++) { e = min(e, length(x - pools[i].xy) - pools[i].z); }
    let cell = vec2<i32>(floor(p.xy / 46.0));
    let pool = e;
    for (var i = 0; i < 9; i++) {
        let n = cell + vec2(i % 3 - 1, i / 3 - 1);
        let h = hash(n, 11);
        let h2 = hash(n, 12);
        // They come in groups, not evenly.
        if (h2.x > select(0.30, 0.08, pool > 0.0) + 0.45 * noise(vec2<f32>(n) / 3.1, 13)) { continue; }
        let away = length(p.xy - (vec2<f32>(n) + 0.2 + 0.6 * h) * 46.0) - (4.0 + 13.0 * h2.y * h2.y * h2.y);
        // Water inside oil, oil inside water.
        if (pool < -14.0) { e = max(e, -away); } else if (pool > 22.0) { e = min(e, away); }
    }
    return vec4(0.5 - 0.5 * tanh(clamp(e / 2.0, -9.0, 9.0)), 0.0, 0.0, 1.0);
}

// ---- Pressure
@fragment fn fs_half(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = 2 * vec2<i32>(p.xy);
    return 0.25 * (at(a, i) + at(a, i + vec2(1, 0)) + at(a, i + vec2(0, 1)) + at(a, i + vec2(1, 1)));
}
fn blur(p: vec2<i32>, dir: vec2<i32>) -> f32 {
    var s = 0.0;
    var w = 0.0;
    for (var i = -6; i <= 6; i++) {
        let k = exp(-f32(i * i) / 11.0);
        s += k * at(a, p + dir * i).x;
        w += k;
    }
    return s / w;
}
@fragment fn fs_across(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4(blur(vec2<i32>(p.xy), vec2(1, 0)));
}
@fragment fn fs_down(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4(blur(vec2<i32>(p.xy), vec2(0, 1)));
}
fn normal(p: vec2<i32>) -> vec2<f32> {
    let n = 0.5 * vec2(at(b, p + vec2(1, 0)).x - at(b, p - vec2(1, 0)).x, at(b, p + vec2(0, 1)).x - at(b, p - vec2(0, 1)).x);
    return n / (length(n) + 2e-3);
}
/// a: oil, b: oil blurred. Out: how bent the edge is, how easily liquid flows, the gap, and the oil.
@fragment fn fs_state(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let bent = 0.25 * (normal(i + vec2(1, 0)).x - normal(i - vec2(1, 0)).x + normal(i + vec2(0, 1)).y - normal(i - vec2(0, 1)).y);
    let oil = clamp(at(a, i).x, 0.0, 1.0);
    let room = gap(p.xy * 2.0, g.now);
    let easy = room * room * exp(log(THIN) * (1.0 - oil));
    return vec4(clamp(bent, -0.2, 0.2), easy, room, oil);
}
/// Not the harmonic mean: with that, coarse grids correct too much where water meets oil.
fn between(x: f32, y: f32) -> f32 { return 0.5 * (x + y); }
/// Pull of the surface tension from cell s to the next one t.
fn pull(s: vec4<f32>, t: vec4<f32>) -> f32 { return -g.tension * 0.5 * (s.x + t.x) * (t.w - s.w) / 2.0; }
/// a: state, b: how much oil there is. Out: what the pressure has to make up for, how much can flow, and
/// the height of the oil.
@fragment fn fs_need(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let m = at(a, i);
    let e = at(a, i + vec2(1, 0)); let w = at(a, i - vec2(1, 0));
    let s = at(a, i + vec2(0, 1)); let n = at(a, i - vec2(0, 1));
    let f = m.y * m.z;
    let into = between(f, e.y * e.z) * pull(m, e) - between(f, w.y * w.z) * pull(w, m)
        + between(f, s.y * s.z) * pull(m, s) - between(f, n.y * n.z) * pull(n, m);
    let faster = (gap(p.xy * 2.0, g.now) - gap(p.xy * 2.0, g.before)) / g.step;
    // Oil drips in for what leaves the picture and gets lost. If there is too much, some is drawn off.
    let drip = DRIP * clamp(6.0 * (1.0 - at(b, vec2(0)).x / ENOUGH), -1.0, 4.0);
    return vec4(faster + into / 2.0 - drip * m.w * m.z, f, m.w * m.z, 0.0);
}
/// The pressure is 0 right at the edge of the picture, on every level. So a cell outside mirrors the one inside.
fn inside(t: texture_2d<f32>, p: vec2<i32>) -> bool { return all(p >= vec2(0)) && all(p < size(t)); }
fn press_at(t: texture_2d<f32>, p: vec2<i32>) -> f32 { return at(t, p).x * select(-1.0, 1.0, inside(t, p)); }
/// Pressure of a neighbor times how much flows to it, and how much that is.
fn next_to(i: vec2<i32>, dir: vec2<i32>) -> vec2<f32> {
    let f = between(at(a, i).y, at(a, i + dir).y);
    return select(vec2(0.0, 2.0 * f), vec2(at(b, i + dir).x * f, f), inside(b, i + dir));
}
/// a: need and flow of this level, b: pressure. Out: sum of the neighbors, and their weight.
fn around(i: vec2<i32>) -> vec2<f32> {
    return next_to(i, vec2(1, 0)) + next_to(i, vec2(-1, 0)) + next_to(i, vec2(0, 1)) + next_to(i, vec2(0, -1));
}
fn cell_size() -> f32 { return FINE.x / f32(size(a).x); }
@fragment fn fs_smooth(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let n = around(i);
    let h = cell_size();
    return vec4(mix(at(b, i).x, (n.x - h * h * at(a, i).x) / n.y, 0.8));
}
/// The same where the pressure is 0 still.
@fragment fn fs_smooth_first(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let h = cell_size();
    return vec4(-0.8 * h * h * at(a, i).x / around(i).y);
}
@fragment fn fs_coarser(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let h = cell_size();
    var s = vec3(0.0);
    for (var k = 0; k < 4; k++) {
        let i = 2 * vec2<i32>(p.xy) + vec2(k % 2, k / 2);
        let n = around(i);
        s += 0.25 * vec3(at(a, i).x - (n.x - n.y * at(b, i).x) / (h * h), at(a, i).yz);
    }
    return vec4(s, 0.0);
}
/// a: need on the coarsest grid. Out: the average height of the oil.
@fragment fn fs_amount() -> @location(0) vec4<f32> {
    let all = size(a);
    var s = 0.0;
    for (var y = 0; y < all.y; y++) {
        for (var x = 0; x < all.x; x++) { s += at(a, vec2(x, y)).z; }
    }
    return vec4(s / f32(all.x * all.y));
}
/// a: pressure, b: what the coarser level adds to it.
@fragment fn fs_finer(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4(at(a, vec2<i32>(p.xy)).x + soft(b, p.xy * 0.5).x);
}
/// Slow whirls that keep the liquid drifting. Mids make them stronger.
fn whirl(x: vec2<f32>) -> f32 {
    let along = vec2(0.05, 0.032) * g.time;
    return noise(x / 190.0 + along, 41) + 0.6 * noise(x / 105.0 - 1.4 * along.yx, 42);
}
fn stir(x: vec2<f32>, room: f32) -> vec2<f32> {
    let slope = vec2(whirl(x + vec2(4.0, 0.0)) - whirl(x - vec2(4.0, 0.0)), whirl(x + vec2(0.0, 4.0)) - whirl(x - vec2(0.0, 4.0))) / 8.0;
    // As much flows in as out, whatever the room is.
    return vec2(slope.y, -slope.x) * (900.0 + 5200.0 * g.music.z) / room;
}
/// a: state, b: pressure.
@fragment fn fs_flow(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let m = at(a, i); let o = press_at(b, i);
    let e = at(a, i + vec2(1, 0)); let w = at(a, i - vec2(1, 0));
    let s = at(a, i + vec2(0, 1)); let n = at(a, i - vec2(0, 1));
    let x = between(m.y, e.y) * (pull(m, e) - (press_at(b, i + vec2(1, 0)) - o) / 2.0)
        + between(m.y, w.y) * (pull(w, m) - (o - press_at(b, i - vec2(1, 0))) / 2.0);
    let y = between(m.y, s.y) * (pull(m, s) - (press_at(b, i + vec2(0, 1)) - o) / 2.0)
        + between(m.y, n.y) * (pull(n, m) - (o - press_at(b, i - vec2(0, 1))) / 2.0);
    return vec4(0.5 * vec2(x, y) + stir(p.xy * 2.0, m.z), 0.0, 0.0);
}

// ---- Oil
/// a: oil, b: flow.
@fragment fn fs_carry(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let halfway = p.xy - 0.5 * g.step * soft(b, p.xy * 0.5).xy;
    let origin = p.xy - g.step * soft(b, halfway * 0.5).xy;
    // More water comes in from outside.
    if (any(origin < vec2(0.0)) || any(origin > FINE)) { return vec4(0.0); }
    return vec4(clamp(sharp(a, origin).x, 0.0, 1.0));
}
fn edge_flow(i: vec2<i32>, dir: vec2<i32>) -> f32 {
    let x = at(a, i).x;
    let y = at(a, i + dir).x;
    // Which way the edge faces comes from the blurred oil. From the oil itself, single specks would stay.
    let q = (vec2<f32>(i) + 0.5 + 0.5 * vec2<f32>(dir)) * 0.5;
    let n = vec2(soft(b, q + vec2(1.0, 0.0)).x - soft(b, q - vec2(1.0, 0.0)).x, soft(b, q + vec2(0.0, 1.0)).x - soft(b, q - vec2(0.0, 1.0)).x);
    let m = 0.5 * (x + y);
    return (y - x) - SHARP * m * (1.0 - m) * dot(n, vec2<f32>(dir)) / (length(n) + 4e-3);
}
/// Keeps the edge of the oil equally sharp, without adding or taking oil.
@fragment fn fs_sharpen(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    let change = edge_flow(i, vec2(1, 0)) - edge_flow(i - vec2(1, 0), vec2(1, 0))
        + edge_flow(i, vec2(0, 1)) - edge_flow(i - vec2(0, 1), vec2(0, 1));
    return vec4(at(a, i).x + 0.2 * change);
}

// ---- Light
// ---- Bubbles: clear spots that the oil carries along. They don't push it, so the fingers stay as they are.
const BUBBLES = 240;
fn bubble_size(i: i32, grown: f32, room: f32) -> f32 {
    let h = hash(vec2(i, 7), 61).x;
    return (5.5 + 13.0 * h * h * h) * smoothstep(0.0, 1.0, grown) * clamp(g.bubbles - f32(i), 0.0, 1.0) * sqrt(0.8 / room);
}
/// a: list of x, y, how grown it is and how often it started anew. b: flow, c: oil blurred.
@fragment fn fs_bubbles(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = i32(p.x);
    var q = at(a, vec2(i, 0));
    if (q.z <= 0.0) {
        let place = FINE * (0.05 + 0.9 * hash(vec2(i, i32(q.w)), 51));
        let fits = soft(c, place * 0.5).x > 0.95;
        // At the very start they are all there already.
        return vec4(place, select(0.0, select(0.01, 1.0, g.time < 0.01), fits), q.w + 1.0);
    }
    let room = bowl(q.xy, g.now);
    let mine = bubble_size(i, q.z, room);
    var shove = vec2(0.0);
    for (var j = 0; j < BUBBLES; j++) {
        let o = at(a, vec2(j, 0));
        if (j == i || o.z <= 0.0) { continue; }
        let away = q.xy - o.xy;
        let far = length(away) + 1e-3;
        shove += away / far * max(mine + bubble_size(j, o.z, room) + 9.0 - far, 0.0);
    }
    let place = q.xy + g.step * soft(b, q.xy * 0.5).xy + 8.0 * g.step * shove;
    let inside = smoothstep(0.70, 0.92, soft(c, place * 0.5).x);
    return vec4(place, clamp(q.z + g.step * mix(-5.0, 0.7, inside), 0.0, 1.0), q.w);
}
struct Spot { @builtin(position) p: vec4<f32>, @location(0) at: vec2<f32>, @location(1) size: f32, @location(2) lit: f32 }
/// a: list of bubbles.
@vertex fn vs_bubble(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Spot {
    let q = textureLoad(a, vec2(i32(i), 0), 0);
    let size = bubble_size(i32(i), q.z, bowl(q.xy, g.now));
    // Some light up, and then others.
    let h = hash(vec2(i32(i), 9), 62);
    let lit = smoothstep(0.1, 0.7, sin(g.time * (1.1 + h.x) + 6.2832 * h.y));
    let corner = vec2(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    let to = (q.xy + corner * (size + 2.0)) / FINE * 2.0 - 1.0;
    return Spot(vec4(to.x, -to.y, 0.0, select(0.0, 1.0, size > 0.8)), corner * (size + 2.0), size, lit);
}
@fragment fn fs_bubble(s: Spot) -> @location(0) vec4<f32> {
    let far = length(s.at);
    return vec4(smoothstep(1.0, -1.0, far - s.size), s.lit * smoothstep(s.size, 0.3 * s.size, far), 0.0, 1.0);
}
/// a: oil, b: where bubbles are. Out: the oil that light has to get through.
@fragment fn fs_wet(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(p.xy);
    return vec4(smoothstep(0.22, 0.78, at(a, i).x) * (1.0 - at(b, i).x));
}

// ---- Split lamps
fn press_glow(x: vec2<f32>, wide: f32) -> f32 {
    let away = (x - g.now.xy * FINE) / wide;
    return exp(-dot(away, away)) * smoothstep(0.85, 0.42, g.now.z);
}
fn turned(v: vec2<f32>, angle: f32) -> vec2<f32> {
    return vec2(v.x * cos(angle) - v.y * sin(angle), v.x * sin(angle) + v.y * cos(angle));
}

/// Three lamps, a third of the color circle apart, which slowly goes around. Together they are always
/// the same warm white.
fn lamp_color(i: i32) -> vec3<f32> {
    let hue = f32(i) / 3.0 + 0.02 + g.time / 80.0;
    let c = 0.5 + 0.5 * cos(6.2832 * (hue - vec3(0.0, 0.3333, 0.6667)));
    return c * c * c * vec3(1.0, 0.84, 0.74) * 1.067;
}
/// Oil in the way of a lamp, `reach` cells off. The further off, the softer.
/// a: wet, b: wet blurred, c: wet blurred wide.
fn shadow(x: vec2<f32>, off: vec2<f32>) -> f32 {
    var s = 0.0;
    for (var i = 0; i < 4; i++) {
        let step_ = off * (0.88 + 0.04 * f32(i));
        let blur_ = 0.09 * max(length(step_) - 9.0, 0.0);
        let y = x - step_;
        let near = soft(b, y * 0.5).x;
        if (blur_ < 4.5) { s += mix(soft(a, y).x, near, blur_ / 4.5); }
        else { s += mix(near, soft(c, y * 0.25).x, min((blur_ - 4.5) / 6.0, 1.0)); }
    }
    return 0.25 * s;
}
/// How deep the shadow is at x, around 1. Deep beside the oil and in the middle of a shape, thin far out
/// and at the rim. c: wet blurred wide.
fn depth(x: vec2<f32>, off: vec2<f32>) -> f32 {
    var near = 0.0;
    for (var i = 0; i < 3; i++) { near += soft(c, (x - off * (0.12 + 0.27 * f32(i))) * 0.25).x / 3.0; }
    let dome = smoothstep(0.35, 1.0, soft(c, (x - off) * 0.25).x);
    return (0.22 + 1.05 * near) * (0.45 + 0.95 * dome);
}
/// a: wet, b: wet blurred, c: wet blurred wide, d: where bubbles are, and which light up.
fn split_lamps(x: vec2<f32>) -> vec3<f32> {
    let middle = 0.5 * FINE;
    let room = bowl(x, g.now);
    let apart = 52.0 * max(room - 0.40, 0.0);
    // Oil is uneven, so some of it glows more.
    let uneven = 1.0 + 0.35 * noise(x / 120.0 + 0.04 * g.time, 71) + 0.15 * noise(x / 47.0, 72);
    let ruby = exp(-vec3(0.42, 3.0, 2.1) * pow(room, 1.4) * uneven);
    // Within the oil its dye glows. Outside of it there is only its shadow, which holds back every color.
    let through = mix(vec3(0.05 + 0.5 * smoothstep(0.7, 0.4, room)), ruby, smoothstep(0.15, 0.6, soft(c, x * 0.25).x));
    let lean = vec2(soft(b, (x + vec2(3.0, 0.0)) * 0.5).x - soft(b, (x - vec2(3.0, 0.0)) * 0.5).x,
        soft(b, (x + vec2(0.0, 3.0)) * 0.5).x - soft(b, (x - vec2(0.0, 3.0)) * 0.5).x);
    // Exactly none while pressed.
    let lifted = smoothstep(0.55, 0.95, g.now.z);
    var light = vec3(0.0);
    for (var i = 0; i < 3; i++) {
        let dir = turned(vec2(1.0, 0.0), 2.0944 * f32(i) + 0.5 + 0.10 * g.time);
        // Every lamp has its own pool of light, and shadows fall away from it.
        let from_lamp = x - middle - dir * vec2(300.0, 170.0);
        let pool = 0.62 + 0.62 * exp(-dot(from_lamp, from_lamp) / (2.0 * 330.0 * 330.0));
        let off = apart * (0.8 * -dir + from_lamp / 620.0);
        let dark = shadow(x, off);
        // The edge of the oil is a lens. It catches the lamp on one side.
        let glint = 0.55 * max(dot(lean, dir), 0.0) * smoothstep(0.42, 0.9, room);
        light += lamp_color(i) * pool * (mix(vec3(1.0), pow(through, vec3(mix(1.0, depth(x, off), lifted))), dark) + glint);
    }
    let r = (x - middle) / vec2(520.0, 340.0);
    let lamp = exp(-dot(r, r));
    let glass = exp(-vec3(0.02, 0.10, 0.20) * pow(room, 1.5) - vec3(0.05, 0.62, 1.25) * dot(r, r) * 0.55);
    // Light that the liquid scatters lies over everything, also over the oil.
    let haze = vec3(1.0, 0.50, 0.17) * (0.015 + 0.10 * lamp);
    return 0.88 * light * glass * (0.46 + 1.05 * lamp) * (1.0 + 0.7 * press_glow(x, 260.0)) + haze
        + soft(d, x).y * g.music.w * vec3(1.5, 1.35, 1.0);
}

@fragment fn fs_show(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    // The part of the grid that is shown is 1088 x 612 cells.
    let x = 0.5 * FINE + (p.xy - vec2(960.0, 540.0)) * (1088.0 / 1920.0);
    let shown = 1.0 - exp(-1.9 * split_lamps(x));
    // A trace of noise, or smooth light would show steps.
    let grain = (hash(vec2<i32>(p.xy), 91).x + hash(vec2<i32>(p.xy), 92).x - 1.0) / 255.0;
    return vec4(pow(shown, vec3(1.0 / 1.9)) + grain, 1.0);
}
