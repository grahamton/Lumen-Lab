// Two-pass Lumen Lab visualizer shader (WGSL port of `src/shaders/visualizerNode.js`).
//
// Pass 1 (`fs_content`): coordinate chain (tiling, displacement, symmetry, warp,
//   transform, contain fit) + 9 procedural generators or media texture fetch.
//   A wide color split draws it twice more, with red and blue moved apart.
// Edges (`fs_edges`): Jacobian-inverted 8-tap Sobel / 4-tap Laplacian on the picture of pass 1.
// Pass 2 (`fs_grade_effects`): HSB additive-sat grading, a wide color split, Edges, invert, solarize,
//   posterize, circle crop, premultiplied alpha, and optional fused film grain. It only reads the
//   pictures made before. Keep the patterns out of it: with them in, it is slow, and the app
//   stands still while it is built.

const PI: f32 = 3.141592653589793;
const TWO_PI: f32 = 6.283185307179586;
const LUMA: vec3<f32> = vec3<f32>(0.299, 0.587, 0.114);
const TAP_TOLERANCE: f32 = 0.25;

override USE_EDGE: bool = false;
override USE_SHIFT: bool = false;
override USE_FUSED_GRAIN: bool = false;
// Draw the pattern again for the parts of an edge that are not in the picture.
override EXACT_EDGES: bool = false;

struct VisualizerUniforms {
    resolution: vec2<f32>,
    aspect: f32,
    image_aspect: f32,

    time: f32,
    gen_time: f32,
    shape: u32,
    sym_enabled: u32,

    transforms: vec4<f32>,

    sym_slices: f32,
    sym_type: u32,
    sym_offset: f32,
    warp_type: u32,

    displacement: vec2<f32>,
    tiling_type: u32,
    tiling_scale: f32,

    tiling_overlap: f32,
    posterize: f32,
    edge_quality: u32,
    gen_type: u32,

    color_hsl: vec3<f32>,
    grain_opacity: f32,

    effects: vec4<f32>,

    gen_params: vec3<f32>,
    gen_travel: f32,

    /// How strongly the kick, bass, mids and highs hit now, 0 to 1.
    music: vec4<f32>,

    /// How far aside to draw the content, for a wide color split.
    split: f32,

    /// Grain inside the layers of Gates, 0 to 100.
    gen_texture: f32,

    /// Where the magnet is and was one frame ago in the picture, y up. Only for `fs_pointer`.
    pointer: vec4<f32>,

    /// The controls that only this pattern has, 0 to 100.
    gen_own: vec4<f32>,
}

@group(0) @binding(0) var<uniform> u: VisualizerUniforms;
@group(0) @binding(1) var media_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var content_tex: texture_2d<f32>;
@group(0) @binding(4) var red_tex: texture_2d<f32>;
@group(0) @binding(5) var blue_tex: texture_2d<f32>;
@group(0) @binding(6) var edge_tex: texture_2d<f32>;
/// The picture of a pattern that remembers its last frame (`growth.rs`).
@group(0) @binding(7) var grown_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) pass_uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    // Fullscreen triangle covering [-1, 1]^2 with top-down UVs [0, 1]^2.
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uvs = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(positions[vid], 0.0, 1.0);
    out.pass_uv = uvs[vid];
    return out;
}

// --- GLSL-COMPATIBLE MOD & MATH HELPERS ---

fn glsl_mod_f(x: f32, y: f32) -> f32 {
    return x - y * floor(x / y);
}

fn glsl_mod_v2(x: vec2<f32>, y: f32) -> vec2<f32> {
    return x - y * floor(x / y);
}

fn glsl_mod_v3(x: vec3<f32>, y: f32) -> vec3<f32> {
    return x - y * floor(x / y);
}

fn ll_random(st: vec2<f32>) -> f32 {
    return fract(sin(dot(st, vec2<f32>(12.9898, 78.233))) * 43758.5453123);
}

fn permute(x: vec3<f32>) -> vec3<f32> {
    return glsl_mod_v3((x * 34.0 + vec3<f32>(1.0)) * x, 289.0);
}

fn rgb2hsb(c: vec3<f32>) -> vec3<f32> {
    let k = vec4<f32>(0.0, -1.0 / 3.0, 2.0 / 3.0, -1.0);
    let p = mix(vec4<f32>(c.b, c.g, k.w, k.z), vec4<f32>(c.g, c.b, k.x, k.y), step(c.b, c.g));
    let q = mix(vec4<f32>(p.x, p.y, p.w, c.r), vec4<f32>(c.r, p.y, p.z, p.x), step(p.x, c.r));
    let d = q.x - min(q.w, q.y);
    let e = 1.0e-10;
    return vec3<f32>(
        abs(q.z + (q.w - q.y) / (6.0 * d + e)),
        d / (q.x + e),
        q.x,
    );
}

fn hsb2rgb(c: vec3<f32>) -> vec3<f32> {
    let p = abs(fract(vec3<f32>(c.x) + vec3<f32>(1.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - vec3<f32>(3.0));
    return c.z * mix(vec3<f32>(1.0), clamp(p - vec3<f32>(1.0), vec3<f32>(0.0), vec3<f32>(1.0)), c.y);
}

// 2D simplex noise (Ashima Arts)
fn snoise(v: vec2<f32>) -> f32 {
    let cx = 0.211324865405187;
    let cy = 0.366025403784439;
    let cz = -0.577350269189626;
    let cw = 0.024390243902439;
    let i0 = floor(v + vec2<f32>(dot(v, vec2<f32>(cy, cy))));
    let x0 = v - i0 + vec2<f32>(dot(i0, vec2<f32>(cx, cx)));
    let i1 = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), x0.x > x0.y);
    let x1 = x0 + vec2<f32>(cx, cx) - i1;
    let x2 = x0 + vec2<f32>(cz, cz);
    let i = glsl_mod_v2(i0, 289.0);
    let p = permute(
        permute(vec3<f32>(i.y) + vec3<f32>(0.0, i1.y, 1.0))
            + vec3<f32>(i.x)
            + vec3<f32>(0.0, i1.x, 1.0),
    );
    let m0 = max(
        vec3<f32>(0.5) - vec3<f32>(dot(x0, x0), dot(x1, x1), dot(x2, x2)),
        vec3<f32>(0.0),
    );
    let m2 = m0 * m0;
    let m4 = m2 * m2;
    let x = fract(p * cw) * 2.0 - vec3<f32>(1.0);
    let h = abs(x) - vec3<f32>(0.5);
    let ox = floor(x + vec3<f32>(0.5));
    let a0 = x - ox;
    let m = m4 * (vec3<f32>(1.79284291400159) - 0.85373472095314 * (a0 * a0 + h * h));
    let g = vec3<f32>(
        a0.x * x0.x + h.x * x0.y,
        a0.y * x1.x + h.y * x1.y,
        a0.z * x2.x + h.z * x2.y,
    );
    return 130.0 * dot(m, g);
}

fn fbm(st0: vec2<f32>) -> f32 {
    var value = 0.0;
    var amplitude = 0.5;
    var st = st0;
    for (var octave: i32 = 0; octave < 6; octave = octave + 1) {
        value = value + amplitude * snoise(st);
        st = st * 2.0;
        amplitude = amplitude * 0.5;
    }
    return value;
}

