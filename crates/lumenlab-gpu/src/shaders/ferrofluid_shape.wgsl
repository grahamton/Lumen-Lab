// The parts of Ferrofluid that its growth and its look have to agree on. Places are measured from
// the middle, y up, with a height of 1.

/// Half the size of the stored fluid.
const FLUID_HALF: vec2<f32> = vec2<f32>(0.8888889, 0.5);
/// Beyond it, the outer part of this width goes on to and fro. So there are no seams, and no second
/// mound comes into view.
const FLUID_BORDER: vec2<f32> = vec2<f32>(0.6, 0.24);

/// xy: the place in the stored fluid that is shown at `q`. zw: -1 where it is seen in a mirror.
fn fold_fluid(q: vec2<f32>) -> vec4<f32> {
    let beyond = max(abs(q) - FLUID_HALF, vec2<f32>(0.0)) / FLUID_BORDER;
    let turn = beyond - 2.0 * floor(beyond * 0.5);
    let back = 1.0 - abs(1.0 - turn);
    let place = select(q, sign(q) * (FLUID_HALF - FLUID_BORDER * back), beyond > vec2<f32>(0.0));
    let mirrored = beyond > vec2<f32>(0.0) & turn < vec2<f32>(1.0);
    return vec4<f32>(place, select(vec2<f32>(1.0), vec2<f32>(-1.0), mirrored));
}

struct Fluid {
    time: f32,
    bass: f32,
    /// 1 as designed. 0 has none.
    spikes: f32,
    mound: f32,
    /// How the uneven outline of the mound is turned: the cosine and sine for its 3 and its 5 bumps.
    turned: vec4<f32>,
}

/// `own`: the Spikes, Center and Shine faders, 0 to 100.
fn fluid_of(time: f32, bass: f32, own: vec4<f32>) -> Fluid {
    let turned = vec4<f32>(cos(time * 0.23), sin(time * 0.23), cos(time * 0.31), -sin(time * 0.31));
    return Fluid(time, bass, own.x * 0.02, own.y * 0.02, turned);
}

struct Spike {
    /// From the middle of the nearest spike.
    away: vec2<f32>,
    /// 0 where there is none.
    size: f32,
    /// Random, 0 to 1.
    number: f32,
}

fn mound_radius(f: Fluid) -> f32 {
    return (0.13 + 0.05 * f.bass) * f.mound;
}

/// The direction `a`, turned by the angle of `b`.
fn turned_by(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

/// How much black fluid stands here, 0 to 1: the mound in the middle, or what the magnet pulled.
fn pool_at(u: vec2<f32>, pulled: f32, f: Fluid) -> f32 {
    let radius = mound_radius(f);
    if (radius < 0.004) {
        return pulled;
    }
    let r = length(u);
    if (r > 1.6 * radius) {
        return pulled;
    }
    // Never quite round. This runs often, so the waves around it come from products.
    let one = u / max(r, 1e-5);
    let two = turned_by(one, one);
    let three = turned_by(two, one);
    let five = turned_by(three, two);
    let uneven = 1.0 + 0.09 * dot(three.yx, f.turned.xy) + 0.07 * dot(five.yx, f.turned.zw);
    return max(pulled, 1.0 - smoothstep(0.5, 1.3, r / (radius * uneven)));
}

/// The nearest of the black spikes, which stand on a loose grid of hexagons and sway.
fn spike_at(u: vec2<f32>, f: Fluid) -> Spike {
    let per_height = 5.6;
    let grid = vec2<f32>(1.0, 1.7320508);
    let q = u * per_height;
    let cell_a = floor(q / grid);
    let cell_b = floor((q - grid * 0.5) / grid);
    let a = q - (cell_a + 0.5) * grid;
    let b = q - (cell_b + 1.0) * grid;
    let is_a = dot(a, a) < dot(b, b);
    let cell = select(vec2<i32>(cell_b) * 2 + 1, vec2<i32>(cell_a) * 2, is_a);
    let away = select(b, a, is_a);
    let random = cell_random(cell, 9);
    let sway = 0.15 * vec2<f32>(
        sin(f.time * 0.35 + random.x * 6.28),
        cos(f.time * 0.3 + random.x * 17.0),
    );
    let middle = (q - away + sway) / per_height;
    // Not in the mound.
    let clear = mound_radius(f) + 0.065 * min(f.mound, 1.0);
    let size = min((0.016 + 0.018 * f.bass) * (0.8 + 0.45 * random.x) * f.spikes, 0.055)
        * smoothstep(clear - 0.001, clear + 0.04 * min(f.mound, 1.0), length(middle));
    return Spike((away - sway) / per_height, size, random.x);
}

/// How far the uneven foot of a spike reaches in the direction of this place.
fn spike_foot(s: Spike) -> f32 {
    let one = s.away / max(length(s.away), 1e-5);
    let three = turned_by(turned_by(one, one), one);
    let seven = turned_by(turned_by(three, three), one);
    let phase = vec2<f32>(cos(s.number * 30.0), sin(s.number * 30.0));
    return s.size * 1.25 * (1.0 + 0.09 * dot(three.yx, phase) + 0.05 * dot(seven.yx, phase));
}
