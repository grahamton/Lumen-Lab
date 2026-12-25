// Ink Channels: flat, wet ink in a black liquid. How it moves on and how it is drawn (`ink.rs`).
// Places are in cells of the stored pictures, y down.
//
// What is stored between two steps, each 960 x 540:
// - ink: where ink is, 1 or -1. It pulls together close by and pushes apart further away.
// - parts_a, parts_b: how much there is of the eight inks of a palette, without the first one, as they
//   are 1 together. The flow carries them. The last number is how much ink there was.
// - silk: x: slow thickness, y: stains, z: fine mottling. The flow carries them and they blur.
// And a list of single bubbles and specks:
// - spots: x, y, age from 0 to 1, and a random number that decides everything else about it.
// - tints: x: which ink, y: how strong.

struct InkUniforms {
    /// Clock in seconds, and in steps.
    time: f32,
    step: f32,
    /// How far the clock is on the way to the next step. Slow motion would jerk without it.
    ahead: f32,
    /// Pixels of the drawn picture for each cell.
    pixels: f32,
    /// Complexity and Detail, 0 to 100.
    settings: vec2<f32>,
    unused: vec2<f32>,
    /// Kick, bass, mids, highs, 0 to 1.
    music: vec4<f32>,
    /// The palette. Squares, as light adds up in squares, so that mixes stay bright.
    inks: array<vec4<f32>, 8>,
}

@group(0) @binding(0) var<uniform> g: InkUniforms;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var ink: texture_2d<f32>;
@group(0) @binding(3) var spots: texture_2d<f32>;
@group(0) @binding(4) var tints: texture_2d<f32>;
@group(0) @binding(5) var parts_a: texture_2d<f32>;
@group(0) @binding(6) var parts_b: texture_2d<f32>;
@group(0) @binding(7) var silk: texture_2d<f32>;
/// The ink, each blurred twice as far as the one before.
@group(0) @binding(8) var l0: texture_2d<f32>;
@group(0) @binding(9) var l1: texture_2d<f32>;
@group(0) @binding(10) var l2: texture_2d<f32>;
@group(0) @binding(11) var l3: texture_2d<f32>;
/// What a blur reads.
@group(0) @binding(12) var src: texture_2d<f32>;
@group(0) @binding(13) var flow: texture_2d<f32>;
/// Which ink belongs where.
@group(0) @binding(14) var map_a: texture_2d<f32>;
@group(0) @binding(15) var map_b: texture_2d<f32>;
/// Where bubbles are, so that they keep apart.
@group(0) @binding(16) var room: texture_2d<f32>;

const SIZE = vec2<f32>(960.0, 540.0);

/// Amounts of the eight inks without the first, and one more number in `b.w`.
struct Parts {
    @location(0) a: vec4<f32>,
    @location(1) b: vec4<f32>,
}

@vertex fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u), 0.0, 1.0);
}
fn hash(c: vec2<i32>, s: i32) -> vec4<f32> {
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u) ^ (bitcast<u32>(s) * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    let k = (h ^ 0x9e3779b9u) * 0x85ebca6bu;
    let k2 = k ^ (k >> 13u);
    return vec4<f32>(f32(h >> 16u), f32(h & 0xffffu), f32(k2 >> 16u), f32(k2 & 0xffffu)) / 65536.0;
}
fn noise(p: vec2<f32>, s: i32) -> f32 {
    let c = vec2<i32>(floor(p));
    let f = fract(p);
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let a = mix(hash(c, s).x, hash(c + vec2<i32>(1, 0), s).x, w.x);
    let b = mix(hash(c + vec2<i32>(0, 1), s).x, hash(c + vec2<i32>(1, 1), s).x, w.x);
    return 2.0 * mix(a, b, w.y) - 1.0;
}
fn tap(t: texture_2d<f32>, x: vec2<f32>) -> vec4<f32> { return textureSampleLevel(t, smp, x / SIZE, 0.0); }

