// Filament: threads strung between drifting points, and the light that they leave behind. Where the
// threads are is worked out in `filament_threads.rs`. Lengths are in picture heights.

/// Matches `FilamentUniformsRaw` in `filament.rs`.
struct U {
    size: vec2f,       // of the picture that is drawn into, in pixels
    threads: u32,
    points: u32,
    first_flash: u32,  // number of the first flash in this batch
    flashes: u32,      // flashes in a step
    steps: u32,        // steps in this batch
    keep: f32,         // how much light a flash loses until the next one
    trail: f32,        // strength of the stored light
    rate: f32,         // steps a second
    ahead: f32,        // how far the picture is between the last two steps
    unused: f32,
}
@group(0) @binding(0) var<uniform> u: U;
// A row for every thread and step. After the points comes
// one more place: color, seed, how much light it leaves, change of color.
@group(0) @binding(1) var paths: texture_2d<f32>;
@group(0) @binding(2) var stored: texture_2d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;

// Thickness of an ordinary thread.
const LINE = 0.0014;
// A thread slower than this, in heights a second, leaves less and less.
const CALM = 0.12;
// However much light gathers, it stays below this.
const CEILING = 1.4;

const FINER = 4u;

struct Line {
    @builtin(position) at: vec4f,
    @location(0) side: f32,      // across, in picture heights
    @location(2) light: f32,
    @location(1) thick: f32,
    @location(3) hue: f32,
}

fn point(row: u32, n: i32) -> vec4f {
    return textureLoad(paths, vec2i(clamp(n, 0, i32(u.points) - 1), i32(row)), 0);
}

// A smooth curve through the points.
fn curve(row: u32, n: u32) -> vec4f {
    let i = i32(n / FINER);
    let f = f32(n % FINER) / f32(FINER);
    let a = point(row, i - 1); let b = point(row, i); let c = point(row, i + 1); let d = point(row, i + 2);
    return b + 0.5 * f * (c - a + f * (2.0 * a - 5.0 * b + 4.0 * c - d + f * (3.0 * (b - c) + d - a)));
}

fn random(n: u32) -> f32 {
    var x = n * 0x9e3779b9u;
    x = (x ^ (x >> 16u)) * 0x21f0aaadu;
    x = (x ^ (x >> 15u)) * 0x735a2d97u;
    return f32((x ^ (x >> 15u)) >> 8u) / 16777216.0;
}

// Smooth noise from 0 to 1, over the flashes and along the thread.
fn uneven(flash: u32, every: u32, along: f32, seed: u32) -> f32 {
    let n = flash / every;
    let m = u32(along);
    let f = smoothstep(0.0, 1.0, f32(flash % every) / f32(every));
    let g = smoothstep(0.0, 1.0, fract(along));
    let s = seed * 7919u;
    let a = mix(random(n + s + m * 104729u), random(n + 1u + s + m * 104729u), f);
    let b = mix(random(n + s + (m + 1u) * 104729u), random(n + 1u + s + (m + 1u) * 104729u), f);
    return mix(a, b, g);
}

