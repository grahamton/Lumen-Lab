// How Ice Dye melts. A pile of ice with dye powder on it: the powder dissolves, runs down the ice and
// mixes with its neighbors, while pieces melt away and new ones take their place.
// rgb: how much of the three dyes of the palette is here, so that another palette shows at once. The
// first two color the ice, and the third one runs down from the powder.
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
    /// How far it reaches from there.
    radius: f32,
    /// Which piece it is.
    id: vec2<i32>,
    seed: i32,
    /// How clearly one piece lies on top: 0 where two of them meet, 1 where there is only one.
    alone: f32,
}

/// Pieces that are being laid. They melt into each other, so that nothing jumps where they meet.
struct Pile {
    /// The highest piece here, and how much it and the next one weigh.
    top: Ice,
    most: f32,
    next: f32,
    /// All of them together.
    weight: f32,
    slope: vec2<f32>,
    age: f32,
}

/// How closely the surface follows the highest piece. Lower makes softer valleys.
const FIRM: f32 = 9.0;

fn melting() -> f32 {
    return g.settings.y * 0.01;
}

/// Lays the pieces of one size on the pile. Each stands loosely in its own square.
fn lay(before: Pile, u: vec2<f32>, size: f32, low: f32, life: f32, seed: i32) -> Pile {
    var pile = before;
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
            let radius = (0.74 + 0.24 * shape.x) * sqrt(max(left, 0.0)) * heave * (1.08 - 0.26 * melting());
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
            // Rounded and tilted, and it runs out softly to nothing at its outline.
            let tilt = (cut - 0.5) * 0.3;
            let full = (low + 0.34 * level.y + 0.32) * sqrt(max(left, 0.0)) + dot(d, tilt);
            let k = clamp((edge - 0.4) / 0.6, 0.0, 1.0);
            let fall = 1.0 - k * k * (3.0 - 2.0 * k);
            let height = max(full, 0.0) * fall;
            let ds = s5 / reach * (edge / sum);
            let dd = vec2<f32>(ds.x + 0.5 * (ds.y + ds.z), 0.8660254 * (ds.y - ds.z));
            let to_d = max(full, 0.0) * -10.0 * k * (1.0 - k) * dd + tilt * fall;
            let scaled = vec2<f32>(to_d.x / long, to_d.y * long) / (radius * size);
            let slope = scaled.x * along + scaled.y * vec2<f32>(-along.y, along.x);

            let grown = exp(FIRM * height);
            let weight = grown - 1.0;
            pile.weight = pile.weight + weight;
            pile.slope = pile.slope + grown * slope;
            pile.age = pile.age + weight * age;
            if (weight > pile.most) {
                pile.next = pile.most;
                pile.most = weight;
                pile.top = Ice(height, slope, age, u - away * size, radius * size, cell, salt, 1.0);
            } else {
                pile.next = max(pile.next, weight);
            }
        }
    }
    return pile;
}

fn ice_at(u: vec2<f32>) -> Ice {
    // Uneven outlines, rounded by the water.
    let rough = vec2<f32>(grain_noise(u * 9.0, 41), grain_noise(u * 9.0, 42)) * 0.02
        + vec2<f32>(grain_noise(u * 23.0, 43), grain_noise(u * 23.0, 44)) * 0.005;
    let size = mix(1.05, 0.27, sqrt(g.settings.x * 0.01));
    let at = u + rough * min(size / 0.4, 1.3);
    let bare = Ice(0.0, vec2<f32>(0.0), 0.5, u, 1.0, vec2<i32>(0), 0, 0.0);
    var pile = Pile(bare, 0.0, 0.0, 0.0, vec2<f32>(0.0), 0.0);
    pile = lay(pile, at + 0.37 * size, size * 0.62, 0.02, LIFE * 0.6, 1000);
    pile = lay(pile, at, size, 0.3, LIFE, 5000);
    var ice = pile.top;
    ice.height = log(1.0 + pile.weight) / FIRM;
    ice.slope = pile.slope / (1.0 + pile.weight);
    ice.age = (pile.age + 0.05 * 0.5) / (pile.weight + 0.05);
    ice.alone = smoothstep(0.0, 0.6, (pile.most - pile.next) / (pile.most + 0.3));
    return ice;
}

