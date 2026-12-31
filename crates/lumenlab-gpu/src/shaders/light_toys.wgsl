// Poi Flowers and Whip Dance: long exposures of glowing balls and strands of light. `light_toys.rs` stores where
// they were, `poi.rs` and `whip.rs` say how they move. Light adds up in the film, and `fs_show` turns it into a picture. `random.wgsl` comes after this.

// Matches `ToyUniformsRaw` in `light_toys.rs`.
struct U {
    size: vec2<f32>,
    // Seconds since the newest stored moment, and seconds that light lasts.
    since: f32,
    window: f32,
    // The row of the newest moment, how many moments are drawn, and of how many balls or
    // strands.
    head: u32,
    pieces: u32,
    lights: u32,
    // Moments since the newest shape of the whips that stays.
    echo: u32,
    // Seconds between two moments, how bright strands are, and how much light spreads.
    dt: f32,
    gain: f32,
    glow: f32,
    unused: f32,
};
@group(0) @binding(0) var<uniform> u: U;
// One row for each moment. Each ball has three places in it: its hand, itself, and its turn, which way it
// winds and how much of it is there. The first two have a hue and a brightness packed in w. Each strand has
// NODES places, from its point outward, with the same in w.
@group(0) @binding(1) var places: texture_2d<f32>;
@group(1) @binding(0) var smooth_: sampler;
@group(1) @binding(1) var pic_a: texture_2d<f32>;
@group(1) @binding(2) var pic_b: texture_2d<f32>;
@group(1) @binding(3) var pic_c: texture_2d<f32>;

// Places of each ball and of each strand in one moment.
const PARTS: u32 = 3u;
const NODES: u32 = 16u;
// Moments between two shapes of the whips that stay in the picture.
const ECHO: u32 = 13u;

// The camera looks straight at the middle of the stage, from this many meters away.
const AWAY: f32 = 4.3;
const ZOOM: f32 = 1.55;

/// To the picture: 1 high, the middle at 0. z is how large a meter is there.
fn project(p: vec3<f32>) -> vec3<f32> {
    let s = ZOOM / max(AWAY - p.z, 0.3);
    return vec3<f32>(p.xy * s, s);
}
fn on_screen(p: vec2<f32>) -> vec4<f32> {
    return vec4<f32>(p.x * 2.0 * u.size.y / u.size.x, p.y * 2.0, 0.0, 1.0);
}

/// The colors of an LED: strong, with short changes between them.
fn led(hue: f32) -> vec3<f32> {
    let h = fract(hue) * 6.0;
    let step = floor(h) + smoothstep(0.30, 0.70, fract(h));
    let c = clamp(abs((step + vec3<f32>(0.0, 4.0, 2.0)) % 6.0 - 3.0) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
    return c * c * vec3<f32>(1.0, 0.80, 1.15) + vec3<f32>(0.012, 0.012, 0.02);
}

fn place(back: u32, lane: u32) -> vec4<f32> {
    let rows = textureDimensions(places).y;
    return textureLoad(places, vec2<u32>(lane, (u.head + rows - back) % rows), 0);
}
/// How much is left of light this many seconds old. The oldest goes out softly.
fn left(age: f32) -> f32 {
    let a = clamp(age / u.window, 0.0, 1.0);
    return (1.0 - a) * (1.0 - a * a);
}

/// A place on the smooth curve through p1 and p2, and its direction.
struct Curve { p: vec3<f32>, d: vec3<f32> };
fn curve(p0: vec3<f32>, p1: vec3<f32>, p2: vec3<f32>, p3: vec3<f32>, f: f32) -> Curve {
    let m1 = 0.5 * (p2 - p0);
    let m2 = 0.5 * (p3 - p1);
    let f2 = f * f;
    let f3 = f2 * f;
    var c: Curve;
    c.p = p1 * (2.0 * f3 - 3.0 * f2 + 1.0) + m1 * (f3 - 2.0 * f2 + f) + p2 * (3.0 * f2 - 2.0 * f3) + m2 * (f3 - f2);
    c.d = p1 * (6.0 * f2 - 6.0 * f) + m1 * (3.0 * f2 - 4.0 * f + 1.0) + p2 * (6.0 * f - 6.0 * f2) + m2 * (3.0 * f2 - 2.0 * f);
    return c;
}
/// Along (0 to 1) and across (-1 or 1) for a corner of a piece.
fn corner(v: u32) -> vec2<f32> {
    let c = v % 6u;
    return vec2<f32>(select(0.0, 1.0, c == 1u || c == 2u || c == 4u), select(-1.0, 1.0, c == 2u || c == 4u || c == 5u));
}
/// How far out of focus this is, in heights of the picture. Sharp around the middle of the stage.
fn blur(size: f32) -> f32 {
    return 0.020 * max(abs(size / (ZOOM / 4.3) - 1.0) - 0.10, 0.0);
}

struct Line {
    @builtin(position) at: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) across: f32,
    // How far this is from the start and from the end of the piece, in widths of the line there.
    @location(2) ends: vec2<f32>,
};