fn place(p: vec2f) -> vec4f {
    let aspect = u.size.x / u.size.y;
    return vec4f(p.x / aspect * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
}

// One flash of one thread, for the stored picture. A flash is one line. All the veils are made of these.
@vertex
fn vs_flash(@builtin(vertex_index) v: u32, @builtin(instance_index) instance: u32) -> Line {
    let thread = instance % u.threads;
    let flash = instance / u.threads;
    let step = flash / u.flashes;
    let f = (f32(flash % u.flashes) + 1.0) / f32(u.flashes);
    let row = step * u.threads + thread;
    let n = v / 2u;
    let info = point_info(row);
    let was = curve(row, n);
    let now = curve(row + u.threads, n);
    let p = mix(was, now, f);
    let along = curve(row + u.threads, n + 1u).xy - curve(row + u.threads, max(n, 1u) - 1u).xy;
    let normal = normalize(vec2f(-along.y, along.x) + vec2f(1e-9, 0.0));

    let number = u.first_flash + flash;
    let seed = u32(info.y * 10.0);
    let far = f32(n) / f32(FINER * (u.points - 1u));
    // Slow places gather more light, which makes the edges of the folds. At rest nothing burns in.
    let went = abs(dot(now.xy - was.xy, normal));
    let speed = went * u.rate;
    let moving = speed / (speed + CALM);
    // A veil fades out toward the points, or it would end in a hard edge where a point drifted along.
    let ends = smoothstep(0.0, 0.16, min(far, 1.0 - far));
    // The thread never burns evenly, which leaves fine fibers and broad folds. Nothing here repeats.
    let fine = uneven(number, 4u, far * 5.0, seed);
    let middle = uneven(number, 19u, far * 6.0, seed + 31u);
    let broad = uneven(number, 97u, far * 3.0, seed + 57u);
    let silk = (0.3 + 1.4 * fine) * (0.25 + 1.5 * middle) * (0.03 + 3.4 * pow(broad, 3.5));
    let age = f32(u.steps * u.flashes - 1u - flash);
    let light = p.z * moving * ends * silk * u.trail * info.z * pow(u.keep, age);

    var out: Line;
    // A fast thread is wide enough to reach the next flash, or the flashes would show as fine, even lines.
    let line = LINE * 0.68;
    out.thick = max(max(line, went / f32(u.flashes) * 0.85), 0.6 / u.size.y);
    let wide = out.thick * 2.6;
    out.side = select(-wide, wide, (v & 1u) == 1u);
    out.at = place(p.xy + normal * out.side);
    out.light = light * line / out.thick;
    out.hue = info.x + info.w * (far - 0.5) + 0.12 * (broad - 0.5);
    // Nothing to draw where it is dark.
    if light <= 0.0 { out.at = place(p.xy); }
    return out;
}

fn point_info(row: u32) -> vec4f {
    return textureLoad(paths, vec2i(i32(u.points), i32(row)), 0);
}

// From cold to hot: teal, blue, violet, rose, amber.
fn color_of(hue: f32) -> vec3f {
    let h = clamp(hue, 0.0, 1.0) * 4.0;
    let teal = vec3f(0.06, 0.8, 1.0);
    let blue = vec3f(0.12, 0.32, 1.5);
    let violet = vec3f(0.55, 0.2, 1.5);
    let rose = vec3f(1.35, 0.22, 0.75);
    let amber = vec3f(1.5, 0.6, 0.14);
    var c = mix(teal, blue, smoothstep(0.0, 1.0, h));
    c = mix(c, violet, smoothstep(1.0, 2.0, h));
    c = mix(c, rose, smoothstep(2.0, 3.0, h));
    return mix(c, amber, smoothstep(3.0, 4.0, h));
}

@fragment
fn fs_flash(in: Line) -> @location(0) vec4f {
    let x = in.side / in.thick;
    let light = in.light * exp(-x * x);
    return vec4f(color_of(in.hue) * light, 0.0);
}

fn between(thread: u32, n: u32) -> vec4f {
    return mix(curve(thread, n), curve(u.threads + thread, n), u.ahead);
}

// The threads as they are now, between the last two steps, so that they glide on a fast screen.
@vertex
fn vs_thread(@builtin(vertex_index) v: u32, @builtin(instance_index) thread: u32) -> Line {
    let row = u.threads + thread;
    let n = v / 2u;
    let info = point_info(row);
    let p = between(thread, n);
    let along = between(thread, n + 1u).xy - between(thread, max(n, 1u) - 1u).xy;
    let normal = normalize(vec2f(-along.y, along.x) + vec2f(1e-9, 0.0));
    var out: Line;
    out.thick = LINE * p.w;
    let wide = out.thick * 6.0 + 1.5 / u.size.y;
    out.side = select(-wide, wide, (v & 1u) == 1u);
    out.at = place(p.xy + normal * out.side);
    out.light = p.z;
    out.hue = info.x + info.w * (f32(n) / f32(FINER * (u.points - 1u)) - 0.5);
    if out.light <= 0.0 { out.at = place(p.xy); }
    return out;
}

@fragment
fn fs_thread(in: Line) -> @location(0) vec4f {
    let pixel = 0.6 / u.size.y;
    let wide = max(in.thick, pixel);
    let x = abs(in.side) / wide;
    let end = max(0.0, 1.0 - x / 6.0);
    let core = 2.6 * exp(-x * x * x);
    let heat = 1.3 * exp(-x * x * 2.2);
    let glow = 0.5 * exp(-x * 1.1) * end * end;
    let light = in.light * (in.thick / wide);
    let color = color_of(in.hue) * core + vec3f(1.0) * heat * in.light + color_of(in.hue) * glow;
    return vec4f(1.0 - exp(-color * light), 0.0);
}

struct Spot {
    @builtin(position) at: vec4f,
    @location(0) p: vec2f,
    @location(1) @interpolate(flat) light: f32,
}

// The bright points. Their places are in the two rows after the threads.
@vertex
fn vs_source(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Spot {
    let row = i32(2u * u.threads);
    let s = mix(textureLoad(paths, vec2i(i32(i), row), 0), textureLoad(paths, vec2i(i32(i), row + 1), 0), u.ahead);
    var out: Spot;
    out.p = vec2f(f32(v & 1u), f32(v >> 1u)) * 2.0 - 1.0;
    out.at = place(s.xy + out.p * 0.05);
    out.light = s.z;
    return out;
}

@fragment
fn fs_source(in: Spot) -> @location(0) vec4f {
    let r = length(in.p);
    let end = max(0.0, 1.0 - r);
    let light = 2.6 * exp(-r * r * 180.0) + 0.34 * end * end * end;
    return vec4f(1.0 - exp(-vec3f(0.9, 0.8, 1.6) * light * in.light), 0.0);
}

@vertex
fn vs(@builtin(vertex_index) v: u32) -> @builtin(position) vec4f {
    return vec4f(f32(v & 1u) * 4.0 - 1.0, f32(v >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Takes the same tiny bit from everything, so that the last of the light goes out.
@fragment
fn fs_fade() -> @location(0) vec4f {
    return vec4f(0.00001 * f32(u.steps));
}

@fragment
fn fs_show(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let light = max(textureSampleLevel(stored, smooth_sampler, at.xy / u.size, 0.0).rgb - 0.004, vec3f(0.0));
    // Faint light goes darker still, so that overlapping veils keep their depth.
    let sum = light.r + light.g + light.b;
    let deep = light * sum / (sum + 0.35);
    let most = max(deep.r, max(deep.g, deep.b));
    let color = deep / (1.0 + most / CEILING);
    return vec4f(1.0 - exp(-color), 1.0);
}
