// How Ferrofluid grows. Two liquids feed on each other (Gray-Scott), which makes a maze that never
// stops moving. r: clear fluid, g: orange dye, a: black fluid that a magnet pulled here.

fn fluid() -> Fluid {
    return fluid_of(g.time, g.music.y, g.own);
}

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    // Round drops at loose places, which grow into the maze.
    let q = pixel.xy / 7.0;
    let cell = vec2<i32>(floor(q));
    var dye = 0.0;
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let near = cell + vec2<i32>(x, y);
            let random = cell_random(near, 1);
            let more = cell_random(near, 2);
            let radius = select(0.0, 0.35 + 0.35 * more.y, more.x < 0.42);
            let d = length(vec2<f32>(near) + 0.15 + 0.7 * random - q);
            dye = max(dye, 1.0 - smoothstep(radius - 0.1, radius + 0.05, d));
        }
    }
    return vec4<f32>(1.0 - 0.5 * dye, 0.35 * dye, 0.0, 0.0);
}

@fragment
fn fs_step(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pixel.xy);
    let u = place_of(pixel, g.size);
    let f = fluid();
    let m = at(i);
    let n = at(i + vec2<i32>(0, -1));
    let s = at(i + vec2<i32>(0, 1));
    let e = at(i + vec2<i32>(1, 0));
    let w = at(i + vec2<i32>(-1, 0));
    let corners = at(i + vec2<i32>(1, 1)) + at(i + vec2<i32>(-1, 1)) + at(i + vec2<i32>(1, -1))
        + at(i + vec2<i32>(-1, -1));
    let spread = 0.2 * (n + s + e + w) + 0.05 * corners - m;

    let r = length(u);
    let mound = mound_radius(f);
    let spike = spike_at(u, f);
    let from_spike = length(spike.away);

    // Feed and kill rate: beads to one long maze. More dye gathers around the spikes and the mound.
    let near_mound = (1.0 - smoothstep(0.0, 0.16, r - mound)) * min(f.mound, 1.0);
    var rates = mix(vec2<f32>(0.030, 0.0615), vec2<f32>(0.034, 0.0585), g.settings.y * 0.01);
    rates = mix(rates, vec2<f32>(0.031, 0.0575), near_mound * 0.35);
    if (spike.size > 0.004) {
        let k = from_spike / (spike.size * 2.4);
        rates.y = rates.y + 0.0022 * exp(-k * k);
    }
    let scale = mix(0.8, 0.16, g.settings.x * 0.01);
    let react = m.r * m.g * m.g;
    var v = m.rg + vec2<f32>(
        scale * spread.r - react + rates.x * (1.0 - m.r),
        0.5 * scale * spread.g + react - (rates.x + rates.y) * m.g,
    );

    // Mids send rings outward, which stretch the maze.
    var flow = u / (r + 1e-4) * (0.085 * g.music.z * sin(r * 22.0 - g.time * 3.0))
        + 0.01 * vec2<f32>(sin(u.y * 9.0 + g.time * 0.3), cos(u.x * 8.0 - g.time * 0.26));

    // The magnet pulls the fluid in from all around, and black fluid rises under it. Let go, that
    // sinks back slowly.
    var pulled = m.a;
    if (g.magnet > 0.0) {
        let ends = textureLoad(pointer, vec2<i32>(0), 0);
        // In a mirror the magnet can leap. Then it is not drawn across.
        let leaps = distance(ends.xy, ends.zw) > 0.35;
        let magnet = fold_fluid(select(mix(ends.zw, ends.xy, g.between), ends.xy, leaps)).xy;
        let to = magnet - u;
        let d = length(to);
        flow = flow + to / (d + 0.02) * 0.09 * g.magnet * smoothstep(0.03, 0.1, d)
            * (1.0 - smoothstep(0.12, 0.36, d));
        pulled = pulled + 0.02 * max(g.magnet * (1.0 - smoothstep(0.05, 0.15, d)) - pulled, 0.0);
    }
    pulled = max(pulled + 0.1 * spread.a - 0.0011 * (0.25 + pulled), 0.0);
    v = v - 0.5 * (flow.x * (e.rg - w.rg) + flow.y * (n.rg - s.rg));

    // No dye where the spikes and the mound stand.
    var solid = smoothstep(0.36, 0.46, pool_at(u, m.a, f));
    if (spike.size > 0.004) {
        let foot = spike_foot(spike);
        solid = max(solid, 1.0 - smoothstep(foot * 0.75, foot * 1.05, from_spike));
    }
    v = mix(v, vec2<f32>(1.0, 0.0), solid);
    return vec4<f32>(clamp(v, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0, pulled);
}

/// The picture that the look reads. x: height of the dye, yz: its slope, w: black fluid.
/// The logarithm fattens the dye until only a thin black web is left.
@fragment
fn fs_develop(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let x = pixel.xy * 0.5 - 0.5;
    let i = floor(x);
    let f = x - i;
    // Cubic weights and how they change, so that edges stay round when they are enlarged.
    let c = 1.0 - f;
    var w = array<vec2<f32>, 4>(
        c * c * c / 6.0,
        (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0,
        (4.0 - 6.0 * c * c + 3.0 * c * c * c) / 6.0,
        f * f * f / 6.0,
    );
    var d = array<vec2<f32>, 4>(
        -0.5 * c * c,
        1.5 * f * f - 2.0 * f,
        2.0 * c - 1.5 * c * c,
        0.5 * f * f,
    );
    var sum = vec2<f32>(0.0);
    var slope = vec2<f32>(0.0);
    for (var b: i32 = 0; b < 4; b = b + 1) {
        for (var a: i32 = 0; a < 4; a = a + 1) {
            let v = at(vec2<i32>(i) + vec2<i32>(a - 1, b - 1));
            sum = sum + w[a].x * w[b].y * v.ga;
            slope = slope + vec2<f32>(d[a].x * w[b].y, w[a].x * d[b].y) * v.g;
        }
    }
    let thin = sum.x + 0.0015;
    return vec4<f32>(log(thin), vec2<f32>(slope.x, -slope.y) * g.size.y / thin, sum.y);
}
