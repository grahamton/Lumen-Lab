// How Ice Dye melts. A pile of ice with dye powder on it: the powder dissolves, runs down the ice and
// mixes with its neighbors, while pieces melt away and new ones take their place.
// rgb: how much of the three dyes of the palette is here, so that another palette shows at once.
// a: how far the warm hand (the mouse) has melted the ice here.

/// How long a large piece of ice lasts, in seconds of the pattern clock.
const LIFE: f32 = 52.0;

struct Ice {
    /// 0 at the bottom of the bowl, about 1 on top of the pile.
    height: f32,
    /// How it rises, for each picture height.
    slope: vec2<f32>,
    /// 0 when it is new, 1 when it is gone.
    age: f32,
    middle: vec2<f32>,
    /// Which piece it is.
    id: vec2<i32>,
    seed: i32,
}

fn melting() -> f32 {
    return g.settings.y * 0.01;
}

/// Lays the pieces of one size on the pile. Each stands loosely in its own square.
fn lay(pile: Ice, u: vec2<f32>, size: f32, low: f32, life: f32, seed: i32) -> Ice {
    var top = pile;
    let q = u / size;
    let near = vec2<i32>(floor(q));
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let cell = near + vec2<i32>(x, y);
            let first = cell_random(cell, seed);
            let lived = g.time / life + first.x;
            let round = i32(floor(lived));
            let age = fract(lived);
            // Every new piece has another shape and place.
            let salt = seed + 16 * round;
            let place = cell_random(cell, salt + 1);
            let shape = cell_random(cell, salt + 2);
            let cut = cell_random(cell, salt + 3);
            let level = cell_random(cell, salt + 4);

            // It freezes quickly and then melts slowly.
            let left = smoothstep(0.0, 0.07, age) * (1.0 - smoothstep(0.3, 1.0, age) * (0.75 + 0.25 * age));
            let heave = 1.0 + 0.04 * g.music.y * (0.4 + 0.6 * first.y);
            let radius = (0.66 + 0.24 * shape.x) * sqrt(max(left, 0.0)) * heave * (1.08 - 0.26 * melting());
            let away = q - (vec2<f32>(cell) + 0.5 + 0.55 * (place - 0.5));
            if (radius < 0.03 || dot(away, away) > 2.1 * radius * radius) {
                continue;
            }
            // An uneven shard with six sides, longer than wide.
            let angle = shape.y * 6.2831853;
            let along = vec2<f32>(cos(angle), sin(angle));
            let long = 1.0 + 0.5 * cut.x;
            let d = vec2<f32>(dot(away, along) / long, dot(away, vec2<f32>(-along.y, along.x)) * long) / radius;
            let sides = vec3<f32>(d.x, 0.5 * d.x + 0.8660254 * d.y, 0.5 * d.x - 0.8660254 * d.y);
            let reach = 0.62 + 0.42 * fract(vec3<f32>(cut.x, cut.y, level.x) * 7.31 + step(vec3<f32>(0.0), sides) * 0.47);
            let s = sides / reach;
            let s2 = s * s;
            let s5 = s2 * s2 * s;
            let sum = dot(s5, s) + 1e-6;
            let edge = pow(sum, 1.0 / 6.0);
            if (edge >= 1.0) {
                continue;
            }
            // Flat on top, tilted, with shoulders that round off.
            let e4 = edge * edge * edge * edge;
            let tilt = (cut - 0.5) * 0.36;
            let thick = 0.32 * sqrt(max(left, 0.0));
            let height = low + 0.34 * level.y + thick * (1.0 - e4) + dot(d, tilt) - 0.18 * (1.0 - left);
            if (height > top.height) {
                let ds = s5 / reach * (edge / sum);
                let dd = vec2<f32>(ds.x + 0.5 * (ds.y + ds.z), 0.8660254 * (ds.y - ds.z));
                let to_d = -4.0 * thick * edge * edge * edge * dd + tilt;
                let scaled = vec2<f32>(to_d.x / long, to_d.y * long) / (radius * size);
                let slope = scaled.x * along + scaled.y * vec2<f32>(-along.y, along.x);
                top = Ice(height, slope, age, (vec2<f32>(cell) + 0.5) * size, cell, salt);
            }
        }
    }
    return top;
}