// Sharp sampling, so that color stays crisp however often it is carried on.
fn crisp(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(t));
    let x = uv * size;
    let c = floor(x - 0.5) + 0.5;
    let f = x - c;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let a = (c - 1.0) / size;
    let m = (c + w2 / w12) / size;
    let b = (c + 2.0) / size;
    let mid = textureSampleLevel(t, smp, m, 0.0);
    let sum = textureSampleLevel(t, smp, vec2<f32>(m.x, a.y), 0.0) * w12.x * w0.y
        + textureSampleLevel(t, smp, vec2<f32>(a.x, m.y), 0.0) * w0.x * w12.y + mid * w12.x * w12.y
        + textureSampleLevel(t, smp, vec2<f32>(b.x, m.y), 0.0) * w3.x * w12.y
        + textureSampleLevel(t, smp, vec2<f32>(m.x, b.y), 0.0) * w12.x * w3.y;
    return sum / (w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y);
}
// Soft sampling, for small spots.
fn smooth_tap(t: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(t));
    let x = uv * size - 0.5;
    let i = floor(x);
    let f = x - i;
    let c = 1.0 - f;
    let w0 = c * c * c / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let a = (i - 0.5 + w1 / (w0 + w1)) / size;
    let b = (i + 1.5 + w3 / (w2 + w3)) / size;
    let k = w0 + w1;
    return mix(mix(textureSampleLevel(t, smp, b, 0.0), textureSampleLevel(t, smp, vec2<f32>(a.x, b.y), 0.0), k.x),
        mix(textureSampleLevel(t, smp, vec2<f32>(b.x, a.y), 0.0), textureSampleLevel(t, smp, a, 0.0), k.x), k.y);
}

/// More Complexity makes everything smaller. 35 is as designed, as in the look Ink Wells.
fn finer() -> f32 {
    return (g.settings.x - 35.0) * 0.02;
}

/// How large shapes are here: 0 small, 1 blobs, 2 wide channels.
fn size_at(x: vec2<f32>) -> f32 {
    let p = x / 540.0;
    let here = 1.2 + 1.35 * noise(p * 2.6 + vec2<f32>(g.time * 0.006, 3.0), 3) - 1.1 * finer();
    return clamp(here, clamp(0.45 - 0.45 * finer(), 0.0, 1.1), clamp(1.9 - 0.9 * finer(), 0.9, 2.0));
}
/// What the bass does here: above 0 the ink swells, below 0 it gets thin and pinches off. It differs
/// along each channel, so the picture as a whole never pumps.
fn beat_at(x: vec2<f32>) -> f32 {
    let p = x / 62.0;
    let drift = vec2<f32>(0.11, -0.07) * g.time;
    return g.music.y * clamp(0.12 + 2.0 * noise(p + drift, 71), -0.8, 1.0);
}
/// Ink above 0, black below.
fn ink_at(x: vec2<f32>) -> f32 {
    return calm_ink_at(x) + 0.36 * beat_at(x);
}
/// The same without the bass.
fn calm_ink_at(x: vec2<f32>) -> f32 {
    let s = size_at(x);
    let a = mix(tap(l0, x).x, tap(l1, x).x, min(s, 1.0));
    return mix(a, tap(l2, x).x, 0.6 * max(s - 1.0, 0.0)) + 0.5;
}
/// How far a step carries something at a place where there is this much ink.
fn carry(x: vec2<f32>, q: f32) -> vec2<f32> {
    let f = tap(flow, x);
    return f.xy + f.zw * smoothstep(0.0, 0.3, q);
}

// --- Where ink is.

@fragment fn fs_seed_ink(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(noise(p.xy / 14.0, 1), 0.0, 0.0, 1.0);
}
@fragment fn fs_ink(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let x = p.xy;
    let u = crisp(ink, (x - tap(flow, x).xy) / SIZE).x;
    let s = size_at(x);
    let a = tap(l0, x).x;
    let b = tap(l1, x).x;
    let c = tap(l2, x).x;
    let d = tap(l3, x).x;
    let pull = mix(mix(a - b, b - c, min(s, 1.0)), c - d, max(s - 1.0, 0.0));
    // Less than 0 leaves round drops, around 0 a maze. Detail 50 is as designed.
    let maze = (g.settings.y - 50.0) * 0.02;
    let lean = -0.085 + 0.09 * maze + 0.1 * noise(x / 150.0 + vec2<f32>(7.0, g.time * 0.01), 4)
        + 0.2 * beat_at(x);
    return vec4<f32>(clamp(u + 0.09 * (tanh(6.0 * (pull + lean)) - u), -1.0, 1.0), 0.0, 0.0, 1.0);
}