/// Where powder was strewn on a piece of ice, 0 to 1. Its dye keeps coming out of there long after the
/// powder itself has gone.
fn strewn_at(u: vec2<f32>, ice: Ice) -> f32 {
    let some = cell_random(ice.id, ice.seed + 5);
    if (ice.seed == 0 || some.x > 0.85) {
        return 0.0;
    }
    // On the upper side, wider than high.
    let aside = (u - ice.middle) / ice.radius - vec2<f32>(0.5 * (some.y - 0.5), 0.3);
    let near = 0.8 - 1.05 * length(aside * vec2<f32>(0.85, 1.35));
    let wide = grain_noise(u * 11.0, ice.seed + 6) + 0.75 * grain_noise(u * 23.0, ice.seed + 7);
    return clamp(near + 0.62 * wide, 0.0, 1.0) * ice.alone;
}

/// How much of the powder is still dry. Above 0.5 it shows. This sinks soon, and so the clumps shrink
/// from their edges. The look adds the crumbs.
fn powder_at(strewn: f32, ice: Ice) -> f32 {
    return 0.92 * strewn * smoothstep(0.03, 0.06, ice.age) * (1.0 - smoothstep(0.05, mix(0.34, 0.2, melting()), ice.age));
}

/// How much of the two dyes in the ice itself is strewn here. Much the same one over a whole area.
fn dust_at(u: vec2<f32>, ice: Ice) -> vec2<f32> {
    let stray = cell_random(ice.id, ice.seed + 9);
    let area = grain_noise(u * 1.7 + vec2<f32>(0.011, 0.007) * g.time, 51)
        + 0.45 * grain_noise(u * 6.0, ice.seed + 11);
    let second = smoothstep(-0.3, 0.3, area + 0.6 * (stray.x - 0.5) * ice.alone);
    let patches = smoothstep(-0.95, 0.25, grain_noise(u * 13.0, ice.seed + 8) + 0.6 * grain_noise(u * 37.0, ice.seed + 12));
    let new_ice = smoothstep(0.03, 0.12, ice.age);
    return vec2<f32>(1.0 - second, second) * mix(0.6, patches * new_ice, ice.alone);
}

/// Where water runs down, 0 to 1: narrow winding paths, some of them wide. They go on from one piece of
/// ice to the next, so the dye drips over the edges.
fn path_at(u: vec2<f32>) -> f32 {
    let bend = 0.06 * grain_noise(u * vec2<f32>(3.0, 5.0), 31) + 0.022 * grain_noise(u * vec2<f32>(6.0, 13.0), 32);
    let x = (u.x + bend) * 21.0;
    var path = 0.0;
    for (var i: i32 = -1; i <= 1; i = i + 1) {
        let column = i32(floor(x)) + i;
        // Each path ends somewhere, and another one goes on.
        let random = cell_random(vec2<i32>(column, 0), 33);
        let kind = cell_random(vec2<i32>(column, i32(floor(u.y * 1.7 + random.x * 5.0))), 34);
        let half_width = (0.07 + 0.2 * kind.x * kind.x) * (0.75 + 0.3 * grain_noise(vec2<f32>(random.y * 90.0, u.y * 16.0), 35));
        let d = abs(x - f32(column) - 0.2 - 0.6 * random.y);
        path = max(path, (1.0 - smoothstep(0.2 * half_width, 1.6 * half_width, d)) * step(kind.y, 0.6 + 0.35 * melting()));
    }
    return path;
}

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let u = place_of(pixel, g.size);
    let ice = ice_at(u);
    return vec4<f32>(dust_at(u, ice) * 0.6, 0.0, 0.0);
}

