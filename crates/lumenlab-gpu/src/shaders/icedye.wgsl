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

/// How far it is from `q` to the next line where `fold_fluid` mirrors the ice, sideways and up.
fn to_mirror(q: vec2<f32>) -> vec2<f32> {
    let beyond = abs(q) - FLUID_HALF;
    let part = fract(beyond / FLUID_BORDER);
    return select(-beyond, min(part, 1.0 - part) * FLUID_BORDER, beyond > vec2<f32>(0.0));
}

/// How much of the light the ice around takes away, 0 to 1. Looks all around and a little more toward the
/// lamp, so that hollows get dark softly and no outline is thrown on the next piece.
fn hollow(at: vec2<f32>, height: f32, toward: vec2<f32>) -> f32 {
    var over = 0.0;
    for (var i = 0; i < 10; i = i + 1) {
        let turn = f32(i) * 2.3999632;
        let way = vec2<f32>(cos(turn), sin(turn)) * 0.075 * sqrt((f32(i) + 0.5) / 10.0);
        over = over + max(ice_picture(at + way + toward * 0.022, 0.0).w - height, 0.0);
    }
    return 1.0 - exp(-0.42 * over);
}

/// How much red, green and blue each of the three dyes of a palette swallows. Mixed dyes swallow what
/// both do, so yellow and pink give orange, as on cloth. The third one runs down from the powder. In the
/// last column is the color of the dry powder, which is another one than that of its dye.
fn dyes_of(palette: i32) -> mat4x3<f32> {
    switch palette {
        // Candy: fuchsia and violet, blue from coral powder.
        case 0: { return mat4x3<f32>(0.12, 2.6, 0.8, 0.9, 2.5, 0.2, 2.3, 2.6, 0.4, 1.0, 0.45, 0.36); }
        // Lava: amber and scarlet, magenta from yellow powder.
        case 1: { return mat4x3<f32>(0.03, 0.85, 3.6, 0.08, 2.4, 2.2, 0.45, 4.0, 0.7, 0.86, 0.84, 0.04); }
        // Reef: turquoise and green, deep blue from lime powder.
        case 2: { return mat4x3<f32>(2.6, 0.3, 0.45, 1.5, 0.2, 1.8, 3.2, 2.0, 0.35, 0.78, 0.95, 0.12); }
        // Neon: hot pink and electric blue, violet from acid green powder.
        case 3: { return mat4x3<f32>(0.02, 2.9, 0.6, 2.9, 0.75, 0.02, 1.3, 3.6, 0.3, 0.45, 1.0, 0.15); }
        // Bone: slate and rust, black from ochre powder.
        case 4: { return mat4x3<f32>(0.95, 0.75, 0.6, 0.6, 1.4, 2.1, 3.0, 3.2, 2.8, 0.85, 0.6, 0.18); }
        // Paintbox: yellow and fuchsia, turquoise from blue powder.
        default: { return mat4x3<f32>(0.03, 0.35, 3.6, 0.1, 3.0, 0.7, 3.6, 0.6, 0.25, 0.12, 0.3, 0.95); }
    }
}

/// The crumbs of the powder, for how it stands out of the ice. x: how much they add, yz: how they rise.
fn crumbs(large: vec3<f32>, coarse: vec3<f32>, middle: vec3<f32>, fine: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        0.2 * large.x + 0.17 * coarse.x + 0.13 * middle.x + 0.07 * fine.x,
        0.15 * large.yz + 0.27 * coarse.yz + 0.42 * middle.yz + 0.4 * fine.yz,
    );
}