fn blur(uv: vec2<f32>, dir: vec2<f32>) -> vec4<f32> {
    var sum = 0.0;
    var all = 0.0;
    for (var i = -7; i <= 7; i++) {
        let w = exp(-f32(i * i) / 13.5);
        all += w;
        sum += w * textureSampleLevel(src, smp, uv + f32(i) * dir, 0.0).x;
    }
    return vec4<f32>(sum / all, 0.0, 0.0, 1.0);
}
// The across pass is already as small as its target, and reads the larger picture before it.
@fragment fn fs_across(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let from_size = vec2<f32>(textureDimensions(src));
    let size = from_size * 0.5;
    return blur(p.xy / size, vec2<f32>(1.0 / size.x, 0.0));
}
@fragment fn fs_across_full(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return blur(p.xy / SIZE, vec2<f32>(1.0 / SIZE.x, 0.0));
}
@fragment fn fs_down(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(src));
    return blur(p.xy / size, vec2<f32>(0.0, 1.0 / size.y));
}

/// Hills that the flow goes around, so that ink never piles up or runs out.
fn stream(p: vec2<f32>) -> vec2<f32> {
    let t = g.time;
    // Turned against each other. On one grid, they would squeeze colors into straight lines.
    let a = vec2<f32>(0.819 * p.x - 0.574 * p.y, 0.574 * p.x + 0.819 * p.y);
    let b = vec2<f32>(0.342 * p.x + 0.940 * p.y, -0.940 * p.x + 0.342 * p.y);
    return vec2<f32>(22.0 * noise(p * 2.1 + vec2<f32>(0.03 * t, -0.02 * t), 11) + 6.0 * noise(p * 5.0 - vec2<f32>(0.04 * t, 0.03 * t), 12),
        7.5 * noise(a * 9.0 + vec2<f32>(-0.05 * t, 0.06 * t), 13) + 2.4 * noise(b * 21.0 + vec2<f32>(0.07 * t, 0.05 * t), 14));
}
/// Cells for each step. xy moves everything, zw also stirs the color inside the ink.
@fragment fn fs_flow(@builtin(position) q: vec4<f32>) -> @location(0) vec4<f32> {
    let p = q.xy * 4.0 / 540.0;
    let h = 0.004;
    let dx = stream(p + vec2<f32>(h, 0.0)) - stream(p - vec2<f32>(h, 0.0));
    let dy = stream(p + vec2<f32>(0.0, h)) - stream(p - vec2<f32>(0.0, h));
    return vec4<f32>(dy.x, -dx.x, dy.y, -dx.y) / (2.0 * h) / 540.0
        * (1.0 + g.music.z * vec4<f32>(0.9, 0.9, 1.8, 1.8)); // The mids stir.
}

// --- Color.

fn only(i: i32, w: f32) -> Parts {
    return Parts(
        select(vec4<f32>(0.0), vec4<f32>(1.0), vec4<i32>(1, 2, 3, 4) == vec4<i32>(i)),
        vec4<f32>(select(vec3<f32>(0.0), vec3<f32>(1.0), vec3<i32>(5, 6, 7) == vec3<i32>(i)), w),
    );
}
fn blend(p: Parts, q: Parts, t: f32) -> Parts {
    return Parts(mix(p.a, q.a, t), mix(p.b, q.b, t));
}
/// The color of a mix, in squares.
fn color_of(p: Parts) -> vec3<f32> {
    let first = max(1.0 - dot(p.a, vec4<f32>(1.0)) - dot(p.b.xyz, vec3<f32>(1.0)), 0.0);
    return first * g.inks[0].rgb + p.a.x * g.inks[1].rgb + p.a.y * g.inks[2].rgb + p.a.z * g.inks[3].rgb
        + p.a.w * g.inks[4].rgb + p.b.x * g.inks[5].rgb + p.b.y * g.inks[6].rgb + p.b.z * g.inks[7].rgb;
}
fn map_at(x: vec2<f32>) -> Parts {
    return Parts(tap(map_a, x), tap(map_b, x));
}