// --- 9 PROCEDURAL GENERATORS ---
//
// Never multiply a setting by `gen_time`: changing it would move the picture by the whole time
// it has run, a leap that grows all night. Use `gen_travel`, which adds the setting up frame by
// frame (`clocks.rs`). Pattern Speed (`gen_params.z`) is already in both.

fn fibonacci_spiral(p: vec2<f32>) -> vec3<f32> {
    let center = p - vec2<f32>(0.5, 0.5);
    let r = length(center) * 50.0;
    let thick = (u.gen_params.y - 50.0) * 0.018;
    let theta = atan2(center.y, center.x);
    let spiral = sin(log(r + 0.0001) * 10.0 + theta * u.gen_params.x + u.gen_travel * 0.1);
    return vec3<f32>(smoothstep(-0.2, 0.2, spiral + thick));
}

fn voronoi(p: vec2<f32>) -> vec3<f32> {
    let st = p * u.gen_params.x * 0.1 + vec2<f32>(1.0);
    let i_st = floor(st);
    let f_st = fract(st);
    var min_dist = 1.0;
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let neighbor = vec2<f32>(f32(x), f32(y));
            let rnd = ll_random(i_st + neighbor);
            let pt = vec2<f32>(0.5) + 0.5 * sin(vec2<f32>(u.gen_time * 0.5) + vec2<f32>(rnd, rnd) * 6.2831);
            min_dist = min(min_dist, length(neighbor + pt - f_st));
        }
    }
    return vec3<f32>(smoothstep(0.0, u.gen_params.y * 0.01 + 0.1, min_dist));
}

fn basic_grid(p: vec2<f32>) -> vec3<f32> {
    let st = p * u.gen_params.x * 0.2 + vec2<f32>(0.12, 0.07) * u.gen_time;
    let thick = u.gen_params.y * 0.005;
    let soft = 0.06;
    let grid = abs(fract(st - vec2<f32>(0.5)) - vec2<f32>(0.5));
    let line_x = smoothstep(thick - soft, thick + soft, grid.x);
    let line_y = smoothstep(thick - soft, thick + soft, grid.y);
    return vec3<f32>(1.0 - min(line_x, line_y));
}

fn liquid(p: vec2<f32>) -> vec3<f32> {
    let st = p * u.gen_params.x * 0.05;
    let n = snoise(st + vec2<f32>(u.gen_travel * 0.002))
        + 0.5 * snoise(st * 2.0 - vec2<f32>(u.gen_time * 0.2));
    let soft = 0.01 + u.gen_params.y * 0.0058;
    let val = smoothstep(0.5 - soft, 0.5 + soft, n + 0.5);
    return vec3<f32>(
        val * sin(u.gen_time + n),
        val * cos(u.gen_time + n),
        val,
    );
}

fn plasma(p: vec2<f32>) -> vec3<f32> {
    let st = p * u.gen_params.x * 0.1;
    let c = st + vec2<f32>(sin(u.gen_time), cos(u.gen_time));
    let v = (
        sin(st.x + u.gen_time * 0.5)
        + sin((st.y + u.gen_time) * 0.5)
        + sin((st.x + st.y + u.gen_time) * 0.5)
        + sin(length(c) * (u.gen_params.y * 0.1))
    ) * 0.25;
    let phase = v * PI + u.gen_time;
    return vec3<f32>(
        sin(phase) * 0.5 + 0.5,
        sin(phase + 2.0) * 0.5 + 0.5,
        sin(phase + 4.0) * 0.5 + 0.5,
    );
}

fn fractal_noise(p: vec2<f32>) -> vec3<f32> {
    let st = p * u.gen_params.x * 0.05;
    let speed = u.gen_time * 5.0;
    let q = vec2<f32>(fbm(st), fbm(st + vec2<f32>(1.0, 1.0)));
    // How far the clouds fold into each other.
    let swirl = u.gen_params.y * 0.02;
    let r = vec2<f32>(
        fbm(st + swirl * q + vec2<f32>(1.7, 9.2) + vec2<f32>(speed * 0.15)),
        fbm(st + swirl * q + vec2<f32>(8.3, 2.8) + vec2<f32>(speed * 0.126)),
    );
    let f = fbm(st + swirl * r);
    let base = mix(
        vec3<f32>(0.101961, 0.619608, 0.666667),
        vec3<f32>(0.666667, 0.666667, 0.498039),
        clamp(f * f * 4.0, 0.0, 1.0),
    );
    let deep = mix(base, vec3<f32>(0.0, 0.0, 0.164706), clamp(length(q), 0.0, 1.0));
    let color = mix(deep, vec3<f32>(0.666667, 1.0, 1.0), clamp(abs(r.x), 0.0, 1.0));
    return color * 1.5;
}

/// Size of one pixel in pattern space, to draw smooth edges.
fn pixel_size() -> f32 {
    let tiles = select(1.0, u.tiling_scale, u.tiling_type > 0u);
    return tiles / (min(u.resolution.x, u.resolution.y) * abs(u.transforms.z));
}

fn turn(a: f32) -> mat2x2<f32> {
    let s = sin(a);
    let c = cos(a);
    return mat2x2<f32>(c, -s, s, c);
}

/// How much closer together the picture shows the pattern than `pixel_size` says, where Bend
/// squeezes it. Set by `content_coord`.
var<private> squeeze: f32 = 1.0;

/// Grain that is fixed to the place `p` of a layer and grows as the layer comes closer. Before it
/// gets coarse, it fades over to grain of half the size. `size` is the size of the grain here.
fn layer_grain(p: vec2<f32>, size: f32, seed: i32) -> f32 {
    let level = log2(size);
    let fine = floor(level);
    let f = level - fine;
    let step_fine = i32(fine);
    let cells = p * exp2(-fine);
    let n = mix(
        grain_noise(cells, seed * 64 + step_fine),
        grain_noise(cells * 0.5, seed * 64 + step_fine + 1),
        f,
    );
    // Two halves together are weaker than one of them alone.
    return n / sqrt(f * f + (1.0 - f) * (1.0 - f));
}