/// One end of a piece of a line in the picture. `soft` is 1 for a line that is out of focus.
struct End { at: vec2<f32>, normal: vec2<f32>, drawn: f32, soft: f32 };
struct WideEnd { end: End, wide: f32 };
fn end_of(c: Curve, thick: f32) -> WideEnd {
    let here = project(c.p);
    let along = project(c.p + c.d * 0.01).xy - here.xy;
    var e: End;
    e.at = here.xy;
    e.normal = vec2<f32>(-along.y, along.x) / max(length(along), 1e-7);
    let wide = thick * here.z / 0.36;
    // Never thinner than a pixel, but then as much fainter.
    e.drawn = max(wide, 0.75 / u.size.y) + blur(here.z);
    e.soft = smoothstep(0.0030, 0.0055, e.drawn);
    return WideEnd(e, wide);
}
/// A corner of the piece from a to b. Out of focus, light spreads past the ends as far as to the sides. Two
/// pieces that meet fade into each other there and add up to one line. With square ends, a light that
/// turns back leaves a block, and one that turns fast leaves shards.
fn piece(a: End, b: End, k: vec2<f32>) -> Line {
    let whole = b.at - a.at;
    let long = length(whole);
    let e_is_b = k.x > 0.5;
    let at = select(a.at, b.at, e_is_b);
    let normal = select(a.normal, b.normal, e_is_b);
    let drawn = select(a.drawn, b.drawn, e_is_b);
    let soft = select(a.soft, b.soft, e_is_b);
    var dir = vec2<f32>(a.normal.y, -a.normal.x);
    if long > 1e-6 { dir = whole / long; }
    let straight = vec2<f32>(-dir.y, dir.x);
    let mixed = mix(normal, straight, soft);
    let side = mixed / max(length(mixed), 1e-6);
    // Out of focus the faint rim is left out, as it costs the most.
    let rim = mix(2.0, 1.75, soft);
    let p = at + side * k.y * drawn * rim + dir * (k.x * 2.0 - 1.0) * drawn * soft * rim;
    let from_a = dot(p - a.at, dir);
    var out: Line;
    out.at = on_screen(p);
    out.across = mix(k.y * rim, dot(p - at, straight) / drawn, soft);
    out.ends = vec2<f32>(
        select(9.0, from_a / max(a.drawn * a.soft, 1e-5), a.soft > 0.01),
        select(9.0, (long - from_a) / max(b.drawn * b.soft, 1e-5), b.soft > 0.01),
    );
    return out;
}

/// How much of a piece shines here: all of it in the middle, half at an end, nothing far outside. `sharp`
/// fits it to the shape across.
fn shines(ends: vec2<f32>, sharp: f32) -> f32 {
    let e = sign(ends) * sqrt(1.0 - exp(-sharp * ends * ends));
    return max(0.5 * (e.x + e.y), 0.0);
}

