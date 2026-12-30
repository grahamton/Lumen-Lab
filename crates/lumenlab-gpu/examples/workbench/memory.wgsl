// Put behind a prototype with memory, which has to have `fn seed(p: vec2<f32>) -> vec4<f32>` and
// `fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32>`.
@group(0) @binding(1) var stored: texture_2d<f32>;
@group(0) @binding(2) var mirrored: sampler;

/// The memory at a cell, as the last step left it. Beyond the border, the border goes on.
fn at(cell: vec2<i32>) -> vec4<f32> {
    return textureLoad(stored, clamp(cell, vec2<i32>(0), vec2<i32>(textureDimensions(stored)) - 1), 0);
}

/// The memory at a place, soft between the cells. Beyond the border it goes on in mirrors.
fn grown(p: vec2<f32>) -> vec4<f32> {
    let q = p - 0.5;
    return textureSampleLevel(stored, mirrored, vec2<f32>(q.x * 0.5625, -q.y) + 0.5, 0.0);
}

fn place_of(pixel: vec4<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(stored));
    return (pixel.xy - 0.5 * size) * vec2<f32>(1.0, -1.0) / size.y + 0.5;
}

@fragment
fn workbench_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    return seed(place_of(pixel));
}

@fragment
fn workbench_grow(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    return grow(vec2<i32>(pixel.xy), place_of(pixel));
}
