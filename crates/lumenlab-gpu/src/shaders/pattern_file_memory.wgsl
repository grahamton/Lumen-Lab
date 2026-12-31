// Put behind the shader of a pattern file with memory, which has to have
// `fn seed(p: vec2<f32>) -> vec4<f32>` and `fn grow(cell: vec2<i32>, p: vec2<f32>) -> vec4<f32>`.
@group(0) @binding(1) var stored: texture_2d<f32>;

/// The memory at a cell, as the last step left it. Beyond the border, the border goes on.
fn at(cell: vec2<i32>) -> vec4<f32> {
    return textureLoad(stored, clamp(cell, vec2<i32>(0), vec2<i32>(textureDimensions(stored)) - 1), 0);
}

fn mirrored_cell(cell: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(stored));
    // Whole numbers below 0 keep their sign in %.
    let turn = ((cell % (2 * size)) + 2 * size) % (2 * size);
    return textureLoad(stored, min(turn, 2 * size - 1 - turn), 0);
}

/// The memory at a place, soft between the cells. Beyond the border it goes on in mirrors.
/// Mixed here, as not every graphics card can do that with numbers this exact.
fn grown(p: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(stored));
    let place = vec2<f32>((p.x - 0.5) * 0.5625, 0.5 - p.y) * size + 0.5 * size - 0.5;
    let cell = vec2<i32>(floor(place));
    let f = fract(place);
    return mix(
        mix(mirrored_cell(cell), mirrored_cell(cell + vec2<i32>(1, 0)), f.x),
        mix(mirrored_cell(cell + vec2<i32>(0, 1)), mirrored_cell(cell + vec2<i32>(1, 1)), f.x),
        f.y,
    );
}

fn place_of(pixel: vec4<f32>) -> vec2<f32> {
    let size = vec2<f32>(textureDimensions(stored));
    return (pixel.xy - 0.5 * size) * vec2<f32>(1.0, -1.0) / size.y + 0.5;
}

@fragment
fn fs_seed(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    return seed(place_of(pixel));
}

@fragment
fn fs_grow(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    return grow(vec2<i32>(pixel.xy), place_of(pixel));
}