/// The path of one light through time.
@vertex
fn vs_tip(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Line {
    let back = i % u.pieces;
    let which = i / u.pieces;
    let strand = which % u.lights;
    // Light that has gone out costs nothing.
    if f32(back) * u.dt > u.window { return Line(); }
    let inner = which / u.lights;
    // The tips shine. A second light is farther in and fainter.
    var node = NODES - 1u;
    if inner == 1u { node = 6u + cell_bits(vec2<i32>(i32(strand), 3), 5) % 8u; }
    let lane = strand * NODES + node;
    let p1 = place(back + 1u, lane);
    let k = corner(v);
    let q0 = place(back, lane).xyz;
    let q2 = place(back + 2u, lane).xyz;
    let q3 = place(back + 3u, lane).xyz;
    let own = cell_random(vec2<i32>(i32(strand), i32(inner)), 11);
    let thick = 0.0011 + 0.0018 * own.x * own.x;
    var from_ = f32(v / 6u) / 2.0;
    var to = from_ + 0.5;
    // Out of focus, and where the light hardly moved, one piece is enough.
    let seen_1 = project(p1.xyz);
    let seen_2 = project(q2);
    let is_short = distance(seen_1.xy, seen_2.xy) < 0.006;
    if is_short || (blur(seen_1.z) > 0.0055 && blur(seen_2.z) > 0.0055) {
        if v >= 6u { return Line(); }
        to = 1.0;
    }
    let a = end_of(curve(q0, p1.xyz, q2, q3, from_), thick);
    let b = end_of(curve(q0, p1.xyz, q2, q3, to), thick);
    let f = select(from_, to, k.x > 0.5);
    let c = curve(q0, p1.xyz, q2, q3, f);
    let fast = length(project(c.p + c.d * 0.01).xy - project(c.p).xy) / 0.01 / u.dt; // heights a second
    let wide = select(a.wide, b.wide, k.x > 0.5);
    let drawn = select(a.end.drawn, b.end.drawn, k.x > 0.5);
    // A light that moves fast has less time for each place.
    var light = 1.0 / (fast + 0.6);
    let age = (f32(back) + 1.0 + f) * u.dt + u.since;
    light *= left(age) * smoothstep(0.0, 0.08, age) * wide / drawn;
    // A light that stands still has no direction to draw a line in.
    light *= smoothstep(0.05, 0.50, fast);
    light *= mix(0.20, 2.2, own.y * own.y * own.y) * u.gain * select(1.0, 0.35, inner == 1u);
    var out = piece(a.end, b.end, k);
    out.color = led(fract(p1.w) / 0.99) * light * floor(p1.w) / 255.0;
    return out;
}

// The strands themselves, from the point where they all start to their tips: as they are now, and as they
// were at moments that stay in the picture until they fade.
@vertex
fn vs_strand(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Line {
    let along_ = NODES - 1u;
    let node = i % along_;
    let strand = (i / along_) % u.lights;
    let echo = i / along_ / u.lights;
    var back = 0u;
    if echo > 0u { back = u.echo + (echo - 1u) * ECHO; }
    var out: Line;
    if back > u.pieces || f32(back) * u.dt > u.window { return out; }
    let lane = strand * NODES;
    let k = corner(v);
    let from_ = f32(v / 6u) / 3.0;
    let f = from_ + k.x / 3.0;
    let q0 = place(back, lane + max(node, 1u) - 1u).xyz;
    let q1 = place(back, lane + node).xyz;
    let q2 = place(back, lane + node + 1u).xyz;
    let q3 = place(back, lane + min(node + 2u, along_)).xyz;
    let own = cell_random(vec2<i32>(i32(strand), 7), 12);
    let reach = (f32(node) + f) / f32(along_);
    // Thin out toward the tip, like a hair.
    let thick = (0.0010 + 0.0022 * own.x * own.x) * mix(vec2<f32>(1.25), vec2<f32>(0.45), (f32(node) + from_ + vec2<f32>(0.0, 1.0 / 3.0)) / f32(along_));
    let a = end_of(curve(q0, q1, q2, q3, from_), thick.x);
    let b = end_of(curve(q0, q1, q2, q3, from_ + 1.0 / 3.0), thick.y);
    let wide = select(a.wide, b.wide, k.x > 0.5);
    let drawn = select(a.end.drawn, b.end.drawn, k.x > 0.5);
    let age = f32(back) * u.dt + u.since;
    // Brighter than this, hits of the bass come close to the limit for flashing.
    var light = 0.42;
    if echo > 0u { light = 0.15 * left(age) * smoothstep(0.0, 0.12, age); }
    light *= mix(0.25, 1.7, own.y * own.y) * u.gain * wide / drawn;
    // All strands meet in the point, which would burn out. They come up out of nothing there.
    light *= smoothstep(0.0, 0.5, reach);
    out = piece(a.end, b.end, k);
    light *= mix(floor(place(back, lane + node).w), floor(place(back, lane + node + 1u).w), f) / 255.0;
    // Light runs outward along the strand, so the color changes on the way.
    out.color = led(fract(place(back, lane).w) / 0.99 - 0.20 * reach) * light;
    return out;
}
@fragment
fn fs_line(in: Line) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color * exp(-in.across * in.across * 1.4) * 2.2 * shines(in.ends, 1.78), 1.0);
}