@fragment
fn fs_step(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pixel.xy);
    let u = place_of(pixel, g.size);
    let ice = ice_at(u);
    let strewn = strewn_at(u, ice);
    let powder = smoothstep(0.3, 0.55, powder_at(strewn, ice));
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
        heat = heat + 0.1 * max(near - heat, 0.0);
        flow = flow + from_hand / (d + 0.02) * 0.09 * near;
    }

    let speed = length(flow);
    flow = flow * min(1.0, 0.11 / max(speed, 1e-4)) * g.size.y / 60.0;
    let soak = min((0.03 + 0.07 * pool) * (0.5 + warm) * open + 0.5 * dot(flow, flow), 0.22);
    var dye = m.rgb + soak * spread.rgb
        - 0.5 * (flow.x * (e.rgb - w.rgb) + flow.y * (n.rgb - s.rgb));

    // Dye runs down the paths, most of all the third one, which comes out of the powder.
    let path = path_at(u);
    let run = min((0.24 + 0.5 * melting()) * (1.0 + 2.0 * g.music.y) * path * clamp(0.8 + 0.3 * ice.slope.y, 0.35, 1.5), 0.8);
    dye = dye + 0.3 * run * vec3<f32>(n.rg - m.rg, 0.0);
    // At first it keeps to them. As the ice gets wet, it feathers out along the veins.
    let old = smoothstep(0.12, 0.6, ice.age);
    let feather = mix(0.03, 0.09, old) * open * (0.4 + 0.6 * warm) + 0.03 * pool;
    let soaked = smoothstep(0.05, 0.85, strewn) * smoothstep(0.05, 0.12, ice.age) * (1.0 - smoothstep(0.45, 0.8, ice.age));
    let source = (0.04 * powder + 0.009 * soaked) * (0.5 + 0.5 * path);
    dye.b = m.b + min(feather, 0.2) * spread.b + run * (n.b - m.b)
        - 0.3 * (flow.x * (e.b - w.b) + flow.y * (n.b - s.b))
        + source * max(1.1 - m.b, 0.0);

    // The ice itself takes up its own colors, until the water in it is full of dye.
    let room = max(0.95 - dye.r - dye.g, 0.0);
    dye = dye + vec3<f32>(dust_at(u, ice) * room * 0.022 * (0.6 + 0.5 * warm), 0.0);
    // New ice is clean, and clean meltwater rinses all of it.
    let new_ice = 1.0 - smoothstep(0.03, 0.1, ice.age);
    dye = dye * (1.0 - 0.03 * new_ice - vec3<f32>(0.0016, 0.0016, 0.0011) - 0.012 * m.a);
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
/// the ice rises, how much powder lies on it, and how new the ice is.
@fragment
fn fs_develop(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let one = g.size * 2.0;
    let is_right = pixel.x > one.x;
    let place = vec2<f32>(pixel.x - select(0.0, one.x, is_right), pixel.y);
    let u = place_of(vec4<f32>(place, 0.0, 1.0), one);
    let ice = ice_at(u);
    let m = between_cells(place * 0.5);
    if (is_right) {
        let powder = powder_at(strewn_at(u, ice), ice) * (1.0 - smoothstep(0.1, 0.5, m.a));
        // The hollow that the warm hand melts has sides of its own.
        let side = vec2<f32>(
            between_cells(place * 0.5 + vec2<f32>(1.0, 0.0)).a - between_cells(place * 0.5 - vec2<f32>(1.0, 0.0)).a,
            between_cells(place * 0.5 - vec2<f32>(0.0, 1.0)).a - between_cells(place * 0.5 + vec2<f32>(0.0, 1.0)).a,
        ) * 0.5 * g.size.y;
        let slope = ice.slope * (1.0 - 0.7 * m.a) - 0.8 * side * smoothstep(0.0, 0.3, ice.height);
        return vec4<f32>(slope, powder, 1.0 - smoothstep(0.0, 0.45, ice.age));
    }
    return vec4<f32>(m.rgb, max(ice.height - 0.8 * m.a, 0.0));
}