/// Square gates that fly past. Bass lights the near ones, mids the middle and highs the far ones.
fn gates(p: vec2<f32>) -> vec3<f32> {
    let q = p - vec2<f32>(0.5);
    let pixel = pixel_size();
    // Not a whole number, so that gates fade in and out as Complexity changes.
    let count = 4.0 + u.gen_params.x * 0.2;
    let twist = u.gen_params.y * 0.0085;
    let step_in = fract(u.gen_time * 0.7);
    let passed = i32(floor(u.gen_time * 0.7));
    // Seen from the same distance, grain is as large on every screen, but never smaller than pixels.
    let grain_size = max(2.0 * pixel, 0.003 / abs(u.transforms.z)) * squeeze;
    var color = vec3<f32>(0.0);
    var left = 1.0;
    // From the nearest gate to the farthest. What is in front hides what is behind.
    for (var i: i32 = 0; i < 25; i = i + 1) {
        let gate = f32(i) + 1.0 - step_in;
        if (gate >= count || left < 0.02) {
            break;
        }
        let z = max(gate * 0.5, 0.02);
        let far = gate / count;
        let near_band = vec3<f32>(1.0)
            - smoothstep(vec3<f32>(0.0), vec3<f32>(0.45), abs(vec3<f32>(far) - vec3<f32>(0.1, 0.5, 0.95)));
        let hit = dot(near_band, u.music.yzw);
        let path = vec2<f32>(sin(z * 0.55 + u.gen_time * 0.3), cos(z * 0.42 + u.gen_time * 0.23))
            * 0.014 * z * z;
        let turned = turn(twist * gate);
        let wide = 0.13 + 0.11 * hit;
        let e = pixel * z;
        let on_front = turned * (q * z - path);
        let front = abs(on_front);
        let back = abs(turned * (q * (z + 0.2) - path));
        let d_front = max(front.x, front.y) - 0.6;
        let d_back = max(back.x, back.y) - 0.6;
        let face = smoothstep(-e, e, d_front) * (1.0 - smoothstep(-e, e, d_front - wide));
        let wall = (1.0 - smoothstep(-e, e, d_front)) * smoothstep(-e, e, d_back);
        var c = mix(vec3<f32>(1.0, 0.42, 0.08), vec3<f32>(0.95, 0.1, 0.45), smoothstep(0.0, 0.45, far));
        c = mix(c, vec3<f32>(0.35, 0.3, 1.0), smoothstep(0.4, 1.0, far));
        c = mix(c, vec3<f32>(1.0, 0.8, 0.45), hit * 0.3);
        let lit = (0.62 + 0.6 * hit) * (1.0 - smoothstep(0.86, 1.0, far));
        var layer = c * lit * (face + wall * 0.22);
        if (u.gen_texture > 0.0 && face + wall > 0.0) {
            var place = on_front;
            var size = grain_size * z;
            if (d_front < 0.0) {
                // On the inside of the frame: along the side, and how deep.
                let into = turned * q;
                let deep_xy = (0.6 * sign(into) - on_front) / into;
                let on_x = back.x > back.y;
                let deep = clamp(select(deep_xy.y, deep_xy.x, on_x), 0.0, 0.2);
                let along = select(on_front.x + deep * into.x, on_front.y + deep * into.y, on_x);
                place = vec2<f32>(along, deep + 3.0);
                size = size * max(z / 0.6, 1.0);
            }
            let amount = u.gen_texture * 0.01;
            var depth = amount * (0.2 + 0.3 * amount);
            // Never brighter than full, as that would change the color. A layer near it gets softer
            // and slightly darker grain, not only dark specks.
            layer = min(layer, vec3<f32>(1.0));
            let most = 1.0 / max(max(layer.r, layer.g), max(layer.b, 0.001));
            let full = 1.0 - clamp((most - 1.0) / (0.6 * depth), 0.0, 1.0);
            depth = depth * (1.0 - 0.5 * full);
            let shade = 1.0 + depth * (layer_grain(place, size, i + passed) - 0.6 * full);
            layer = layer * min(shade, most);
        }
        color = color + left * layer;
        left = left * (1.0 - max(face, wall));
    }
    return min(color, vec3<f32>(1.0));
}

/// How far this place is from the middle of the picture, or of its copy with Repeat. Set by
/// `content_coord`, before Mirror, Bend, Zoom and Position, so that the lamp of Liquid Light
/// stays where it is while the liquid moves.
var<private> from_lamp: f32 = 0.0;

/// Pink, orange, yellow, teal or violet.
fn dye(value: f32) -> vec3<f32> {
    let k = fract(value) * 5.0;
    if (k < 1.0) {
        return vec3<f32>(1.0, 0.06, 0.4);
    } else if (k < 2.0) {
        return vec3<f32>(1.0, 0.36, 0.02);
    } else if (k < 3.0) {
        return vec3<f32>(1.0, 0.8, 0.05);
    } else if (k < 4.0) {
        return vec3<f32>(0.02, 0.7, 0.6);
    }
    return vec3<f32>(0.3, 0.1, 0.95);
}

/// Where the drop or bubble of a cell floats now, 0 to 1 within the cell.
fn float_in_cell(random: vec2<f32>, speed: f32) -> vec2<f32> {
    let angle = u.gen_time * speed * (vec2<f32>(0.5, 0.4) + random) + random * 40.0;
    return 0.5 + 0.34 * vec2<f32>(sin(angle.x), cos(angle.y));
}

/// Soft drops that merge when they touch. x: thickness of the oil, yzw: its dye.
fn oil(q: vec2<f32>) -> vec4<f32> {
    let cell = vec2<i32>(floor(q));
    let f = fract(q);
    var thick = 0.0;
    var weight = 1e-9;
    var color = vec3<f32>(0.0);
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let neighbor = vec2<i32>(x, y);
            let random = cell_random(cell + neighbor, 3);
            let o = vec2<f32>(neighbor) + float_in_cell(random, 0.7) - f;
            let size = mix(0.16, 0.62, fract(random.x * 7.7));
            // Ends before the cells that are not looked at, or drops would have nicks.
            let k = max(exp(-1.5 * dot(o, o) / (size * size)) - 0.006, 0.0);
            let w = k * k * k;
            thick = thick + k;
            weight = weight + w;
            color = color + w * dye(random.x * 13.0);
        }
    }
    return vec4<f32>(thick, color / weight);
}

