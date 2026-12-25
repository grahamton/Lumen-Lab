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
// Drops fall into dark water, and only the rings catch the colored lamps above it.
struct Water { slope: vec2<f32>, high: f32 };
fn water(p: vec2<f32>) -> Water {
    var out = Water(vec2(0.0), 0.0);
    for (var i = 0; i < 14; i++) {
        let k = f32(i);
        let life = 6.5;
        let clock = u.gen_time / life + k / 14.0;
        let age = fract(clock) * life;
        let turn = floor(clock);
        let at = (vec2(hash(vec2(k, turn)), hash(vec2(turn + 17.0, k * 3.0))) - 0.5) * vec2(3.2, 2.6);
        let v = p - at;
        let r = length(v) + 0.0001;
        let front = age * 0.36;
        // Short waves run ahead, long ones follow.
        let back = front - r;
        let near = back * 1.0;
        let pack = smoothstep(-0.03, 0.05, near) * exp(-max(near, 0.0) * 2.1);
        let wave = 62.0 + 40.0 * exp(-max(near, 0.0) * 5.0);
        let size = 0.0105 * (0.5 + 0.9 * u.music.y) * exp(-age * 0.42) / sqrt(0.25 + r * 1.6)
            * (0.55 + 0.9 * hash(vec2(k * 5.0, turn)));
        out.high += size * pack * sin(back * wave);
        out.slope -= v / r * size * pack * wave * cos(back * wave);
    }
    // The pool is never quite still.
    let t = u.gen_time * 0.35;
    let e = 0.02;
    let q = p * 2.3 + vec2(t, -t * 0.7);
    let calm = noise(q);
    out.slope += vec2(noise(q + vec2(e, 0.0)) - calm, noise(q + vec2(0.0, e)) - calm) / e * 0.045;
    return out;
}
fn lamp(d: vec3<f32>, at: vec3<f32>, wide: f32) -> f32 {
    let c = 1.0 - dot(d, normalize(at));
    return exp(-c / wide) + 0.035 * exp(-c / (wide * 7.0));
}
fn room(d: vec3<f32>) -> vec3<f32> {
    let s = u.gen_time * 0.07;
    var c = vec3(1.0, 0.36, 0.08) * 2.6 * lamp(d, vec3(0.75 * cos(s), 1.0, 0.75), 0.006);
    c += vec3(0.05, 0.62, 0.8) * 1.9 * lamp(d, vec3(-0.95, 1.0 + 0.2 * sin(s), 0.5), 0.009);
    c += vec3(0.95, 0.1, 0.42) * 1.8 * lamp(d, vec3(0.1, 1.0, 1.75), 0.006);
    c += vec3(0.9, 0.92, 1.0) * 3.2 * lamp(d, vec3(-0.25, 1.0, -0.05), 0.0016);
    c += vec3(0.004, 0.016, 0.035) * smoothstep(-0.2, 1.0, d.z);
    return c;
}
fn pattern(p: vec2<f32>) -> vec3<f32> {
    // Looks down at a slant.
    let s = p - 0.5;
    let eye = vec3(0.0, 1.5, -1.05);
    let front = normalize(vec3(0.0, -1.0, 0.72));
    let up = normalize(vec3(0.0, 0.72, 1.0));
    let ray = normalize(front * 1.35 + vec3(1.0, 0.0, 0.0) * s.x + up * s.y);
    let far = -eye.y / ray.y;
    let at = (eye + ray * far).xz;
    let w = water(at);
    let n = normalize(vec3(-w.slope.x, 1.0, -w.slope.y));
    let away = reflect(ray, n);
    let facing = max(-dot(ray, n), 0.0);
    let shine = 0.25 + 0.75 * pow(1.0 - facing, 3.0);
    var c = room(away) * (0.55 + shine);
    // A little light goes in and comes back out of the crests.
    c += vec3(0.0, 0.05, 0.075) * smoothstep(0.0, 0.02, w.high);
    c = 1.0 - exp(-c * 1.7);
    return pow(c, vec3(1.0 / 1.7));
}