/// Which ink belongs at a place. Neighbors share one, and a few come from the next area.
fn ink_of(x: vec2<f32>) -> i32 {
    var at = array<vec2<f32>, 16>(
        vec2<f32>(0.06, 0.05), vec2<f32>(0.38, 0.02), vec2<f32>(0.10, 0.30), vec2<f32>(0.30, 0.14),
        vec2<f32>(0.52, 0.16), vec2<f32>(0.70, 0.30), vec2<f32>(0.76, 0.66), vec2<f32>(0.24, 0.62),
        vec2<f32>(0.50, 0.48), vec2<f32>(0.57, 0.85), vec2<f32>(0.90, 0.58), vec2<f32>(0.95, 0.20),
        vec2<f32>(0.83, 0.20), vec2<f32>(0.10, 0.74), vec2<f32>(0.10, 0.95), vec2<f32>(0.68, 0.50));
    var kind = array<i32, 16>(0, 1, 2, 2, 1, 3, 4, 5, 5, 5, 6, 6, 7, 7, 0, 2);
    let p = x / SIZE;
    let bend = 0.05 * vec2<f32>(noise(p * 7.0 + 0.01 * g.time, 21), noise(p * 7.0 + 9.0, 22));
    let patch_of = vec2<i32>(floor((x + 30.0 * vec2<f32>(noise(x / 60.0, 23), noise(x / 60.0, 24))) / 85.0));
    var best = 9.0;
    var pick = 0;
    for (var i = 0; i < 16; i++) {
        let d = distance((p + bend - at[i]) * vec2<f32>(1.5, 1.0), vec2<f32>(0.0)) + 0.17 * hash(patch_of, 40 + i).x;
        if (d < best) { best = d; pick = i; }
    }
    return kind[pick];
}
@fragment fn fs_map(@builtin(position) p: vec4<f32>) -> Parts {
    return only(ink_of(p.xy * 4.0), 0.0);
}

@fragment fn fs_seed_parts(@builtin(position) p: vec4<f32>) -> Parts {
    return map_at(p.xy);
}
@fragment fn fs_parts(@builtin(position) p: vec4<f32>) -> Parts {
    let x = p.xy;
    let q = ink_at(x);
    let back = x - carry(x, q);
    var c = Parts(crisp(parts_a, back / SIZE), crisp(parts_b, back / SIZE));
    // Color passes on inside the ink only. The black takes the color of the ink beside it, for when
    // that grows.
    var near = Parts(vec4<f32>(0.0), vec4<f32>(0.0));
    var all = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0) * (0.7 + 0.8 * (g.step % 4.0));
        let b = tap(parts_b, back + o);
        let w = smoothstep(-0.05, 0.15, b.w) + 0.0005;
        near.a += w * tap(parts_a, back + o);
        near.b += w * b;
        all += w;
    }
    c = blend(c, Parts(near.a / all, near.b / all), mix(0.35, 0.014 + 0.03 * g.music.z, smoothstep(-0.05, 0.1, q)));
    // Now and then a soft drop of another color falls in, which the flow draws out.
    let turn = i32(floor(g.step / 90.0));
    let cell = floor(x / 110.0);
    let h = hash(vec2<i32>(cell), 60 + turn);
    let off = x - (cell + 0.25 + 0.5 * h.xy) * 110.0;
    let drop = (1.0 - smoothstep(0.2, 1.0, length(off) / (6.0 + 14.0 * h.z))) * step(h.w, 0.3) * step(g.step % 90.0, 30.0);
    let aside = (hash(vec2<i32>(cell), 90 + turn).xy - 0.5) * 300.0;
    c = blend(c, map_at(x + aside), 0.05 * drop * smoothstep(0.0, 0.3, q));
    // Without this slow pull toward the map, one color wins after a while.
    c = blend(c, map_at(x), 0.0022);
    return Parts(clamp(c.a, vec4<f32>(0.0), vec4<f32>(1.0)), vec4<f32>(clamp(c.b.xyz, vec3<f32>(0.0), vec3<f32>(1.0)), q));
}

/// Back from squares, and never gray.
fn vivid(squares: vec3<f32>) -> vec3<f32> {
    let c = sqrt(max(squares, vec3<f32>(0.0)));
    let light = dot(c, vec3<f32>(0.3, 0.55, 0.15));
    let most = max(c.r, max(c.g, c.b));
    let gray = 1.0 - (most - min(c.r, min(c.g, c.b))) / max(most, 0.01);
    return clamp(light + (c - light) * (0.98 + 0.7 * gray), vec3<f32>(0.0), vec3<f32>(1.0));
}