/// Dyed oil and water between two glass dishes, with a lamp behind them. Bass presses on the
/// glass, mids swirl the liquid and highs light up the bubbles.
fn liquid_light(p: vec2<f32>) -> vec3<f32> {
    let time = u.gen_time;
    let pixel = pixel_size();
    var q = p - vec2<f32>(0.5);
    q = q * (1.0 - u.music.y * 0.36 * exp(-5.0 * dot(q, q)));
    let sway = 0.05 + 0.06 * u.music.z;
    var w = q + sway * vec2<f32>(sin(q.y * 6.0 + time * 0.5), cos(q.x * 5.0 - time * 0.43));
    w = w + sway * 0.5 * vec2<f32>(sin(w.y * 13.0 - time * 0.7), cos(w.x * 11.0 + time * 0.6));

    // Dyed water behind, in slow bands.
    let drops = mix(1.8, 5.5, u.gen_params.x * 0.01);
    let soft = pixel * drops * 3.0;
    let drop = oil(w * drops + vec2<f32>(3.0));
    let h = drop.x - 0.46;
    // Whole numbers inside, as this drifts on and on and would get seams after some hours.
    let flow = 0.675 + 0.5 * grain_noise(w * 2.2 + vec2<f32>(time * 0.07, 3.0), 1)
        + 0.175 * grain_noise(w * 5.0 - vec2<f32>(time * 0.05), 2);
    var color = mix(
        vec3<f32>(0.16, 0.02, 0.5),
        vec3<f32>(0.0, 0.42, 0.5),
        smoothstep(0.35, 0.7, flow),
    );
    color = mix(color, vec3<f32>(0.75, 0.02, 0.3), smoothstep(0.75, 1.05, flow));
    color = color * (0.35 + 0.65 * smoothstep(0.0, 0.3, -h));

    // Oil: a dark skin, a bright line inside it, then clear color.
    let rim = smoothstep(0.05, 0.09, h) * (1.0 - smoothstep(0.1, 0.2, h));
    let body = drop.yzw * (0.5 + 0.65 * smoothstep(0.0, 0.4, h))
        + rim * 0.6 * mix(drop.yzw, vec3<f32>(1.0, 0.95, 0.8), 0.6);
    color = mix(color, body, smoothstep(-soft, soft, h));
    color = color * smoothstep(0.025, 0.05 + soft, abs(h - 0.005));

    // Bubbles between the glasses, which stay round whatever the liquid does.
    let b = (q + 0.35 * (w - q)) * drops * 2.6 + vec2<f32>(7.0);
    let cell = vec2<i32>(floor(b));
    let random = cell_random(cell, 4);
    // They grow as Detail goes up, and do not pop in.
    let grown = clamp((u.gen_params.y * 0.009 - random.x) * 20.0, 0.0, 1.0);
    if (grown > 0.0) {
        let radius = (0.07 + 0.3 * random.y * random.y) * grown;
        let free = clamp((0.46 - radius) / 0.34, 0.0, 1.0);
        let floating = float_in_cell(cell_random(cell, 5), 1.0);
        let place = mix(vec2<f32>(0.5), floating, free);
        let d = length(fract(b) - place);
        let edge = pixel * drops * 2.6;
        let bubble = 1.0 - smoothstep(radius - edge, radius + edge, d);
        let t = clamp(d / radius, 0.0, 1.0);
        var glass = mix(
            color * 1.25 + vec3<f32>(0.12),
            vec3<f32>(1.0, 0.93, 0.75),
            0.35 * smoothstep(0.45, 0.8, t),
        );
        glass = glass * (1.0 - smoothstep(0.8, 0.92, t));
        color = mix(color, glass, bubble);
        // Some light up, and then others.
        let lit = step(-0.2, grain_cell(cell, 6 + i32(floor(time * 2.5))));
        color = color + bubble * (1.0 - smoothstep(0.55, 0.85, t)) * lit * u.music.w
            * vec3<f32>(1.0, 0.96, 0.85);
    }

    // The lamp is hot in the middle and falls to black at the corners.
    color = color * mix(1.15, 0.08, smoothstep(0.3, 1.05, from_lamp));
    return clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
}

/// The grown picture, smooth when enlarged: four reads that lie between its pixels.
fn grown(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(grown_tex));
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
    let left = mix(
        textureSampleLevel(grown_tex, linear_sampler, vec2<f32>(a.x, b.y), 0.0),
        textureSampleLevel(grown_tex, linear_sampler, a, 0.0),
        w0.y + w1.y,
    );
    let right = mix(
        textureSampleLevel(grown_tex, linear_sampler, b, 0.0),
        textureSampleLevel(grown_tex, linear_sampler, vec2<f32>(b.x, a.y), 0.0),
        w0.y + w1.y,
    );
    return mix(right, left, w0.x + w1.x);
}

/// Where the light comes from.
const LAMP: vec2<f32> = vec2<f32>(-0.45, 0.893);

/// Orange dye, raised and wet, in black fluid. `m` is the grown picture and `e` the size of a pixel.
fn wet_dye(m: vec4<f32>, at: vec2<f32>, e: f32, lamp: vec2<f32>, gloss: f32) -> vec3<f32> {
    let slope = length(m.yz) + 1e-3;
    // How far inside the dye, as a distance.
    let edge = (m.x + 2.95) / max(slope, 45.0);
    let inside = smoothstep(-e, e, edge);
    let body = smoothstep(-3.0, -1.35, m.x);
    let l = dot(m.yz / slope, lamp);
    var c = mix(vec3<f32>(0.66, 0.2, 0.0), vec3<f32>(1.0, 0.6, 0.03), body)
        * (0.97 + 0.07 * grain_noise(at * 7.0, 7)) * inside;
    c = c + inside * (1.0 - smoothstep(0.004, 0.012, edge)) * smoothstep(0.2, 0.9, -l)
        * vec3<f32>(1.0, 0.75, 0.3) * 0.5 * gloss;
    let wall = smoothstep(-0.016, -0.006, edge) * (1.0 - smoothstep(-0.003, 0.001, edge));
    return c + wall * smoothstep(0.55, 1.0, l) * vec3<f32>(1.0, 0.72, 0.42)
        * (0.4 + 1.1 * u.music.w) * gloss;
}

// The black spikes, after a model in a 3D program: horns of fluid, seen from a little below. Their
// height goes up in the picture and toward the viewer, and they mirror the lamps of a studio.

/// How far the tip of a spike as high as 1 lies above its foot in the picture.
const SPIKE_RISE: f32 = 0.62;

/// Light from a lamp with the shape of a rectangle, in the direction `ray`. `half` is its size from
/// 1 unit away.
fn softbox(ray: vec3<f32>, toward: vec3<f32>, half: vec2<f32>, soft: f32) -> f32 {
    let along = dot(ray, toward);
    if (along < 0.05) {
        return 0.0;
    }
    let right = normalize(cross(vec3<f32>(0.0, 1.0, 0.02), toward));
    let up = cross(toward, right);
    let at = abs(vec2<f32>(dot(ray, right), dot(ray, up)) / along) - half;
    let edge = 1.0 - smoothstep(vec2<f32>(-soft), vec2<f32>(soft), at);
    return edge.x * edge.y;
}

/// What black glossy fluid shows of the room. `dye` is how much of the orange around it can be seen
/// from there, and `soft` how blurred the edges of the lamps are.
fn on_black(normal: vec3<f32>, dye: f32, soft: f32, gloss: f32) -> vec3<f32> {
    let ray = vec3<f32>(2.0 * normal.z * normal.xy, 2.0 * normal.z * normal.z - 1.0);
    let grazing = 1.0 - clamp(normal.z, 0.0, 1.0);
    let mirror = 0.5 + 0.5 * grazing;
    let key = softbox(ray, vec3<f32>(-0.42, 0.72, 0.553), vec2<f32>(0.34, 0.2), soft);
    let strip = softbox(ray, vec3<f32>(0.87, 0.12, 0.478), vec2<f32>(0.09, 0.7), soft);
    let low = softbox(ray, vec3<f32>(-0.55, -0.62, 0.559), vec2<f32>(0.4, 0.06), soft);
    let lamps = key * vec3<f32>(1.0, 0.95, 0.88) * (1.25 + 1.2 * u.music.w)
        + strip * vec3<f32>(0.62, 0.72, 0.9) * (0.75 + 0.8 * u.music.w)
        + low * vec3<f32>(1.0, 0.74, 0.5) * 0.5;
    let lines = tall_lamp(normal, vec2<f32>(-0.92, -0.39), 0.15, soft) * vec3<f32>(1.0, 0.94, 0.86)
            * (1.0 + 0.9 * u.music.w)
        + tall_lamp(normal, vec2<f32>(0.98, -0.2), 0.07, soft) * vec3<f32>(0.62, 0.74, 0.95)
            * (0.75 + 0.7 * u.music.w)
        + tall_lamp(normal, vec2<f32>(0.42, -0.91), 0.035, soft) * vec3<f32>(1.0, 0.8, 0.6) * 0.45;
    // The room is dark, with a little light from above.
    let room = vec3<f32>(0.012, 0.013, 0.017) + 0.05 * smoothstep(0.1, 1.0, ray.y) * vec3<f32>(0.8, 0.9, 1.0);
    let floor = smoothstep(0.25, -0.75, ray.y + 0.25 * ray.z) * dye * (0.25 + 0.75 * grazing);
    return (lamps * mirror * 1.5 + lines + room) * gloss + floor * vec3<f32>(0.62, 0.25, 0.012);
}

