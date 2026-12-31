// Put behind the shader of a pattern file, which has to have `fn pattern(p: vec2<f32>) -> vec3<f32>`.
// The app and the workbench both use it. What is in here is what a pattern file can rely on, so names
// can be added but never changed.
struct Uniforms {
    // Complexity, Detail and Pattern Speed, 0 to 100. The time already follows Pattern Speed.
    gen_params: vec3<f32>,
    // Seconds.
    gen_time: f32,
    // Kick, lows, mids and highs, 0 to 1. The lows have the kick in them.
    music: vec4<f32>,
    // Of the picture, in pixels.
    resolution: vec2<f32>,
    // Seconds that one step of the memory takes.
    step: f32,
    unused: f32,
    // The faders of the file, 0 to 100.
    own: array<vec4<f32>, 4>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

const PI: f32 = 3.14159265359;

/// How large a pixel is in `p`.
fn pixel_size() -> f32 {
    return 1.0 / u.resolution.y;
}

/// 0 to 1, as everything below.
fn complexity() -> f32 {
    return u.gen_params.x * 0.01;
}

fn detail() -> f32 {
    return u.gen_params.y * 0.01;
}

/// A fader of the file. The first is 1.
fn fader(number: i32) -> f32 {
    let i = clamp(number, 1, 16) - 1;
    return u.own[i / 4][i % 4] * 0.01;
}

fn kick() -> f32 {
    return u.music.x;
}

fn lows() -> f32 {
    return u.music.y;
}

fn mids() -> f32 {
    return u.music.z;
}

fn highs() -> f32 {
    return u.music.w;
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_show(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    // The middle is 0.5, 0.5, up is positive, and the picture is 1 high.
    let p = (at.xy - 0.5 * u.resolution) * vec2<f32>(1.0, -1.0) / u.resolution.y + 0.5;
    return vec4<f32>(clamp(pattern(p), vec3<f32>(0.0), vec3<f32>(8.0)), 1.0);
}
