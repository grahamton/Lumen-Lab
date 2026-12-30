// Put behind a prototype, which has to have `fn pattern(p: vec2<f32>) -> vec3<f32>`.
// The names are those of `visualizer.wgsl`, so that an approved pattern fits into the app.
struct Uniforms {
    // Complexity, Detail and Pattern speed, 0 to 100.
    gen_params: vec3<f32>,
    // Seconds.
    gen_time: f32,
    // Kick, bass, mids and highs, 0 to 1. All of them follow the energy.
    music: vec4<f32>,
    resolution: vec2<f32>,
    // Seconds that one step of the memory takes.
    step: f32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

const PI: f32 = 3.14159265359;

/// How large a pixel is in `p`.
fn pixel_size() -> f32 {
    return 1.0 / u.resolution.y;
}

@vertex
fn workbench_vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn workbench_fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    // The middle is 0.5, 0.5, up is positive, and the picture is 1 high.
    let p = (at.xy - 0.5 * u.resolution) * vec2<f32>(1.0, -1.0) / u.resolution.y + 0.5;
    return vec4<f32>(pattern(p), 1.0);
}