/// A tall narrow lamp beside the fluid, which draws a line down the side of every spike. `toward` is
/// where it stands, seen from above.
fn tall_lamp(normal: vec3<f32>, toward: vec2<f32>, half: f32, soft: f32) -> f32 {
    let flat_part = length(normal.xy);
    let off = abs(dot(normal.xy, vec2<f32>(-toward.y, toward.x))) / max(flat_part, 1e-3);
    let ahead = step(0.0, dot(normal.xy, toward));
    let line = 1.0 - smoothstep(half - soft, half + soft, off);
    return line * ahead * smoothstep(0.5, 0.72, flat_part) * min(1.0, half / max(soft, half) + 0.6);
}

struct Horn {
    normal: vec3<f32>,
    /// 0 at the foot, 1 at the tip.
    part: f32,
    /// How far inside the outline, below 0 outside.
    inside: f32,
    /// Radius there.
    width: f32,
}

/// How wide a horn is at a part of its height: a wide foot that is drawn out to a thin tip.
fn horn_width(s: f32) -> f32 {
    let t = 1.0 - s;
    return t * (0.16 + 0.84 * t * t) + 0.012;
}

/// The horn seen `d` away from the middle of its foot. In the picture its tip lies at `lean`.
fn horn(d: vec2<f32>, lean: vec2<f32>, radius: f32, height: f32) -> Horn {
    // The highest part that covers this place. Above the nearest point of its axis, the horn only
    // gets further away, so that is where to look first.
    let nearest = clamp(dot(d, lean) / max(dot(lean, lean), 1e-6), 0.0, 1.0);
    var best = -1e3;
    var low = 0.0;
    var high = 1.0;
    var found = false;
    for (var i: i32 = 0; i < 6; i = i + 1) {
        let s = nearest * (1.0 - f32(i) / 5.0);
        let inside = radius * horn_width(s) - length(d - lean * s);
        if (inside > best) {
            best = inside;
            low = s;
        }
        if (inside > 0.0) {
            found = true;
            break;
        }
        high = s;
    }
    if (found) {
        // Closes in on it from both sides, in few steps.
        var at_low = best;
        var at_high = radius * horn_width(high) - length(d - lean * high);
        for (var i: i32 = 0; i < 5; i = i + 1) {
            let s = mix(low, high, clamp(at_low / max(at_low - at_high, 1e-6), 0.02, 0.98));
            let inside = radius * horn_width(s) - length(d - lean * s);
            if (inside > 0.0) {
                low = s;
                at_low = inside;
                at_high = at_high * 0.5;
            } else {
                high = s;
                at_high = inside;
                at_low = at_low * 0.5;
            }
        }
        // On the outline of the foot, and where a tip is thinner than a pixel, this is not exact.
        best = max(best, radius * horn_width(low) * 0.02);
    }
    let away = d - lean * low;
    let out = away / max(length(away), 1e-5);
    let t = 1.0 - low;
    let slope = radius * (0.16 + 2.52 * t * t);
    let normal = normalize(vec3<f32>(out, max((slope - dot(lean, out)) / max(height, 0.05), 0.02)));
    return Horn(normal, low, best, radius * horn_width(low));
}

/// How much black fluid the magnet pulled there. Less smooth than `grown`, and much faster.
fn pulled_at(at: vec2<f32>) -> f32 {
    return textureSampleLevel(grown_tex, linear_sampler, stored_uv(at), 0.0).w;
}

/// How much black fluid stands at a place, for the spikes on it.
fn pool_near(at: vec2<f32>, has_pulled: bool, f: Fluid) -> f32 {
    var pulled = 0.0;
    if (has_pulled) {
        pulled = pulled_at(at);
    }
    return pool_at(at, pulled, f);
}

/// No horn reaches further to the side than this, `up` above the middle of its foot.
fn widest(up: f32, radius: f32, high: f32) -> f32 {
    let lowest = clamp((up - radius) / max(high, 0.01), 0.0, 1.0);
    return radius * horn_width(lowest) + 0.4 * min(max(up + radius, 0.0) / 0.23, high);
}

/// How the black fluid rises around the middle of a spike.
fn pool_rise(at: vec2<f32>, has_pulled: bool, f: Fluid) -> vec2<f32> {
    let radius = max(mound_radius(f), 1e-3);
    let r = length(at);
    let part = clamp((r / radius - 0.5) / 0.8, 0.0, 1.0);
    var rise = -at / max(r, 1e-4) * 6.0 * part * (1.0 - part) / (0.8 * radius);
    if (has_pulled) {
        let h = 0.012;
        let near = vec3<f32>(
            pulled_at(at),
            pulled_at(at + vec2<f32>(h, 0.0)),
            pulled_at(at + vec2<f32>(0.0, h)),
        );
        rise = select(rise, (near.yz - near.x) / h, near.x > 1.0 - part * part * (3.0 - 2.0 * part));
    }
    return rise;
}