/// Dye powder on melting ice, seen from close up. Bass makes the ice heave and bleed, mids stir the
/// dye, highs glitter.
fn ice_dye(p: vec2<f32>) -> vec3<f32> {
    // A jump of Complexity shows all of it larger or smaller, so that the grain and the dye stay on the ice.
    let zoom = u.gen_params.x;
    let q = (p - vec2<f32>(0.5)) / zoom;
    let e = pixel_size() * squeeze / zoom;
    // Where the ice is seen in a mirror, the light has to come from the same side still.
    let folded = fold_fluid(q);
    let place = folded.xy;
    // It turns gently, as straight lines would show if the light jumped from one side to the other.
    let side = folded.zw * smoothstep(vec2<f32>(0.0), vec2<f32>(0.07), to_mirror(q));
    let melt = u.gen_params.y * 0.01;

    // Bumps of ice, from waves to grains. Those smaller than a pixel would flicker, so they fade. Each
    // size is turned, so that the squares of the noise do not line up.
    let seen = 1.0 - smoothstep(vec3<f32>(0.25), vec3<f32>(0.6), e * vec3<f32>(85.0, 190.0, 410.0));
    // The grain bends around the pieces and rests on their upper sides, with smooth water in between.
    // Scales lays it evenly over everything instead, like the skin of a lizard.
    let scales = clamp(u.gen_texture * 0.01, 0.0, 1.0);
    let ground = ice_picture(place, 0.0).w;
    let rise = ice_picture(place, 1.0).xy;
    let grain = place + rise / (1.0 + 0.3 * length(rise)) * 0.012 * (1.0 - scales);
    let patch_noise = grain_noise(place * 4.3, 79) + 0.5 * grain_noise(place * 9.7, 80);
    let resting = smoothstep(0.1, 0.6, ground) * (0.12 + 0.88 * smoothstep(-0.25, 0.65, patch_noise));
    let rough = mix(resting, 1.0, scales);
    let large = turned_bumps(grain, 34.0, vec2<f32>(0.6, 0.8), 70);
    let coarse = turned_bumps(grain, 85.0, vec2<f32>(0.8, 0.6), 71) * seen.x * rough;
    let middle = turned_bumps(grain + coarse.yz * 0.0012, 190.0, vec2<f32>(0.3846154, 0.9230769), 72) * seen.y * rough;
    let fine = turned_bumps(grain + middle.yz * 0.0005, 410.0, vec2<f32>(-0.6, 0.8), 73) * seen.z * rough;

    let at = place + large.yz * 0.001 + coarse.yz * 0.0009;
    let body = ice_picture(at, 0.0);
    let form = ice_picture(at, 1.0);
    let height = body.w;
    let fresh = form.w;
    let pool = 1.0 - smoothstep(0.05, 0.28, height);

    // Most of it is wet and smooth. In some places the ice is still like sugar.
    let sugar_noise = grain_noise(place * 6.5, 74) + 0.45 * large.x - 0.35 * (1.0 - fresh);
    // Melting eats pits into the ice, close together. Dye gathers in them.
    let pit = clamp(0.5 - 0.75 * coarse.x - 0.7 * middle.x, 0.0, 1.0) * (1.0 - 0.8 * pool) * (0.45 + 0.55 * smoothstep(-0.5, 0.4, sugar_noise));
    let sugar = max(smoothstep(0.05 + 0.4 * melt, 0.55 + 0.4 * melt, sugar_noise), 0.6 * fresh) * (1.0 - pool);
    let steep = form.xy / (1.0 + 0.3 * length(form.xy));
    let wave = steep * 0.24 + large.yz * 0.13 * (1.0 - 0.85 * pool);
    let relief = coarse.yz * mix(0.13, 0.26, sugar) + middle.yz * mix(0.07, 0.28, sugar) + fine.yz * mix(0.01, 0.14, sugar);
    let skin = wave + relief * (1.0 - 0.6 * pool);
    let normal = normalize(vec3<f32>(-skin * side, 1.0));
    let soft_normal = normalize(vec3<f32>(-(wave + coarse.yz * 0.08) * side, 1.0));

    let lamp = normalize(vec3<f32>(LAMP * 0.85, 0.7));
    // The light also comes through the ice, so it reaches around to the far side.
    let lit = clamp(0.35 + 0.65 * dot(soft_normal, lamp), 0.0, 1.0);
    // Little light gets down between the pieces.
    let toward = LAMP * side;
    let deep = hollow(at, height, toward);
    let shade = 1.0 - 0.4 * deep;
    let depth = mix(0.62, 1.0, smoothstep(0.0, 0.6, height));

    // What is seen inside lies deeper, so it is bent aside and moves against the surface.
    let bent = at - wave * 0.03;
    let inner = ice_picture(bent - toward * 0.012, 0.0);
    // Pulled out of shape, or the squares of the noise would show.
    let drift = vec2<f32>(turned_bumps(bent, 5.0, vec2<f32>(0.8, 0.6), 77).x, turned_bumps(bent, 5.0, vec2<f32>(0.6, 0.8), 78).x);
    let swirl = bent + 0.07 * drift + large.yz * 0.004;
    let cloud_a = turned_bumps(swirl, 8.0, vec2<f32>(0.9230769, 0.3846154), 75);
    let cloud_b = turned_bumps(swirl - wave * 0.02 + cloud_a.yz * 0.006, 21.0, vec2<f32>(0.28, 0.96), 76);
    // Milky ice throws the light back, clear ice lets it through into the dark.
    let milky = mix(smoothstep(-0.95, 0.85, cloud_a.x * 0.75 + cloud_b.x * 0.55 + 0.25 * fresh), 0.5, 0.75 * pool);
    let crack = 1.0 - smoothstep(0.0, 0.16, abs(cloud_b.x - 0.35 * cloud_a.x + 0.12));

    let own = u.gen_own.x;
    let first = dyes_of(i32(floor(own)));
    let palette = first + (dyes_of(i32(ceil(own))) - first) * fract(own);
    // Streaks lie on the ice, with a soft copy of them inside. They wash away most of what was there, or
    // they would turn black.
    let streak = smoothstep(0.05, 0.75, body.b);
    // Dye splits while it spreads: some of its colors run further than the others.
    let split = smoothstep(vec3<f32>(0.015, 0.13, 0.05), vec3<f32>(0.42, 0.85, 0.55), vec3<f32>(body.b + 0.05 * large.x * streak));
    // A gray dye has nothing to split into.
    let last = palette[2];
    let most = max(last.x, max(last.y, last.z));
    let colorful = (most - min(last.x, min(last.y, last.z))) / most;
    let run = mix(vec3<f32>(streak), split, smoothstep(0.2, 0.6, colorful)) * (0.45 + 0.9 * pit);
    let stain = mix(inner.rg, body.rg, 0.35) * (1.0 - 0.6 * streak);
    let rim = smoothstep(1.0, 4.5, length(form.xy)) * (1.0 - pool);
    let speck = smoothstep(0.42, 0.7, -0.8 * middle.x - 0.4 * fine.x) * smoothstep(0.1, 0.5, sugar_noise + 0.3 * coarse.x);
    let much = mix(2.3, 1.35, milky) + 0.5 * pool - 0.3 * rim + 0.7 * speck + 1.0 * (pit - 0.4) + 0.9 * deep;
    let through = exp(-(palette[0] * stain.x + palette[1] * stain.y) * max(much, 0.15) - palette[2] * (0.85 * run + 0.12 * inner.b));

    let glow = mix(0.48, 1.3, milky) * (1.0 - 0.22 * fresh) + 0.12 * crack * (1.0 - pool);
    let light = (0.25 + 1.15 * lit + 0.2 * rim * lit) * (1.0 + 0.04 * u.music.y);
    var c = through * vec3<f32>(0.98, 0.96, 0.95) * glow * light * (1.08 - 0.22 * pit) * shade * depth;

    // Powder: raised crumbs that throw a shadow of their own.
    let lumps = crumbs(large, coarse, middle, fine);
    let amount = form.z + lumps.x;
    let soft = max(0.12, 14.0 * e);
    var powder = 0.0;
    if (form.z > 0.12) {
        powder = smoothstep(0.5 - soft, 0.5 + soft, amount);
        let beside = place + toward * 0.007;
        let there = ice_picture(at + toward * 0.007, 1.0).z
            + 0.2 * turned_bumps(beside, 34.0, vec2<f32>(0.6, 0.8), 70).x
            + 0.17 * seen.x * turned_bumps(beside, 85.0, vec2<f32>(0.8, 0.6), 71).x
            + 0.1 * middle.x;
        c = c * (1.0 - 0.3 * smoothstep(0.3, 0.75, there));
    }

    // Lamps in the wet surface: a cool window, a warm bulb and a low cool strip.
    let sway = 0.05 * vec2<f32>(sin(u.gen_time * 0.43), cos(u.gen_time * 0.37));
    let ray = vec3<f32>(2.0 * normal.z * normal.xy, 2.0 * normal.z * normal.z - 1.0);
    let blur = mix(0.3, 0.4, smoothstep(0.0005, 0.004, e));
    let window = softbox(ray, normalize(vec3<f32>(vec2<f32>(-0.5, 0.72) + sway, 0.55)), vec2<f32>(0.3, 0.2), blur);
    let bulb = softbox(ray, normalize(vec3<f32>(vec2<f32>(0.78, -0.12) - sway, 0.5)), vec2<f32>(0.12, 0.16), blur);
    let strip = softbox(ray, normalize(vec3<f32>(-0.75, -0.42, 0.5)), vec2<f32>(0.08, 0.3), blur);
    let wet = (0.75 + 0.25 * melt) * shade * mix(0.35, 1.0, depth) * (1.0 + 0.4 * u.music.w) * (1.0 - powder);
    let grazing = 1.0 - clamp(normal.z, 0.0, 1.0);
    c = c + (window * window * vec3<f32>(0.72, 0.9, 1.0) * 0.75
        + bulb * bulb * vec3<f32>(1.0, 0.78, 0.38) * 0.5
        + strip * strip * vec3<f32>(0.4, 0.66, 1.0) * 0.3
        + 0.1 * grazing * vec3<f32>(0.6, 0.75, 1.0)) * wet;

    // A film of water over the bumps: broad soft shine, and small glints on the grains.
    let half_way = normalize(lamp + vec3<f32>(0.0, 0.0, 1.0));
    let film = normalize(vec3<f32>(-(wave * 0.9 + relief * 0.55) * side, 1.0));
    let glossy = max(dot(film, half_way), 0.0);
    let sharp = max(dot(normal, half_way), 0.0);
    c = c + (0.2 * pow(glossy, 22.0) + 0.42 * pow(glossy, 130.0) + 0.3 * pow(sharp, 260.0) * (1.0 + u.music.w))
        * vec3<f32>(0.94, 0.97, 1.0) * wet * (1.0 - 0.6 * pool);

    if (powder > 0.0) {
        let up = normalize(vec3<f32>(-(wave * 0.6 + lumps.yz * 0.8) * side, 1.0));
        let bright = clamp(dot(up, lamp), 0.0, 1.0);
        // Damp at its edges, where it takes on the color of the ice.
        let thick = smoothstep(0.5, 0.78, amount);
        let dry = palette[3] * mix(vec3<f32>(1.0), vec3<f32>(1.0, 0.72, 0.8), 0.7 * smoothstep(0.1, 0.6, cloud_b.x));
        let pigment = mix(dry * (0.45 + 0.55 * through), dry, 0.35 + 0.65 * thick);
        c = mix(c, pigment * (0.2 + 1.05 * bright) * mix(0.6, 1.0, thick) * mix(0.6, 1.0, shade), powder);
    }
    c = c * mix(1.12, 0.5, smoothstep(0.3, 1.05, from_lamp));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}
