// The look of Ice Dye: wet, grainy ice that the dye shines through. How it melts is in
// `icedye_growth.wgsl`.

/// Soft noise and how it rises. x: -1 to 1, yz: its slope for each cell.
fn bumps(p: vec2<f32>, seed: i32) -> vec3<f32> {
    let cell = vec2<i32>(floor(p));
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let ds = 6.0 * f * (1.0 - f);
    let a = grain_cell(cell, seed);
    let b = grain_cell(cell + vec2<i32>(1, 0), seed);
    let c = grain_cell(cell + vec2<i32>(0, 1), seed);
    let d = grain_cell(cell + vec2<i32>(1, 1), seed);
    let k = a - b - c + d;
    return vec3<f32>(
        a + (b - a) * s.x + (c - a) * s.y + k * s.x * s.y,
        ds.x * (b - a + k * s.y),
        ds.y * (c - a + k * s.x),
    );
}

/// The same with `per_height` cells in the height of the picture, turned to the direction `t`.
fn turned_bumps(p: vec2<f32>, per_height: f32, t: vec2<f32>, seed: i32) -> vec3<f32> {
    let n = bumps(vec2<f32>(dot(p, t), dot(p, vec2<f32>(-t.y, t.x))) * per_height, seed);
    return vec3<f32>(n.x, n.y * t + n.z * vec2<f32>(-t.y, t.x));
}

/// One of the two pictures that `fs_develop` puts side by side.
fn ice_picture(at: vec2<f32>, right: f32) -> vec4<f32> {
    let half_cell = 0.5 / vec2<f32>(textureDimensions(grown_tex));
    var uv = clamp(stored_uv(at), vec2<f32>(0.0), vec2<f32>(1.0)) * vec2<f32>(0.5, 1.0);
    uv = clamp(uv, half_cell, vec2<f32>(0.5, 1.0) - half_cell);
    return textureSampleLevel(grown_tex, linear_sampler, uv + vec2<f32>(0.5 * right, 0.0), 0.0);
}

/// How much red, green and blue each of the three dyes of a palette swallows. Mixed dyes swallow what
/// both do, so yellow and pink give orange, as on cloth.
fn dyes_of(palette: i32) -> mat3x3<f32> {
    switch palette {
        // Candy: fuchsia, violet, soft pink.
        case 0: { return mat3x3<f32>(0.12, 3.2, 0.85, 1.25, 2.7, 0.18, 0.05, 1.5, 0.75); }
        // Lava: golden yellow, scarlet, crimson.
        case 1: { return mat3x3<f32>(0.03, 0.5, 4.2, 0.08, 2.0, 3.6, 0.35, 3.8, 2.3); }
        // Reef: turquoise, lime, deep blue.
        case 2: { return mat3x3<f32>(3.2, 0.35, 0.4, 0.85, 0.1, 3.4, 3.4, 1.6, 0.25); }
        // Neon: hot pink, electric blue, acid yellow.
        case 3: { return mat3x3<f32>(0.02, 3.8, 0.7, 3.6, 0.9, 0.02, 0.3, 0.02, 4.4); }
        // Bone: black that splits, rust, slate.
        case 4: { return mat3x3<f32>(2.6, 2.9, 2.5, 0.55, 1.5, 2.3, 1.5, 1.0, 0.7); }
        // Paintbox: yellow, fuchsia, turquoise, which mix into all others.
        default: { return mat3x3<f32>(0.03, 0.3, 4.0, 0.1, 3.4, 0.8, 3.4, 0.5, 0.3); }
    }
}

fn glint(normal: vec3<f32>, toward: vec3<f32>, tight: f32) -> f32 {
    return exp2(-tight * (1.0 - clamp(dot(normal, normalize(toward)), 0.0, 1.0)));
}

