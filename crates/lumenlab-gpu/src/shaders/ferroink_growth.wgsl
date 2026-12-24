// How Ferro Ink grows. Two liquids feed on each other (Gray-Scott), which makes cells that split and
// merge. r: clear fluid, g: dye, b: color of the dye: 0 blue, 0.5 green, 0.75 peach, 1 pink.

/// Soft noise, 0 to 1.
fn soft(p: vec2<f32>) -> f32 {
    return grain_noise(p, 11) * 0.5 + 0.5;
}

/// The color that belongs to a place: green in the middle, blue around it and patches of pink.
fn color_at(u: vec2<f32>, random: f32) -> f32 {
    if (random > 0.97) {
        return 0.75; // A rare peach one.
    }
    let mid = 1.0 - smoothstep(0.2, 0.34, length(u) + 0.3 * (soft(u * 7.0 + 2.0) - 0.5));
    if (soft(u * 13.0 + 20.0) * 0.72 + random * 0.36 >= 0.61) {
        return 1.0;
    }
    return select(0.5, 0.0, mid > 0.5);
}

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let q = pixel.xy / 7.0;
    let cell = vec2<i32>(floor(q));
    let drop = select(0.0, 1.0, cell_random(cell, 3).x < 0.42 && length(fract(q) - 0.5) <= 0.42);
    let from_middle = floor(q) * 7.0 - 0.5 * g.size;
    let u = vec2<f32>(from_middle.x, -from_middle.y) / g.size.y;
    return vec4<f32>(1.0 - 0.5 * drop, 0.35 * drop, color_at(u, cell_random(cell, 4).x), 0.0);
}

@fragment
fn fs_step(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let i = vec2<i32>(pixel.xy);
    let u = place_of(pixel, g.size);
    let m = at(i);
    let n = at(i + vec2<i32>(0, -1));
    let s = at(i + vec2<i32>(0, 1));
    let e = at(i + vec2<i32>(1, 0));
    let w = at(i + vec2<i32>(-1, 0));
    let corners = at(i + vec2<i32>(1, 1)).rg + at(i + vec2<i32>(-1, 1)).rg
        + at(i + vec2<i32>(1, -1)).rg + at(i + vec2<i32>(-1, -1)).rg;
    let spread = 0.2 * (n.rg + s.rg + e.rg + w.rg) + 0.05 * corners - m.rg;

    // Smaller cells with more Complexity, and toward the edges.
    let r = length(u);
    let scale = mix(1.0, 0.42, g.settings.x * 0.01) * mix(1.0, 0.3, smoothstep(0.12, 0.75, r));
    let rates = mix(vec2<f32>(0.0315, 0.0621), vec2<f32>(0.0365, 0.0608), g.settings.y * 0.01);
    let react = m.r * m.g * m.g;
    var v = m.rg + vec2<f32>(
        scale * spread.r - react + rates.x * (1.0 - m.r),
        0.5 * scale * spread.g + react - (rates.x + rates.y) * m.g,
    );

    // Mids stir the middle.
    let flow = 0.12 * (0.1 + 1.6 * g.music.z) * exp(-r * r * 5.0) * vec2<f32>(-u.y, u.x)
        + 0.012 * vec2<f32>(sin(u.y * 9.0 + g.time * 0.3), cos(u.x * 8.0 - g.time * 0.26));
    v = v - 0.5 * (flow.x * (e.rg - w.rg) + flow.y * (n.rg - s.rg));

    // Color stays inside its own cell, and is shared when a cell splits.
    let dye = vec4<f32>(n.g, s.g, e.g, w.g);
    let weight = dye * dye + 0.00001;
    let own = m.g * m.g * 2.0 + 0.00001;
    var color = (dot(weight, vec4<f32>(n.b, s.b, e.b, w.b)) + own * m.b)
        / (dot(weight, vec4<f32>(1.0)) + own);
    // Without this slow pull toward the color map, one color wins after about 20 minutes.
    let drift = 0.07 * vec2<f32>(sin(g.time * 0.03), cos(g.time * 0.023));
    color = color + 0.012 * (color_at(u + drift, 0.6) - color);
    color = color - 0.004 * sin(color * 12.566);
    return vec4<f32>(clamp(v, vec2<f32>(0.0), vec2<f32>(1.0)), color, 0.0);
}

/// The picture that the look reads. x: height of the dye, yz: its slope, w: its color.
/// The logarithm fattens the dye until only a thin black web is left.
@fragment
fn fs_develop(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let x = pixel.xy * 0.5 - 0.5;
    let i = floor(x);
    let f = x - i;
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
            sum = sum + w[a].x * w[b].y * v.gb;
            slope = slope + vec2<f32>(d[a].x * w[b].y, w[a].x * d[b].y) * v.g;
        }
    }
    let thin = sum.x + 0.0015;
    return vec4<f32>(log(thin), vec2<f32>(slope.x, -slope.y) * g.size.y / thin, sum.y);
}