/// Black fluid that a magnet pulls up into a crown of horns, which flow into each other. `pool` is how
/// much stands here. `side` is -1 where the fluid is seen in a mirror. a: how much of the dye it covers.
fn spiky_pool(
    at: vec2<f32>, pool: f32, has_pulled: bool, f: Fluid, e: f32, side: vec2<f32>, gloss: f32,
) -> vec4<f32> {
    let per_height = 15.0;
    let row_height = 0.8660254;
    let px = e * per_height;
    let q = at * per_height;
    let row = i32(round(q.y / row_height));
    let down = i32(side.y);
    let highest = 2.2 * (0.8 + 0.45 * f.bass) * min(f.spikes, 1.5);
    var cover = 0.0;
    var blend = vec3<f32>(0.0);
    var weight = 0.0;
    var top = 0.0;
    var width = 0.6;
    // How far a spike stands from its place in the grid at most.
    let loose = 0.17;
    // Also spikes from further down, as they reach up to here.
    let rows = i32(ceil((min(1.05 * highest, 2.1) + loose) / row_height - 0.5));
    for (var y: i32 = -1; y <= rows; y = y + 1) {
        let line = row - y * down;
        let shift = 0.5 * f32(line & 1);
        let up_there = (q.y - f32(line) * row_height) * side.y;
        if (up_there < -0.82 - loose - px || up_there > min(1.05 * highest, 2.1) + loose + px) {
            continue;
        }
        let reach = widest(up_there + loose, 0.82, highest) + loose + px;
        let column = i32(floor(q.x - shift));
        for (var x: i32 = column; x <= column + 1; x = x + 1) {
            // Most spikes do not come near this place, however high they are.
            if (abs(q.x - shift - f32(x)) > reach) {
                continue;
            }
            let random = cell_random(vec2<i32>(x, line), 21);
            let sway = 0.05 * vec2<f32>(
                sin(f.time * 0.6 + random.y * 6.28),
                cos(f.time * 0.5 + random.x * 6.28),
            );
            let middle = vec2<f32>(f32(x) + shift, f32(line) * row_height) + 0.24 * (random - 0.5) + sway;
            let d = q - middle;
            let up = d.y * side.y;
            let place = middle / per_height;
            let here = pool_near(place, has_pulled, f);
            let grown_up = smoothstep(0.45, 0.85, here);
            let high = highest * grown_up * (1.0 - 0.32 * random.x);
            if (high < 0.12) {
                continue;
            }
            let radius = 0.82 * sqrt(grown_up);
            if (up < -radius - px || up > 1.05 * high + px || abs(d.x) > widest(up, radius, high) + px) {
                continue;
            }
            // Out from the middle of the crown, and up as it is seen from below.
            let rise = pool_rise(place, has_pulled, f);
            let steep = length(rise);
            let outward = -rise / max(steep, 1e-3) * min(steep * 0.045, 0.34);
            let lean = (vec2<f32>(0.0, SPIKE_RISE * side.y) + outward + sway) * high;
            let spike = horn(d, lean, radius, high * 0.8);
            if (spike.inside < -px) {
                continue;
            }
            // Its wide foot is part of the pool and does not lie on the dye.
            let above = min(spike.inside, (spike.part - 0.14) * 0.6);
            cover = max(cover, clamp(above / px + 0.5, 0.0, 1.0));
            let height = spike.part * high;
            // Close to each other they melt together, like any fluid.
            let w = (exp(min(height * 11.0, 60.0)) - 1.0) * clamp(spike.inside / px + 0.5, 0.0, 1.0);
            blend = blend + spike.normal * w;
            weight = weight + w;
            if (height > top) {
                top = height;
                width = spike.width;
            }
        }
    }
    let soft = max(4.0 * e, 0.03);
    let base = smoothstep(0.4 - soft, 0.4 + soft, pool);
    // The fluid itself bulges at its edge.
    var bulge = vec2<f32>(0.0);
    if (pool > 0.3 && pool < 0.62) {
        let h = 0.008;
        bulge = vec2<f32>(
            pool_near(at + vec2<f32>(h, 0.0), has_pulled, f) - pool,
            pool_near(at + vec2<f32>(0.0, h), has_pulled, f) - pool,
        ) / h * (1.0 - smoothstep(0.4, 0.62, pool));
    }
    if (max(base, cover) <= 0.0) {
        return vec4<f32>(0.0);
    }
    let flat_part = 1.6 * base;
    blend = blend + normalize(vec3<f32>(-bulge * 0.16, 1.0)) * flat_part;
    var normal = normalize(blend / max(weight + flat_part, 1e-3) + vec3<f32>(0.0, 0.0, 1e-4));
    normal = vec3<f32>(normal.xy * side, normal.z);
    // Whether a look from here past the fluid meets the dye.
    let past = pool_near(at + normal.xy * side * 0.1, has_pulled, f);
    let dye = 1.0 - smoothstep(0.1, 0.62, past);
    let blur = 0.05 + 0.6 * px / max(width, 0.03);
    var c = on_black(normal, dye, min(blur, 0.6), gloss);
    // Little light gets down between the spikes.
    c = c * mix(0.45, 1.0, smoothstep(0.0, 0.5, max(top, (1.0 - smoothstep(0.4, 0.7, pool)) * 0.5)));
    return vec4<f32>(c, max(base, cover));
}

/// One spike in the maze, in its own little pool.
fn lone_spike(
    dye: vec3<f32>, s: Spike, e: f32, side: vec2<f32>, lamp: vec2<f32>, gloss: f32,
) -> vec3<f32> {
    let foot = spike_foot(s);
    let l = length(s.away);
    let shade = length(s.away + lamp * s.size * 0.5) / (foot * 1.2);
    var c = dye * (1.0 - 0.4 * (1.0 - smoothstep(0.6, 1.25, shade)));
    // The pool bulges at its edge and climbs up the spike.
    let t = l / foot;
    let out = s.away / max(l, 1e-5);
    let radius = s.size * 1.2;
    let lean = vec2<f32>((s.number - 0.5) * 0.5, side.y) * min(s.size * 2.3, 0.085);
    let spike = horn(s.away, lean, radius, s.size * 2.2);
    let on_spike = clamp(spike.inside / e + 0.5, 0.0, 1.0);
    let brim = normalize(vec3<f32>(out * smoothstep(0.72, 1.0, t) * 1.3, 1.0));
    var normal = mix(brim, spike.normal, on_spike * smoothstep(0.0, 0.14, spike.part));
    normal = normalize(vec3<f32>(normal.xy * side, normal.z));
    let width = max(spike.width, s.size * 0.05);
    let blur = min(0.06 + 0.6 * e / width, 0.7);
    let black = on_black(normal, smoothstep(0.1, 0.8, 1.0 - normal.z) * 0.6, blur, gloss);
    let pool = 1.0 - smoothstep(foot - e, foot + e, l);
    return mix(c, black, max(pool, on_spike));
}