// --- Stains and thickness. New ones soak in slowly, the flow smears the old ones and they blur.
@fragment fn fs_silk(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let x = p.xy;
    let back = x - carry(x, tap(parts_b, x).w);
    let near = 0.25 * (tap(silk, back + vec2<f32>(1.0, 0.0)) + tap(silk, back - vec2<f32>(1.0, 0.0)) + tap(silk, back + vec2<f32>(0.0, 1.0)) + tap(silk, back - vec2<f32>(0.0, 1.0)));
    let old = mix(crisp(silk, back / SIZE), near, 0.05).xyz;
    let y = x + vec2<f32>(1.1, -0.8) * g.time;
    let fresh = vec3<f32>(clouds(y, 200), 0.6 * noise(y / 5.0, 220) + 0.6 * noise(y / 2.6, 221));
    let soak = select(vec3<f32>(0.004, 0.004, 0.012), vec3<f32>(1.0), g.step < 1.0);
    return vec4<f32>(clamp(mix(old, fresh, soak), vec3<f32>(-2.0), vec3<f32>(2.0)), 0.0);
}
// Soft clouds that the flow has bent. x: slow thickness, y: stains, both about -1 to 1.
fn clouds(y: vec2<f32>, s: i32) -> vec2<f32> {
    let bend = vec2<f32>(noise(y / 40.0, s), noise(y / 40.0 + 7.0, s + 1));
    let slow = 0.75 * noise(y / 46.0 + 0.6 * bend, s + 2) + 0.45 * noise(y / 21.0 + 0.9 * bend, s + 3);
    let stain = 0.7 * noise(y / 17.0 + 1.5 * bend, s + 4) + 0.45 * noise(y / 7.5 + 1.8 * bend, s + 5) + 0.15 * noise(y / 3.2 + bend, s + 6);
    return vec2<f32>(slow, stain);
}
// Ink that gets thinner over black: deeper in color first, then dark.
fn sink(c: vec3<f32>, thick: f32) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.004)), vec3<f32>(1.0 + 1.1 * (1.0 - thick))) * mix(0.3, 1.0, thick);
}

