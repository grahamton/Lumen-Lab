// Random values and soft noise, for every shader that needs them.

/// Random bits of one cell. Whole numbers, so that they are the same on every graphics card and for
/// every pixel. With fractions, two pixels can disagree on a cell, which cuts through the picture.
fn cell_bits(cell: vec2<i32>, seed: i32) -> u32 {
    let c = bitcast<vec2<u32>>(cell);
    var h = (c.x * 0x8da6b343u) ^ (c.y * 0xd8163841u) ^ (bitcast<u32>(seed) * 0xcb1ab31fu);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return h ^ (h >> 15u);
}

/// Random value of one cell, -1 to 1.
fn grain_cell(cell: vec2<i32>, seed: i32) -> f32 {
    return f32(cell_bits(cell, seed) >> 8u) / 8388607.5 - 1.0;
}

/// Two random values of one cell, 0 to 1.
fn cell_random(cell: vec2<i32>, seed: i32) -> vec2<f32> {
    let h = cell_bits(cell, seed);
    return vec2<f32>(f32(h >> 16u), f32(h & 0xffffu)) / 65536.0;
}

/// Soft noise with one value for each cell.
fn grain_noise(p: vec2<f32>, seed: i32) -> f32 {
    let cell = vec2<i32>(floor(p));
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(grain_cell(cell, seed), grain_cell(cell + vec2<i32>(1, 0), seed), s.x),
        mix(grain_cell(cell + vec2<i32>(0, 1), seed), grain_cell(cell + vec2<i32>(1, 1), seed), s.x),
        s.y,
    );
}