// The ribbon of a poi: a glowing ball with many small lights in it, which turns while it flies. So the
// ribbon is a body of soft light with fine lines wound around it.
struct Ribbon {
    @builtin(position) at: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) across: f32,
    @location(2) @interpolate(flat) body: f32,
    @location(3) ends: vec2<f32>,
};
/// How tightly the path turns at this moment, for a ribbon that is `half` as wide: 0 for hardly, 1 where flat
/// pieces would fold.
fn tight(back: u32, lane: u32, half: f32) -> f32 {
    let b = project(place(back, lane).xyz).xy;
    let d1 = b - project(place(back - 1u, lane).xyz).xy;
    let d2 = project(place(back + 1u, lane).xyz).xy - b;
    let angle = abs(atan2(d1.x * d2.y - d1.y * d2.x, dot(d1, d2)));
    return smoothstep(0.45, 0.80, angle * half * 2.0 / max(length(d1) + length(d2), 1e-5));
}
@vertex
fn vs_ribbon(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Ribbon {
    let back = i % u.pieces;
    let which = i / u.pieces;
    let who = which % u.lights;
    let fine = which / u.lights; // 0 is the body
    let lane = who * PARTS + 1u;
    // Light that has gone out costs nothing.
    if f32(back) * u.dt > u.window { return Ribbon(); }
    let s1 = place(back + 1u, lane + 1u);
    let s2 = place(back + 2u, lane + 1u);
    if s1.z + s2.z <= 0.0 { return Ribbon(); }
    let k = corner(v);
    let from_ = f32(v / 6u) / 2.0;
    let q0 = place(back, lane).xyz;
    let p1 = place(back + 1u, lane);
    let p2 = place(back + 2u, lane);
    let q3 = place(back + 3u, lane).xyz;
    let n = f32(fine);
    let own = cell_random(vec2<i32>(i32(fine), i32(who)), 21);
    var turn = s2.x - s1.x;
    // It runs back in time, and starts again at 628.3.
    if turn > 300.0 { turn -= 628.31853; }
    let turns = vec2<f32>(tight(back + 1u, lane, 0.05), tight(back + 2u, lane, 0.05));
    var both: array<End, 2>;
    var color = vec3<f32>(0.0);
    for (var e = 0u; e < 2u; e++) {
        let f = from_ + 0.5 * f32(e);
        let c = curve(q0, p1.xyz, p2.xyz, q3, f);
        let here = project(c.p);
        let along = (project(c.p + c.d * 0.01).xy - here.xy) / 0.01;
        let fast = length(along) / u.dt;
        let normal = vec2<f32>(-along.y, along.x) / max(length(along), 1e-7);
        let age = (f32(back) + 1.0 + f) * u.dt + u.since;
        let old = clamp(age / u.window, 0.0, 1.0);
        // The film sees a slow ball longer, so it spreads there.
        let radius = 0.062 * here.z * mix(1.0, 0.40, old) * (0.80 + 0.45 / (1.0 + fast));
        let on = mix(floor(p1.w), floor(p2.w), f) / 255.0;
        let light = left(age) * (0.55 + 1.1 / (0.8 + fast)) * select(on, 0.06 + 0.94 * on, fine > 0u) * smoothstep(0.03, 0.30, fast) * mix(s1.z, s2.z, f);
        let hue = fract(p1.w) / 0.99;
        var end: End;
        end.at = here.xy;
        end.normal = normal;
        end.soft = mix(turns.x, turns.y, f);
        var tone: vec3<f32>;
        if fine == 0u {
            let drawn = radius * 1.9 + blur(here.z);
            end.drawn = 0.5 * drawn;
            tone = led(hue) * light * radius * 1.9 / drawn;
        } else {
            let spin = (s1.x + turn * f) * s1.y * mix(0.6, 1.4, floor(own.x * 3.0) / 2.0) + n * 2.399;
            end.at += normal * sin(spin) * mix(0.35, 1.0, sqrt(own.y)) * radius;
            let front = 0.5 + 0.5 * cos(spin);
            let wide = mix(0.0008, 0.0020, own.x) * here.z / 0.36;
            end.drawn = max(wide, 0.75 / u.size.y) + blur(here.z) * 0.8;
            tone = mix(led(hue + 0.05 * (own.y - 0.5)), vec3<f32>(1.0), 0.10) * light * front * front * 1.9 * wide / end.drawn;
        }
        both[e] = end;
        if (k.x > 0.5) == (e == 1u) { color = tone; }
    }
    // Soft ends of less than a pixel would leave dots.
    for (var e = 0u; e < 2u; e++) {
        both[e].soft = select(0.0, both[e].soft, both[e].soft * both[e].drawn * u.size.y > 1.5);
    }
    let line = piece(both[0], both[1], k);
    var out: Ribbon;
    out.at = line.at;
    out.across = line.across;
    out.ends = line.ends;
    out.body = select(0.0, 1.0, fine == 0u);
    out.color = color;
    return out;
}
@fragment
fn fs_ribbon(in: Ribbon) -> @location(0) vec4<f32> {
    let a = in.across;
    if in.body < 0.5 { return vec4<f32>(in.color * exp(-a * a * 1.4) * shines(in.ends, 1.78), 1.0); }
    let x = 0.5 * a;
    let glow = pow(1.0 - min(x * x, 1.0), 3.0) * shines(in.ends, 1.15);
    let hot = exp(-x * x * 38.0) * shines(in.ends, 12.0);
    let most = max(in.color.r, max(in.color.g, in.color.b));
    return vec4<f32>(in.color * glow * 0.62 + mix(in.color, vec3<f32>(most), 0.45) * hot * 0.9, 1.0);
}

// The ball itself, at the newest end of its ribbon.
@vertex
fn vs_ball(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Orb {
    let lane = i * PARTS + 1u;
    let p = place(1u, lane);
    let here = project(p.xyz);
    let k = vec2<f32>(corner(v).x * 2.0 - 1.0, corner(v).y);
    var out: Orb;
    out.p = k * 3.0;
    out.at = on_screen(here.xy + out.p * (0.062 * here.z + blur(here.z)));
    out.color = led(fract(p.w) / 0.99) * (0.25 + 0.75 * floor(p.w) / 255.0) * place(1u, lane + 1u).z;
    return out;
}
struct Orb { @builtin(position) at: vec4<f32>, @location(0) p: vec2<f32>, @location(1) color: vec3<f32> };
@fragment
fn fs_ball(in: Orb) -> @location(0) vec4<f32> {
    let r = length(in.p);
    let body = 1.0 - smoothstep(0.75, 1.08, r);
    let halo = max(1.0 - r / 3.0, 0.0);
    let most = max(in.color.r, max(in.color.g, in.color.b));
    let core = exp(-r * r * 3.0);
    return vec4<f32>(in.color * (body * 0.9 + halo * halo * halo * 0.35) + mix(in.color, vec3<f32>(most), 0.6) * core * 3.0, 1.0);
}

// The veil: what the cord sweeps over between two moments, brightest at the ball.
struct Veil { @builtin(position) at: vec4<f32>, @location(0) color: vec3<f32>, @location(1) reach: f32 };
@vertex
fn vs_veil(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Veil {
    let pieces = u.pieces / 2u;
    let back = (i % pieces) * 2u;
    if f32(back) * u.dt > u.window { return Veil(); }
    let later = back + select(0u, 2u, v == 1u || v == 2u || v == 4u);
    let outer = select(0u, 1u, v == 2u || v == 4u || v == 5u);
    let lane = i / pieces * PARTS + outer;
    let p = place(later, lane);
    let here = project(p.xyz);
    let fast = length(project(place(later + 1u, lane).xyz).xy - here.xy) / u.dt;
    let age = f32(later) * u.dt + u.since;
    let there = place(later, lane - outer + 2u).z;
    var out: Veil;
    out.at = on_screen(here.xy);
    out.color = led(fract(p.w) / 0.99) * left(age) * smoothstep(0.0, 0.1, age) * 0.04 / (fast + 1.0) * there;
    out.reach = f32(outer);
    return out;
}
@fragment
fn fs_veil(in: Veil) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color * in.reach * in.reach, 1.0);
}

// What the strands sweep over between two moments.
@vertex
fn vs_sheet(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Veil {
    let pieces = u.pieces / 2u;
    let back = (i % pieces) * 2u;
    let which = i / pieces;
    let node = 1u + which % (NODES - 2u);
    let strand = which / (NODES - 2u) * 4u;
    if f32(back) * u.dt > u.window { return Veil(); }
    let later = back + select(0u, 2u, v == 1u || v == 2u || v == 4u);
    let outer = select(0u, 1u, v == 2u || v == 4u || v == 5u);
    let lane = strand * NODES + node + outer;
    let p = place(later, lane);
    let here = project(p.xyz);
    let fast = length(project(place(later + 1u, lane).xyz).xy - here.xy) / u.dt;
    let age = f32(later) * u.dt + u.since;
    let amount = 0.085 / (fast + 0.6) * floor(p.w) / 255.0 * u.gain;
    var out: Veil;
    out.at = on_screen(here.xy);
    out.color = led(fract(p.w) / 0.99) * left(age) * smoothstep(0.0, 0.1, age) * amount;
    out.reach = f32(node + outer) / f32(NODES - 1u);
    return out;
}

@vertex
fn vs_all(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

fn down_at(uv: vec2<f32>) -> vec3<f32> {
    // A thousand times brighter than white would only flicker.
    return min(textureSampleLevel(pic_a, smooth_, uv, 0.0).rgb, vec3<f32>(12.0));
}
@fragment
fn fs_down(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let from_ = vec2<f32>(textureDimensions(pic_a));
    let into = max(floor(from_ * 0.5), vec2<f32>(1.0));
    // The first step can be from any size to 540 high.
    let high = select(into.y, 540.0, from_.y > 540.5);
    let size = vec2<f32>(high * from_.x / from_.y, high);
    let uv = at.xy / size;
    let e = 0.5 / size;
    let c = down_at(uv + e * vec2<f32>(1.0, 1.0)) + down_at(uv + e * vec2<f32>(-1.0, 1.0))
        + down_at(uv + e * vec2<f32>(1.0, -1.0)) + down_at(uv - e);
    return vec4<f32>(c * 0.25, 1.0);
}
@fragment
fn fs_up(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let from_ = vec2<f32>(textureDimensions(pic_a));
    let uv = at.xy / (from_ * 2.0);
    let e = 1.0 / from_;
    var c = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = f32((2 - abs(x)) * (2 - abs(y))) / 16.0;
            c += textureSampleLevel(pic_a, smooth_, uv + vec2<f32>(f32(x), f32(y)) * e, 0.0).rgb * w;
        }
    }
    return vec4<f32>(c * 0.85, 1.0);
}

@fragment
fn fs_show(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = at.xy / u.size;
    let film = textureLoad(pic_a, vec2<i32>(at.xy), 0).rgb + textureSampleLevel(pic_c, smooth_, uv, 0.0).rgb;
    let glow = textureSampleLevel(pic_b, smooth_, uv, 0.0).rgb;
    var c = film + glow * u.glow;
    // Where too much light falls, it spills into the other colors and burns to white.
    let most = max(c.r, max(c.g, c.b));
    c += max(most - 1.25, 0.0) * 0.26;
    c = 1.0 - exp(-c * 1.5);
    c = pow(c, vec3<f32>(1.0 / 1.9));
    c = c * c * (1.6 - 0.6 * c);
    let noise = grain_cell(vec2<i32>(at.xy), 1) / 255.0;
    return vec4<f32>(c + noise, 1.0);
}