// --- Single bubbles and specks.
const LIST = vec2<i32>(128, 64);
// The first rows are bubbles, the others specks.
fn is_bubble(i: vec2<i32>) -> bool { return i.y < 22; }
fn full_radius(i: vec2<i32>, seed: f32) -> f32 {
    let h = hash(i, i32(seed * 65536.0) + 7);
    if (is_bubble(i)) {
        // Many small ones, some middling, a few large.
        if (h.x < 0.70) { return 1.0 + 1.7 * h.y * h.y; }
        if (h.x < 0.93) { return 2.8 + 2.4 * h.y; }
        return 5.5 + 5.0 * h.y;
    }
    if (h.x < 0.915) { return 0.35 + 0.5 * h.y; }
    if (h.x < 0.986) { return 0.95 + 0.8 * h.y; }
    return 1.8 + 1.3 * h.y;
}
fn radius(i: vec2<i32>, s: vec4<f32>) -> f32 {
    if (s.z >= 1.0) { return 0.0; }
    let q = ink_at(s.xy);
    let grown = smoothstep(0.0, 0.07, s.z) * (1.0 - smoothstep(0.9, 1.0, s.z));
    let r = full_radius(i, s.w) * grown;
    // No larger than there is room for.
    if (is_bubble(i)) { return min(r, max(-q * 15.0 - 1.2 + 6.0 * smoothstep(0.45, 0.8, -tap(l2, s.xy).x), 0.0)); }
    return min(r, max(q * 14.0 - 0.5, 0.0));
}
struct Spot { @location(0) at: vec4<f32>, @location(1) tint: vec4<f32> }
@fragment fn fs_spots_start(@builtin(position) p: vec4<f32>) -> Spot { return Spot(vec4<f32>(0.0, 0.0, 2.0, 0.0), vec4<f32>(0.0)); }
@fragment fn fs_spots(@builtin(position) p: vec4<f32>) -> Spot {
    let i = vec2<i32>(p.xy);
    var s = textureLoad(spots, i, 0);
    var tint = textureLoad(tints, i, 0);
    let bubble = is_bubble(i);
    if (s.z >= 1.0) {
        // Look for a new place. Loose groups, with nothing in between.
        let h = hash(i, i32(g.step));
        let h2 = hash(i, i32(g.step) + 77777);
        let x = h.xy * SIZE;
        let q = ink_at(x);
        let drift = vec2<f32>(0.012 * g.time, -0.009 * g.time);
        var ok = false;
        var drips = false;
        if (bubble) {
            let group = smoothstep(0.02, 0.5, noise(x / 95.0 + drift, 41) + 0.45 * noise(x / 34.0 - drift, 42));
            ok = q < -0.2 && h.z < group && tap(room, x).x < 0.04;
            // The bass shakes drops off the ink, in the color of that ink.
            drips = !ok && q < -0.12 && q > -0.45 && h.z < 0.5 * smoothstep(0.35, 0.9, g.music.y) && tap(room, x).x < 0.04;
            ok = ok || drips;
        } else {
            let group = smoothstep(0.0, 0.75, noise((x + 22.0 * vec2<f32>(noise(x / 31.0, 45), noise(x / 31.0, 46))) / 80.0 - drift, 43) + 0.6 * noise(x / 22.0 + drift, 44));
            ok = q > 0.1 && h.z < 0.4 * group + 0.07;
        }
        if (ok) {
            s = vec4<f32>(x, select(select(0.0, 0.03, drips), 0.9 * h2.x, g.step < 300.0), h.w);
            let a = 6.2832 * h2.y;
            let far = select(select(60.0, 230.0, h2.z > 0.45), 15.0, drips);
            tint = vec4<f32>(f32(ink_of(x + far * vec2<f32>(cos(a), sin(a)))), 0.35 + 0.65 * h2.w, 0.0, 0.0);
        }
        return Spot(s, tint);
    }
    let q = ink_at(s.xy);
    let r = full_radius(i, s.w);
    var go = carry(s.xy, q);
    let e = 2.5;
        let slope = vec2<f32>(ink_at(s.xy + vec2<f32>(e, 0.0)) - ink_at(s.xy - vec2<f32>(e, 0.0)), ink_at(s.xy + vec2<f32>(0.0, e)) - ink_at(s.xy - vec2<f32>(0.0, e))) / (2.0 * e);
    if (!bubble) {
        // Each keeps its own distance from the edge and wanders a little, so that they never line up.
        let own = 0.05 + 0.4 * fract(s.w * 113.3);
        let way = 6.2832 * noise(vec2<f32>(g.step / 50.0, s.w * 4000.0), 47) * 2.0;
        go += slope * 0.9 * (1.0 - smoothstep(own - 0.05, own, q)) + 0.07 * vec2<f32>(cos(way), sin(way));
    }
    if (bubble) {
        let crowd = vec2<f32>(tap(room, s.xy + vec2<f32>(e, 0.0)).x - tap(room, s.xy - vec2<f32>(e, 0.0)).x, tap(room, s.xy + vec2<f32>(0.0, e)).x - tap(room, s.xy - vec2<f32>(0.0, e)).x) / (2.0 * e);
        // Away from the ink when it comes too close, and away from each other.
        let push = -slope * 3.5 * smoothstep(-(r + 2.5) / 15.0, 0.0, q) - crowd * 3.0;
        go += push * min(1.0, 0.5 / max(length(push), 0.001));
    }
    s = vec4<f32>(s.xy + go, s.z + 1.0 / (60.0 * (select(5.0, 14.0, bubble) + select(9.0, 36.0, bubble) * fract(s.w * 91.7))), s.w);
    // Ink that swells over a spot for a beat only hides it.
    let calm = calm_ink_at(s.xy);
    let lost = select((calm < 0.02), (calm > -0.05), bubble) || any(s.xy < vec2<f32>(-12.0)) || any(s.xy > SIZE + 12.0);
    if (lost) { s.z = 2.0; }
    return Spot(s, tint);
}

