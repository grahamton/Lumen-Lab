fn hash(p: vec2<f32>) -> f32 {
    var q = fract(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let s = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), s.x),
        mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), s.x), s.y);
}
// Shot silk: warp and weft have different colors, and which one shows depends on how the cloth is folded.
fn cloth(p: vec2<f32>) -> f32 {
    let t = u.gen_time * 0.12;
    let bend = vec2(noise(p * 1.3 + vec2(t, 4.0)), noise(p * 1.3 + vec2(9.0, -t))) - 0.5;
    let q = p + bend * 0.7;
    // Long folds that run down at a slant and die out here and there.
    let across = dot(q, vec2(0.88, 0.47));
    let along = dot(q, vec2(-0.47, 0.88));
    let a = sin(across * 7.0 + 2.2 * noise(vec2(along * 1.1, across * 0.8 + t)) + t * 2.0);
    let b = sin(across * 17.0 - along * 3.0 + 5.0 * noise(q * 1.7 - t));
    let deep = 0.35 + 0.65 * noise(q * 1.4 + 20.0);
    let c = sin(across * 29.0 + along * 5.0 + 6.0 * noise(q * 2.6 + t + 40.0));
    return (0.062 * a + 0.022 * b * deep + 0.006 * c * deep * deep) * (0.6 + 0.7 * u.music.y);
}
fn sheen(along: vec3<f32>, half_way: vec3<f32>, sharp: f32) -> f32 {
    let c = dot(along, half_way);
    return pow(max(1.0 - c * c, 0.0), sharp);
}
fn pattern(p: vec2<f32>) -> vec3<f32> {
    let e = 0.004;
    let h = cloth(p);
    let slope = vec2(cloth(p + vec2(e, 0.0)) - h, cloth(p + vec2(0.0, e)) - h) / e;
    let n = normalize(vec3(-slope, 1.0));
    // Threads lie on the cloth, so they bunch up where it turns away.
    let count = mix(60.0, 220.0, u.gen_params.x * 0.01);
    let turned = mat2x2<f32>(0.966, 0.259, -0.259, 0.966);
    let q = turned * (p + slope * 0.022) * count;
    let id = floor(q);
    let f = q - id - 0.5;
    // A twill: over two, under two, one further in every row. It draws the slanted ribs of denim.
    let step_at = (id.x + id.y) - 4.0 * floor((id.x + id.y) / 4.0);
    let warp_over = step_at < 1.5;
    // How far along its float the thread on top is, -1 to 1.
    let float_x = select(step_at - 2.0, step_at, warp_over);
    let on = select(f.x, f.y, warp_over);
    let side = select(f.y, f.x, warp_over);
    let place = float_x - 0.5 + on;
    let round = clamp(side * 2.15, -1.0, 1.0);
    let gone = smoothstep(1.0, 0.8, abs(side * 2.15));
    let dive = place * 0.95;
    let axis = select(vec2(1.0, 0.0), vec2(0.0, 1.0), warp_over) * turned;
    let other = vec2(-axis.y, axis.x);
    // The thread follows the cloth and its own bend. Fibers are twisted around it.
    let twist = (noise(vec2(place * 3.0 + round * 5.0, id.x * 7.0 + id.y * 13.0 + round * 3.0)) - 0.5) * 0.5;
    let along = normalize(vec3(axis + other * twist, dot(axis, slope) - dive * 0.3));
    let up = normalize(n + vec3(other * round * 0.5, 0.0) + vec3(axis * dive * 0.25, 0.0));
    let t = u.gen_time * 0.2;
    let lamp = normalize(vec3(0.95 * cos(t + 0.3), 0.95 * sin(t + 0.3), 0.6));
    let half_way = normalize(lamp + vec3(0.0, 0.0, 1.0));
    let rim = normalize(vec3(-0.9, 0.25, 0.45));
    let half_rim = normalize(rim + vec3(0.0, 0.0, 1.0));
    let warp = vec3(1.0, 0.13, 0.03);
    let weft = vec3(0.0, 0.3, 0.62);
    let dye = select(weft, warp, warp_over);
    let shine = select(vec3(0.2, 0.85, 1.0), vec3(1.0, 0.55, 0.2), warp_over);
    let vary = 0.8 + 0.4 * hash(select(vec2(id.y, 3.0), vec2(id.x, 8.0), warp_over));
    let lit = max(dot(up, lamp), 0.0);
    let deep = smoothstep(-0.08, 0.03, h);
    let bite = 0.35 + 0.65 * sqrt(max(1.0 - dive * dive * 0.55, 0.0));
    var c = dye * (0.1 + lit * lit) * 0.9;
    c += shine * sheen(along, half_way, 22.0) * lit * (1.9 + 0.5 * u.music.w);
    c += mix(dye, vec3(0.7, 0.35, 0.9), 0.5) * sheen(along, half_rim, 14.0) * max(dot(up, rim), 0.0) * 1.3;
    c *= vary * gone * bite * mix(0.16, 1.0, deep);
    return pow(c / (1.0 + 0.35 * c), vec3(1.0 / 1.6));
}