/// Dye powder on melting ice. Bass makes the ice heave and bleed, mids stir the dye, highs glitter.
fn ice_dye(p: vec2<f32>) -> vec3<f32> {
    let e = pixel_size() * squeeze;
    // Where the ice is seen in a mirror, the light has to come from the same side still.
    let folded = fold_fluid(p - vec2<f32>(0.5));
    let place = folded.xy;
    let side = folded.zw;

    // Grains of ice. Those smaller than a pixel would flicker, so they fade.
    let seen = 1.0 - smoothstep(vec3<f32>(0.25), vec3<f32>(0.6), e * vec3<f32>(85.0, 190.0, 410.0));
    // Each size is turned, so that the squares of the noise do not line up.
    let coarse = turned_bumps(place, 85.0, vec2<f32>(0.8, 0.6), 71) * seen.x;
    let middle = turned_bumps(place + coarse.yz * 0.0012, 190.0, vec2<f32>(0.3846154, 0.9230769), 72) * seen.y;
    let fine = turned_bumps(place + middle.yz * 0.0005, 410.0, vec2<f32>(-0.6, 0.8), 73) * seen.z;

    // The grains also make the edges crumble.
    let at = place + coarse.yz * 0.0013 + middle.yz * 0.0011;
    let body = ice_picture(at, 0.0);
    let form = ice_picture(at, 1.0);
    let height = body.w;
    let powder = smoothstep(0.35, 0.6, form.z + 0.12 * middle.x);
    let fresh = form.w;
    let pool = 1.0 - smoothstep(0.06, 0.3, height);
    let melt = u.gen_params.y * 0.01;

    // Melted ice is smooth, new ice is like sugar.
    // Some of it has melted to clear glass already.
    let glass = smoothstep(0.25 - 0.35 * melt, 0.6 - 0.3 * melt, grain_noise(at * 9.0, 74) + 0.25 * coarse.x)
        * (1.0 - fresh);
    let rough = mix(mix(1.0, 0.6, melt), 1.0, fresh) * (1.0 - 0.8 * max(pool, 0.85 * glass));
    let relief = coarse.yz * 0.2 + middle.yz * 0.36 + fine.yz * 0.26;
    let slope = form.xy * 0.13;
    let tilt = (slope / (1.0 + 0.6 * length(slope)) + relief * rough) * side;
    let normal = normalize(vec3<f32>(-tilt, 1.0));

    let lamp = normalize(vec3<f32>(LAMP * 0.75, 0.8));
    let lit = clamp(dot(normal, lamp), 0.0, 1.0);
    // Pieces further up throw a shadow, and little light gets down between them.
    let above = ice_picture(at + LAMP * side * 0.022, 0.0).w;
    let shade = 1.0 - 0.5 * smoothstep(0.03, 0.3, above - height);
    let depth = mix(0.42, 1.0, smoothstep(0.0, 0.6, height));

    let rim = smoothstep(1.2, 5.0, length(form.xy)) * (1.0 - pool);

    // Pigment gathers between the grains and leaves dark specks.
    let own = u.gen_own.x;
    let first = dyes_of(i32(floor(own)));
    let palette = first + (dyes_of(i32(ceil(own))) - first) * fract(own);
    let all = dot(body.rgb, vec3<f32>(1.0));
    let speck = smoothstep(0.35, 0.7, -0.75 * middle.x - 0.5 * fine.x - 0.3 * coarse.x + 0.2 * all);
    let much = 0.85 + 0.5 * (1.0 - smoothstep(0.1, 0.8, height)) - 0.35 * middle.x - 0.3 * coarse.x + 1.3 * speck * (1.0 - glass) + 0.25 * glass;
    let through = exp(-(palette * body.rgb) * max(much - 0.35 * rim, 0.1) * 1.15);

    // Light comes back out of the ice, most of all where it is thin.
    let frost = vec3<f32>(0.9, 0.93, 0.98) * mix(0.8, 1.0, fresh);
    let light = (0.6 + 0.5 * lit + 0.3 * rim) * (1.0 + 0.03 * u.music.y);
    var c = through * frost * light * shade * depth;

    // Cool light from a window and warm light from a lamp, on wet grains.
    let sway = 0.09 * vec2<f32>(sin(u.gen_time * 0.43), cos(u.gen_time * 0.37));
    let sharp = mix(170.0, 60.0, smoothstep(0.0005, 0.004, e));
    let wet = (0.55 + 0.45 * melt) * (0.35 + 0.65 * shade * depth) * (1.0 + 0.5 * u.music.w);
    let sheen = glint(normal, vec3<f32>(-0.34, 0.5, 0.8), 14.0) * (0.09 + 0.08 * melt + 0.16 * glass);
    let window = glint(normal, vec3<f32>(vec2<f32>(-0.34, 0.5) + sway, 0.8), sharp);
    let bulb = glint(normal, vec3<f32>(vec2<f32>(0.46, -0.24) - sway, 0.85), sharp * 1.3);
    c = c + ((1.7 * window + sheen) * vec3<f32>(0.66, 0.84, 1.0) + bulb * vec3<f32>(1.0, 0.74, 0.32) * 1.3) * wet;

    // Dry powder is matt and shows the full color of its dye.
    if (powder > 0.0) {
        let pure = exp(-(palette * (body.rgb / max(all, 0.05))) * 0.6);
        let lump = 0.5 + 0.5 * clamp(dot(normalize(vec3<f32>(-(relief * 0.8 + slope * 0.5) * side, 1.0)), lamp), 0.0, 1.0)
            + 0.25 * middle.x + 0.25 * coarse.x + 0.1 * fine.x;
        c = mix(c, pure * lump * shade, powder);
    }
    c = c * mix(1.04, 0.5, smoothstep(0.45, 1.05, from_lamp));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}