/// Black magnetic fluid with orange dye. The maze grows by itself in `ferrofluid_growth.wgsl`.
/// Bass swells the spikes and the mound, mids send rings through the maze, highs glint.
fn ferrofluid(p: vec2<f32>) -> vec3<f32> {
    let e = pixel_size() * squeeze;
    // Where the fluid is seen in a mirror, the light has to come from the same side still.
    let folded = fold_fluid(p - vec2<f32>(0.5));
    let at = folded.xy;
    let lamp = LAMP * folded.zw;

    let f = fluid_of(u.gen_time, u.music.y, u.gen_own);
    let gloss = u.gen_own.z * 0.02;
    let m = grown(stored_uv(at));
    let pool = pool_at(at, m.w, f);
    // Black covers the rest.
    let covered = pool > 0.4 + max(4.0 * e, 0.03);
    var c = vec3<f32>(0.0);
    if (!covered) {
        c = wet_dye(m, at, e, lamp, gloss);
    }
    // The spikes reach up from what stands further down.
    let up = vec2<f32>(0.0, folded.w);
    let below = max(pulled_at(at - up * 0.05), pulled_at(at - up * 0.1));
    let has_pulled = max(m.w, below) > 0.0005;
    let radius = mound_radius(f);
    let from_mound = length(at - up * clamp(dot(at, up), 0.0, 0.14));
    let near_pool = max(pool, below) > 0.12 || (radius > 0.004 && from_mound < radius * 1.45);
    if (!covered && (near_pool || length(at) < radius * 1.6)) {
        // Its shadow on the dye, away from the lamp.
        c = c * (1.0 - 0.5 * smoothstep(0.15, 0.6, pool_near(at + lamp * 0.028, has_pulled, f)));
    }
    let s = spike_at(at, f);
    let beside = abs(s.away - vec2<f32>(0.0, folded.w * s.size * 0.5));
    if (!covered && s.size > 0.004 && beside.x < s.size * 2.1 && beside.y < s.size * 2.6) {
        c = lone_spike(c, s, e, folded.zw, lamp, gloss);
    }
    if (near_pool) {
        let black = spiky_pool(at, pool, has_pulled, f, e, folded.zw, gloss);
        c = mix(c, black.rgb, black.a);
    }
    // Darker toward the corners of the picture, wherever the fluid is moved to.
    c = c * mix(1.04, 0.3, smoothstep(0.45, 1.05, from_lamp));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn stored_uv(at: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(at.x / FLUID_HALF.x, -at.y / FLUID_HALF.y) * 0.5 + 0.5;
}

/// Bright dye blobs held apart by a black web. They grow by themselves in `ferroink_growth.wgsl`.
/// Bass swells the middle, mids stir it, highs glint.
fn ferro_ink(p: vec2<f32>) -> vec3<f32> {
    let e = pixel_size() * squeeze;
    let q = p - vec2<f32>(0.5);
    let r = length(q);
    // A lens in the middle, which the bass swells.
    let lens = (0.62 + 0.42 * r * r) * (1.0 - u.music.y * 0.2 * exp(-r * r * 8.0));
    let folded = fold_fluid(q * lens);
    // x: height of the dye, yz: its slope, w: its color.
    let m = grown(stored_uv(folded.xy));
    let grad = m.yz * folded.zw * lens;
    let slope = length(grad) + 0.001;
    // Distance from the edge of the blob.
    let edge = (m.x + 3.15) / max(slope, 45.0);
    let inside = smoothstep(-e, e, edge);
    let body = smoothstep(-3.2, -1.35, m.x);

    let blue = vec3<f32>(0.17, 0.38, 1.0);
    let green = vec3<f32>(0.27, 0.82, 0.3);
    let pink = vec3<f32>(1.0, 0.14, 0.5);
    let peach = vec3<f32>(1.0, 0.6, 0.42);
    let k = m.w;
    var c = mix(peach, pink, smoothstep(0.78, 0.92, k));
    if (k < 0.5) {
        c = mix(blue, green, smoothstep(0.12, 0.38, k));
    } else if (k < 0.75) {
        c = mix(green, peach, smoothstep(0.55, 0.72, k));
    }
    var color = c * (0.62 + 0.45 * body) * inside;

    // The black liquid is glossy: small blue-white lamps glint off its walls.
    let n = grad / slope;
    let first = max(dot(n, normalize(vec2<f32>(-0.35, 0.9))), 0.0);
    let second = max(dot(n, normalize(vec2<f32>(0.8, 0.3))), 0.0);
    let wall = smoothstep(-0.012, -0.004, edge) * (1.0 - smoothstep(0.001, 0.005, edge));
    let slow = grain_noise(q * 5.0 + vec2<f32>(u.gen_time * 0.1, -u.gen_time * 0.07), 21) * 0.5 + 0.5;
    let fine = grain_noise(q * 46.0, 22) * 0.5 + 0.5;
    let lit = smoothstep(0.45, 0.7, slow) * (0.25 + 1.1 * smoothstep(0.55, 0.8, fine));
    let shine = wall * (pow(first, 10.0) + 0.5 * pow(second, 16.0))
        * (lit * 0.8 + 1.5 * u.music.w * (0.35 + lit));
    color = color + shine * vec3<f32>(0.75, 0.78, 1.0);
    color = color * mix(1.06, 0.2, smoothstep(0.35, 1.0, from_lamp));
    return clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
}

// --- CONTENT FETCHER ---

fn get_content(p: vec2<f32>) -> vec4<f32> {
    if (u.gen_type > 0u) {
        var gen = vec3<f32>(0.0);
        if (u.gen_type == 1u) {
            gen = fibonacci_spiral(p);
        } else if (u.gen_type == 2u) {
            gen = voronoi(p);
        } else if (u.gen_type == 3u) {
            gen = basic_grid(p);
        } else if (u.gen_type == 4u) {
            gen = liquid(p);
        } else if (u.gen_type == 5u) {
            gen = plasma(p);
        } else if (u.gen_type == 6u) {
            gen = fractal_noise(p);
        } else if (u.gen_type == 7u) {
            gen = gates(p);
        } else if (u.gen_type == 9u) {
            gen = ferrofluid(p);
        } else if (u.gen_type == 10u) {
            gen = ferro_ink(p);
        } else {
            gen = liquid_light(p);
        }
        return vec4<f32>(gen, 1.0);
    }

    if (p.x >= 0.0 && p.x <= 1.0 && p.y >= 0.0 && p.y <= 1.0) {
        // Flip Y from bottom-up content space to top-down wgpu image texture space.
        return textureSampleLevel(media_tex, linear_sampler, vec2<f32>(p.x, 1.0 - p.y), 0.0);
    }
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

// --- COORDINATE CHAIN ---

fn content_coord(v_uv: vec2<f32>) -> vec2<f32> {
    var st = v_uv;

    // 1. Tiling
    if (u.tiling_type > 0u) {
        let tile_uv = st * u.tiling_scale;
        let wrapped = fract(tile_uv);
        let mirrored = mix(wrapped, vec2<f32>(1.0) - wrapped, glsl_mod_v2(floor(tile_uv), 2.0));
        // Flip turns over every other column, Tile also every other row.
        let kind = f32(u.tiling_type);
        let tiled = mix(wrapped, mirrored, vec2<f32>(step(1.5, kind), step(2.5, kind)));
        st = mix(tiled, v_uv, clamp(u.tiling_overlap, 0.0, 1.0));
    }

    // 2. Centered, aspect-corrected coordinates
    var coord = vec2<f32>((st.x - 0.5) * u.aspect, st.y - 0.5);
    from_lamp = length(coord);

    // 3. Sequential sine/cosine displacement
    if (u.displacement.x > 0.0) {
        let freq = u.displacement.y * 10.0;
        let amp = u.displacement.x * 0.001;
        coord.x = coord.x + sin(coord.y * freq) * amp;
        coord.y = coord.y + cos(coord.x * freq) * amp;
    }

    // 4. Symmetry
    if (u.sym_enabled > 0u) {
        if (u.sym_type == 0u) {
            let slice = TWO_PI / u.sym_slices;
            let radius = length(coord);
            let angle = abs(glsl_mod_f(atan2(coord.y, coord.x), slice) - slice * 0.5);
            coord = vec2<f32>(cos(angle) * radius, sin(angle) * radius);
        } else if (u.sym_type == 1u) {
            coord.x = abs(coord.x - u.sym_offset) + u.sym_offset;
        } else {
            coord.y = abs(coord.y - u.sym_offset) + u.sym_offset;
        }
    }

    // 5. Polar / log-polar warp
    if (u.warp_type > 0u) {
        let r = length(coord);
        let a = atan2(coord.y, coord.x) / TWO_PI + 0.5;
        let is_log = step(1.5, f32(u.warp_type));
        coord = vec2<f32>(a, mix(r, log(r + 0.0001), is_log));
        squeeze = max(mix(1.0 / TWO_PI, 1.0, is_log) / max(r, 0.001), 1.0);
    }

    // 6. Inverse transform (rotate, scale, translate)
    let neg_rot = -u.transforms.w;
    let s = sin(neg_rot);
    let c = cos(neg_rot);
    coord = vec2<f32>(c * coord.x + s * coord.y, -s * coord.x + c * coord.y);
    coord = coord / u.transforms.z;
    coord = coord - vec2<f32>(u.transforms.x, -u.transforms.y) * 0.001;

    // 7. Image fit: contain
    if (u.aspect > u.image_aspect) {
        coord.x = coord.x / u.image_aspect;
    } else {
        coord.x = coord.x / u.aspect;
        coord.y = coord.y * (u.aspect / u.image_aspect);
    }
    coord = coord + vec2<f32>(0.5, 0.5);
    return coord;
}

/// Where in the pattern the magnet is and was one frame ago, for `growth.rs`. It goes the same way
/// as the picture, so it lands under the pointer whatever Mirror, Bend, Zoom and Angle do.
@fragment
fn fs_pointer() -> @location(0) vec4<f32> {
    return vec4<f32>(content_coord(u.pointer.xy), content_coord(u.pointer.zw)) - 0.5;
}

// --- PASS 1: RAW CONTENT ---

@fragment
fn fs_content(in: VsOut) -> @location(0) vec4<f32> {
    let v_uv = vec2<f32>(in.pass_uv.x, 1.0 - in.pass_uv.y);
    return get_content(content_coord(v_uv) + vec2<f32>(u.split, 0.0));
}

// --- EDGES ---

@fragment
fn fs_edges(in: VsOut) -> @location(0) vec4<f32> {
    var edge_taps = array<vec2<f32>, 8>(
        vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0),
    );
    let v_uv = vec2<f32>(in.pass_uv.x, 1.0 - in.pass_uv.y);
    let center = dot(textureSampleLevel(content_tex, linear_sampler, in.pass_uv, 0.0).rgb, LUMA);
    let coord = content_coord(v_uv);
    let texel = vec2<f32>(1.0, 1.0) / u.resolution;
    let h = texel * 0.25;
    let du = (content_coord(v_uv + vec2<f32>(h.x, 0.0)) - coord) / h.x;
    let dv = (content_coord(v_uv + vec2<f32>(0.0, h.y)) - coord) / h.y;
    let det = du.x * dv.y - dv.x * du.y;
    let safe_det = select(max(det, 1e-8), min(det, -1e-8), det < 0.0);

    let sobel = u.edge_quality > 0u;
    let tap_count = select(4, 8, sobel);
    var lumas = array<f32, 8>();
    var found = array<bool, 8>();
    for (var i: i32 = 0; i < tap_count; i = i + 1) {
        let d = texel * edge_taps[i];
        let tap_uv = v_uv + vec2<f32>(
            dv.y * d.x - dv.x * d.y,
            du.x * d.y - du.y * d.x,
        ) / safe_det;
        let miss = length((content_coord(tap_uv) - coord - d) * u.resolution);
        let on_screen = tap_uv.x >= 0.0 && tap_uv.x <= 1.0 && tap_uv.y >= 0.0 && tap_uv.y <= 1.0;
        found[i] = miss < TAP_TOLERANCE && on_screen;
        let sample_uv = vec2<f32>(tap_uv.x, 1.0 - tap_uv.y);
        lumas[i] = dot(textureSampleLevel(content_tex, linear_sampler, sample_uv, 0.0).rgb, LUMA);
    }
    var gx = 0.0;
    var gy = 0.0;
    var cross = 0.0;
    for (var i: i32 = 0; i < tap_count; i = i + 1) {
        let o = edge_taps[i];
        var luma = lumas[i];
        if (!found[i]) {
            // Beyond a fold or the border, which is not in the picture.
            if (EXACT_EDGES) {
                luma = dot(get_content(coord + texel * o).rgb, LUMA);
            } else {
                // Carry on the slope from the other side.
                let other = select(11 - i, i ^ 1, i < 4);
                luma = select(center, 2.0 * center - lumas[other], found[other]);
            }
        }
        gx = gx + luma * o.x * (2.0 - abs(o.y));
        gy = gy + luma * (-o.y) * (2.0 - abs(o.x));
        cross = cross + luma;
    }
    let edge_value = select(
        clamp(abs(center * 4.0 - cross), 0.0, 1.0),
        clamp(sqrt(gx * gx + gy * gy), 0.0, 1.0),
        sobel,
    );
    return vec4<f32>(edge_value, 0.0, 0.0, 1.0);
}

// --- PASS 2: GRADING & EFFECTS ---

/// Color shift, Saturation (added) and Brightness.
fn grade(rgb: vec3<f32>) -> vec3<f32> {
    let hsb = rgb2hsb(rgb);
    var sat = clamp(hsb.y + (u.color_hsl.y - 1.0), 0.0, 1.0);
    if (u.gen_type >= 1u && u.gen_type <= 3u) {
        // Spiral, Cells and Grid are black and white, so there is no color to turn. Give them one.
        let turned = abs(u.color_hsl.x - round(u.color_hsl.x));
        sat = max(sat, 0.8 * smoothstep(0.0, 0.06, turned) * min(u.color_hsl.y, 1.0));
    }
    return hsb2rgb(vec3<f32>(
        fract(hsb.x + u.color_hsl.x),
        sat,
        clamp(hsb.z * u.color_hsl.z, 0.0, 1.0),
    ));
}

@fragment
fn fs_grade_effects(in: VsOut) -> @location(0) vec4<f32> {
    let pass_uv = in.pass_uv;
    let v_uv = vec2<f32>(pass_uv.x, 1.0 - pass_uv.y);
    let tex_color = textureSampleLevel(content_tex, linear_sampler, pass_uv, 0.0);

    var color = grade(tex_color.rgb);

    if (USE_SHIFT) {
        color.r = grade(textureSampleLevel(red_tex, linear_sampler, pass_uv, 0.0).rgb).r;
        color.b = grade(textureSampleLevel(blue_tex, linear_sampler, pass_uv, 0.0).rgb).b;
    }

    if (USE_EDGE) {
        let edge_value = textureSampleLevel(edge_tex, linear_sampler, pass_uv, 0.0).r;
        color = mix(color, vec3<f32>(edge_value), clamp(u.effects.x * 0.01, 0.0, 1.0));
    }

    if (u.effects.y > 0.0) {
        color = mix(color, vec3<f32>(1.0) - color, u.effects.y * 0.01);
    }

    if (u.effects.z > 0.0) {
        let luma = dot(color, LUMA);
        let sol = select(color, vec3<f32>(1.0) - color, luma > 0.5);
        color = mix(color, sol, u.effects.z * 0.01);
    }

    if (u.posterize < 32.5) {
        color = floor(color * u.posterize) / u.posterize;
    }

    var alpha = tex_color.a;
    if (u.shape > 0u) {
        let dist = length(vec2<f32>((v_uv.x - 0.5) * u.aspect, v_uv.y - 0.5));
        alpha = alpha * (1.0 - smoothstep(0.495, 0.505, dist));
    }

    var out_rgb = color * alpha;

    // Fast path: when bloom and chromatic aberration are off, fuse film grain into Pass 2.
    if (USE_FUSED_GRAIN && u.grain_opacity > 0.0) {
        let seed = pass_uv + vec2<f32>(fract(u.time * 0.6180339));
        let n = fract(sin(dot(seed, vec2<f32>(12.9898, 78.233))) * 43758.5453);
        let darken = out_rgb * n * 2.0;
        let lighten = vec3<f32>(1.0) - (vec3<f32>(1.0) - out_rgb) * (1.0 - n) * 2.0;
        let overlay = mix(darken, lighten, step(vec3<f32>(0.5), out_rgb));
        out_rgb = mix(out_rgb, overlay, u.grain_opacity);
    }

    return vec4<f32>(out_rgb, alpha);
}
