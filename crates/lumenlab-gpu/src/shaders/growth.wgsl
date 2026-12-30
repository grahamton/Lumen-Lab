// What every pattern that remembers its last frame shares (`growth.rs`). Its own rules follow after
// this file: `fs_seed`, one entry point for each pass of a step, and `fs_develop`.

struct GrowthUniforms {
    /// Size of the stored picture.
    size: vec2<f32>,
    /// Clock of the growth in seconds. Only the pattern itself moves it on.
    time: f32,
    /// How strongly the magnet pulls, 0 to 1.
    magnet: f32,
    /// Complexity (for Ice Dye the height of its pieces), Detail and the controls that only this pattern has, 0 to 100.
    settings: vec2<f32>,
    /// How far this step is between the last frame and this one, 0 to 1.
    between: f32,
    /// How much larger the picture is shown than it is stored. Only Ice Dye has it.
    zoom: f32,
    own: vec4<f32>,
    /// How strongly the kick, bass, mids and highs hit now, 0 to 1.
    music: vec4<f32>,
}

@group(0) @binding(0) var<uniform> g: GrowthUniforms;
@group(0) @binding(1) var stored: texture_2d<f32>;
/// Where the magnet is and was one frame ago, in pattern space.
@group(0) @binding(2) var pointer: texture_2d<f32>;

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(select(-1.0, 3.0, vid == 1u), select(-1.0, 3.0, vid == 2u));
    return vec4<f32>(p, 0.0, 1.0);
}

/// The stored picture at a cell. Beyond the border, the border goes on.
fn at(cell: vec2<i32>) -> vec4<f32> {
    return textureLoad(stored, clamp(cell, vec2<i32>(0), vec2<i32>(g.size) - 1), 0);
}

/// From a pixel of a target `size` large to the place in the pattern: y up, 1 high, middle at 0.
fn place_of(pixel: vec4<f32>, size: vec2<f32>) -> vec2<f32> {
    let from_middle = pixel.xy - 0.5 * size;
    return vec2<f32>(from_middle.x, -from_middle.y) / size.y;
}