fn ice_at(u: vec2<f32>) -> Ice {
    // Rough outlines, as if broken with a hammer.
    let rough = vec2<f32>(grain_noise(u * 17.0, 41), grain_noise(u * 17.0, 42)) * 0.012
        + vec2<f32>(grain_noise(u * 48.0, 43), grain_noise(u * 48.0, 44)) * 0.006;
    let size = mix(0.6, 0.17, sqrt(g.settings.x * 0.01));
    let at = u + rough * (size / 0.3);
    var ice = Ice(0.0, vec2<f32>(0.0), 0.5, u, vec2<i32>(0), 0);
    ice = lay(ice, at + 0.37 * size, size * 0.56, 0.02, LIFE * 0.6, 1000);
    ice = lay(ice, at, size, 0.3, LIFE, 5000);
    return ice;
}

/// How much powder lies on the ice. x: in clumps, y: as fine dust.
fn powder_at(u: vec2<f32>, ice: Ice) -> vec2<f32> {
    if (ice.seed == 0) {
        // The melted water at the bottom is full of dye.
        return vec2<f32>(0.0, 0.8);
    }
    let some = cell_random(ice.id, ice.seed + 5);
    let gone = mix(0.85, 0.45, melting());
    let there = smoothstep(0.05, 0.12, ice.age) * (1.0 - smoothstep(0.25 * gone, gone, ice.age));
    let wide = grain_noise(u * 11.0, ice.seed + 6);
    let lumps = 0.7 * grain_noise(u * 38.0, ice.seed + 7) + 0.5 * grain_noise(u * 80.0, ice.seed + 10);
    let need = mix(1.4, 0.5, there * step(some.x, 0.7));
    let clumps = smoothstep(need, need + 0.12, wide * 0.7 + lumps * 0.6 + 0.1);
    let dust = smoothstep(-0.25, 0.7, grain_noise(u * 95.0, ice.seed + 8) + 0.5 * wide)
        * smoothstep(0.05, 0.14, ice.age) * (1.0 - smoothstep(0.55, 0.95, ice.age));
    return vec2<f32>(clumps, dust);
}

/// Which dye was strewn here. Much the same over a whole area, with some strays.
fn dye_of(u: vec2<f32>, ice: Ice) -> vec3<f32> {
    let stray = cell_random(ice.id, ice.seed + 9);
    let area = grain_noise(ice.middle * 2.6 + vec2<f32>(0.011, 0.007) * g.time, 51)
        + 0.4 * grain_noise(u * 9.0, ice.seed + 11);
    let pick = clamp(area * 1.2 + 0.5 + 0.6 * (stray.x - 0.5), 0.0, 1.0);
    // Two dyes at most, and mostly one.
    let a = 1.0 - smoothstep(0.28, 0.4, pick);
    let c = smoothstep(0.6, 0.72, pick);
    return vec3<f32>(a, 1.0 - a - c, c);
}

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let u = place_of(pixel, g.size);
    let ice = ice_at(u);
    return vec4<f32>(dye_of(u, ice) * 0.5 * smoothstep(0.05, 0.2, ice.age), 0.0);
}