struct Quad {
    @builtin(position) pos: vec4<f32>,
    @location(0) at: vec2<f32>,
    @location(1) @interpolate(flat) i: vec2<i32>,
    @location(2) @interpolate(flat) r: f32,
    @location(3) @interpolate(flat) tint: vec4<f32>,
    @location(4) @interpolate(flat) turn: vec4<f32>,
}
fn quad(v: u32, n: u32, wide: f32) -> Quad {
    let i = vec2<i32>(i32(n) % LIST.x, i32(n) / LIST.x);
    var s = textureLoad(spots, i, 0);
    let r = radius(i, s);
    s = vec4<f32>(s.xy + g.ahead * carry(s.xy, ink_at(s.xy)), s.zw);
    let corner = vec2<f32>(f32(v & 1u), f32((v >> 1u) & 1u)) * 2.0 - 1.0;
    let half = select(0.0, r * 1.25 + wide, r > 0.12);
    let x = s.xy + corner * half;
    var o: Quad;
    o.pos = vec4<f32>(x.x / SIZE.x * 2.0 - 1.0, 1.0 - x.y / SIZE.y * 2.0, 0.0, 1.0);
    let a = 6.2832 * fract(s.w * 37.3);
    o.at = corner * half;
    o.i = i;
    o.r = r;
    let tint = textureLoad(tints, i, 0);
    o.tint = vec4<f32>(vivid(g.inks[i32(tint.x + 0.5)].rgb), tint.y);
    o.turn = vec4<f32>(cos(a), sin(a), 1.0 + 0.22 * fract(s.w * 53.1), s.w);
    return o;
}
@vertex fn vs_spot(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Quad { return quad(v, n, 2.2); }
@vertex fn vs_room(@builtin(vertex_index) v: u32, @builtin(instance_index) n: u32) -> Quad { return quad(v, n, 6.0); }
@fragment fn fs_room(o: Quad) -> @location(0) vec4<f32> {
    // Each bubble wants another distance, so that they do not line up like beads.
    let wide = o.r * 1.35 + 0.8 + 3.5 * fract(o.turn.w * 71.9);
    return vec4<f32>(max(1.0 - length(o.at) / wide, 0.0), 0.0, 0.0, 1.0);
}
@fragment fn fs_spot(o: Quad) -> @location(0) vec4<f32> {
    let along = vec2<f32>(dot(o.at, o.turn.xy) / o.turn.z, dot(o.at, vec2<f32>(-o.turn.y, o.turn.x)) * sqrt(o.turn.z));
    let d = length(along);
    let t = d / max(o.r, 0.01);
    let q = ink_at(o.pos.xy / g.pixels - g.ahead * carry(o.pos.xy / g.pixels, 0.0));
    let seed = o.turn.w;
    let a = fract(seed * 191.3);
    let b = fract(seed * 367.9);
    if (!is_bubble(o.i)) {
        // Some are sharp and black, others blurred and half sunk in the ink.
        let soft = mix(0.45, 1.1, a * a);
        let dark = max(mix(0.45, 0.92, b), 0.97 * smoothstep(0.8, 1.3, o.r));
        let core = dark * (1.0 - smoothstep(o.r - soft * 0.6, o.r + soft, d));
        let halo = 0.24 * dark * (1.0 - smoothstep(o.r * 0.6, o.r + 1.9, d));
        let within = smoothstep(0.02, 0.2, q);
        let ring = 0.17 * step(0.88, a) * smoothstep(0.6, 0.9, dark) * smoothstep(0.7, 1.0, o.r) * smoothstep(0.1, 0.5, d - o.r) * (1.0 - smoothstep(0.6, 1.4, d - o.r));
        let cover = max(core, halo);
        return vec4<f32>(mix(vec3<f32>(0.03, 0.015, 0.025), vec3<f32>(0.85, 0.9, 0.9), ring / max(cover + ring, 0.001)), min(cover + ring, 1.0) * within);
    }
    let away = smoothstep(0.0, 0.12, -q);
    // Rare tiny glints, like dust in the liquid.
    if (o.r < 1.7 && a < 0.05) { return vec4<f32>(mix(vec3<f32>(1.0, 0.8, 0.45), vec3<f32>(0.85, 0.95, 1.0), b), 0.8 * away * (1.0 - smoothstep(0.2, 0.75, d))); }
    // The light falls from one side for all of them, more on some than on others.
    let side = dot(o.at / max(o.r, 0.01), vec2<f32>(-0.5, -0.86));
    let small = 1.0 - smoothstep(1.5, 4.0, o.r);
    let soft = mix(0.35, 0.3 + 0.28 * o.r, b * (1.0 - 0.6 * small));
    let cover = 1.0 - smoothstep(o.r - soft, o.r + 0.35, d);
    if (o.r > 2.2 && a > 0.74) {
        // Smoky and nearly black, seen by a faint arc of light.
        let smoke = 0.035 + 0.05 * b + 0.03 * noise(o.at / 5.5 + seed * 90.0, 61);
        let arc = 0.3 * smoothstep(0.72, 0.9, t) * (1.0 - smoothstep(0.92, 1.05, t)) * smoothstep(0.25, 0.95, side);
        return vec4<f32>(vec3<f32>(1.0, 0.97, 1.05) * smoke + mix(vec3<f32>(0.9), o.tint.rgb, 0.3) * arc, away * (1.0 - smoothstep(o.r - 0.5, o.r + 0.35, d)));
    }
    let cloud = noise(o.at / (0.9 * o.r + 0.6) + seed * 70.0, 62) * (1.0 - small);
    let thick = clamp((1.0 - smoothstep(0.35, 1.05, t)) * 0.75 + 0.3 + 0.22 * side + 0.35 * cloud, 0.0, 1.0);
    var c = sink(o.tint.rgb, thick) * mix(0.55, 1.05, o.tint.a);
    // The highs make tiny ones sparkle, each in its own time.
    let own = pow(0.5 + 0.5 * sin(g.time * (8.0 + 9.0 * a) + seed * 900.0), 3.0) * step(b, 0.7);
    let spark = min(1.6 * g.music.w, 1.0) * own * (1.0 - smoothstep(2.4, 3.8, o.r));
    c = mix(c, mix(vec3<f32>(1.0), o.tint.rgb, 0.12), spark * (1.0 - smoothstep(0.5, 1.2, t)));
    // And a small glow around it.
    let glow = 0.6 * spark * (1.0 - smoothstep(0.6 * o.r, 1.2 * o.r + 1.9, d));
    let all = max(cover, glow);
    return vec4<f32>(mix(mix(o.tint.rgb, vec3<f32>(1.0), 0.35), c, cover / max(all, 0.001)), all * away);
}

@fragment fn fs_show(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let to = p.xy / g.pixels;
    let x = to - g.ahead * carry(to, ink_at(to));
    let q = ink_at(x);
    let base = vivid(color_of(Parts(crisp(parts_a, x / SIZE), crisp(parts_b, x / SIZE))));
    let m = smooth_tap(silk, x / SIZE).xyz * vec3<f32>(1.35, 1.9, 2.6);

    // How the edge ends changes from place to place: almost sharp here, a long thin fade there.
    let place = smoothstep(-0.55, 0.65, noise(x / 38.0 + 0.01 * g.time, 52) + 0.35 * noise(x / 13.0, 53));
    let soft = mix(0.03, 0.2, place * place);
    let fade = mix(0.1, 0.5, place);
    let inside = smoothstep(-0.3 * soft - 0.012, soft, q);
    // Thickness: thin at the edge, and slow hills and hollows inside.
    let edge = 1.0 - exp(-max(q + 0.03, 0.0) / fade * 2.6);
    let thick = clamp(edge * (0.93 + 0.52 * m.x), 0.0, 1.25);
    var c = sink(base, min(thick, 1.0));
    // Where it is thickest, light comes through.
    c = mix(c, 1.0 - (1.0 - c) * (1.0 - 0.45 * base), smoothstep(0.85, 1.2, thick));
    // Stains, with plain ink between them.
    let some = smoothstep(-0.05, 0.45, noise(x / 85.0 + 0.008 * g.time, 51)) * edge;
    c = mix(c, c * c * 0.8 + 0.08 * c, some * 0.75 * smoothstep(0.05, 0.6, -m.y));
    c = mix(c, mix(c, vec3<f32>(1.0, 0.95, 0.92), 0.36), some * smoothstep(0.12, 0.7, m.y));
    // Faint mottling, stronger where there are stains: deeper in color, not just darker.
    c = pow(max(c, vec3<f32>(0.002)), vec3<f32>(1.0 - 0.3 * clamp(m.z, -1.0, 1.0) * (0.3 + 0.7 * some)));

    // The black: a trace of the ink in the liquid beside it, and here and there a wet line that catches light.
    let slope = vec2<f32>(dpdx(q), dpdy(q));
    let facing = dot(normalize(slope + 1e-6), vec2<f32>(0.5, 0.86));
    let shine = smoothstep(0.15, 0.5, noise(x / 30.0, 54) + 0.5 * noise(x / 9.0, 55)) * smoothstep(0.1, 0.9, abs(facing));
    let line_at = -0.17 - 0.09 * noise(x / 26.0, 56);
    let wide = max(length(slope) * 1.1, 0.008);
    let wet = shine * (1.0 - smoothstep(0.3 * wide, 1.6 * wide, abs(q - line_at)));
    let glint = shine * smoothstep(0.7, 0.85, noise(x / 3.4, 57)) * (1.0 - smoothstep(wide, 2.5 * wide, abs(q - line_at)));
    let black = vec3<f32>(0.012, 0.01, 0.018) + base * base * 0.05 * smoothstep(-0.25, 0.0, q) * place
        + vec3<f32>(0.12, 0.12, 0.14) * wet + vec3<f32>(0.5, 0.48, 0.45) * glint * wet;
    return vec4<f32>(clamp(mix(black, c, inside), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