@fragment
fn fs_step(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pixel.xy);
    let u = place_of(pixel, g.size);
    let ice = ice_at(u);
    let powder = powder_at(u, ice);
    let m = at(i);
    let n = at(i + vec2<i32>(0, -1));
    let s = at(i + vec2<i32>(0, 1));
    let e = at(i + vec2<i32>(1, 0));
    let w = at(i + vec2<i32>(-1, 0));
    let spread = n + s + e + w - 4.0 * m;

    // Water finds its way through some parts of the ice sooner than through others.
    let veins = 1.0 - abs(grain_noise(u * 23.0, 61) + 0.5 * grain_noise(u * 51.0, 62));
    let open = 0.12 + 0.88 * clamp(veins, 0.0, 1.0) * clamp(veins, 0.0, 1.0);
    let pool = 1.0 - smoothstep(0.08, 0.3, ice.height - 0.6 * m.a);
    let warm = (0.25 + 1.5 * melting()) * (1.0 + 1.6 * g.music.y) + 3.0 * m.a;

    // Down the ice, and around in the pools between it. Mids stir everything.
    var flow = -ice.slope * 0.011 * warm * open;
    let stir = 0.006 + 0.05 * g.music.z;
    flow = flow + stir * (0.35 + pool) * vec2<f32>(
        sin(u.y * 13.0 + g.time * 0.31) + 0.6 * sin(u.y * 29.0 - u.x * 11.0 + g.time * 0.23),
        cos(u.x * 12.0 - g.time * 0.27) + 0.6 * cos(u.x * 27.0 + u.y * 13.0 - g.time * 0.19),
    );

    // The warm hand melts the ice and pushes the dye out of the way.
    var heat = m.a + 0.12 * spread.a - 0.004 * m.a;
    if (g.magnet > 0.0) {
        let ends = textureLoad(pointer, vec2<i32>(0), 0);
        let leaps = distance(ends.xy, ends.zw) > 0.35;
        let hand = fold_fluid(select(mix(ends.zw, ends.xy, g.between), ends.xy, leaps)).xy;
        let from_hand = u - hand;
        let d = length(from_hand);
        let near = g.magnet * (1.0 - smoothstep(0.03, 0.18, d));
        heat = heat + 0.06 * max(near - heat, 0.0);
        flow = flow + from_hand / (d + 0.02) * 0.07 * near;
    }

    let speed = length(flow);
    flow = flow * min(1.0, 0.11 / max(speed, 1e-4)) * g.size.y / 60.0;
    let soak = min((0.03 + 0.07 * pool) * (0.5 + warm) * open + 0.5 * dot(flow, flow), 0.22);
    var dye = m.rgb + soak * spread.rgb
        - 0.5 * (flow.x * (e.rgb - w.rgb) + flow.y * (n.rgb - s.rgb));

    // Powder dissolves until the water is full of dye.
    let all = dot(dye, vec3<f32>(1.0));
    let room = max(1.0 - all / (1.0 + 0.8 * powder.x), 0.0);
    dye = dye + dye_of(u, ice) * room * (0.05 * powder.x + 0.022 * powder.y) * (0.6 + 0.5 * warm);
    // New ice is clean, and clean meltwater rinses all of it.
    let new_ice = 1.0 - smoothstep(0.03, 0.1, ice.age);
    dye = dye * (1.0 - 0.03 * new_ice - 0.0016 - 0.012 * m.a);
    return vec4<f32>(clamp(dye, vec3<f32>(0.0), vec3<f32>(2.0)), clamp(heat, 0.0, 1.0));
}

/// The stored picture between its cells.
fn between_cells(place: vec2<f32>) -> vec4<f32> {
    let x = place - 0.5;
    let i = vec2<i32>(floor(x));
    let f = fract(x);
    return mix(
        mix(at(i), at(i + vec2<i32>(1, 0)), f.x),
        mix(at(i + vec2<i32>(0, 1)), at(i + vec2<i32>(1, 1)), f.x),
        f.y,
    );
}

/// Two pictures side by side for the look. Left: the three dyes and the height of the ice. Right: how
/// the ice rises, the clumps of powder, and how new the ice is.
@fragment
fn fs_develop(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let one = g.size * 2.0;
    let is_right = pixel.x > one.x;
    let place = vec2<f32>(pixel.x - select(0.0, one.x, is_right), pixel.y);
    let u = place_of(vec4<f32>(place, 0.0, 1.0), one);
    let ice = ice_at(u);
    let m = between_cells(place * 0.5);
    if (is_right) {
        let powder = powder_at(u, ice).x * (1.0 - smoothstep(0.1, 0.5, m.a));
        return vec4<f32>(ice.slope * (1.0 - 0.7 * m.a), powder, 1.0 - smoothstep(0.0, 0.45, ice.age));
    }
    return vec4<f32>(m.rgb, max(ice.height - 0.8 * m.a, 0.0));
}
