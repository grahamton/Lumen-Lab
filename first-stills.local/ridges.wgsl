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
// A landscape that is only drawn in lines of light, one behind the other.
fn land(w: vec2<f32>) -> f32 {
    let bend = noise(w * 0.8 + 7.0) * 0.9;
    let q = w + vec2(bend, -bend * 0.6);
    var sum = 0.0;
    var size = 0.55;
    var at = q * 1.35;
    var rough = 1.0;
    let more = 0.36 + 0.2 * u.gen_params.y * 0.01;
    for (var i = 0; i < 5; i++) {
        // Folded noise has sharp crests.
        let r = 1.02 - sqrt(pow(noise(at) * 2.0 - 1.0, 2.0) + 0.004);
        let crest = r * r;
        sum += crest * size * rough;
        rough = clamp(crest * 1.5, 0.0, 1.0);
        at = mat2x2<f32>(1.62, 1.18, -1.18, 1.62) * at + 3.1;
        size *= more;
    }
    // A valley to fly through.
    let valley = smoothstep(0.02, 0.95, abs(w.x + 0.22 * sin(w.y * 0.7)));
    return sum * sum * (0.16 + 0.95 * valley) * (0.62 + 0.5 * u.music.y);
}
fn pattern(p: vec2<f32>) -> vec3<f32> {
    let s = p - 0.5;
    let e = pixel_size();
    let rows = 96.0;
    let apart = 5.2 / rows;
    let gone = u.gen_time * 0.22 / apart;
    let row = floor(gone);
    var c = vec3(0.0);
    var open = 1.0;
    for (var i = 0; i < 96; i++) {
        let z = (f32(i) + 1.0 - fract(gone)) * apart;
        let d = 0.55 + z;
        let x = s.x * d * 1.15;
        let deep = (row + f32(i) + 1.0) * apart;
        let base = 0.2 - 0.5 / d;
        // Nothing reaches this high, so the row can't be seen here.
        if (s.y > base + 0.95 / d) { continue; }
        let dx = 0.004 * d;
        let low = smoothstep(-0.2, 1.5, z);
        let h = land(vec2(x, deep)) * low;
        let h2 = land(vec2(x + dx, deep)) * low;
        let tall = 0.62 / d;
        let lean = (h2 - h) * tall / (dx / (d * 1.15));
        let q = (s.y - base - h * tall) / sqrt(1.0 + lean * lean);
        let near = 1.0 - smoothstep(0.2, 5.0, z);
        let thin = max(0.00125 / sqrt(d), 0.55 * e);
        let line = 1.0 - smoothstep(thin - 0.5 * e, thin + e, abs(q));
        let glow = exp(-abs(q) * sqrt((1.0 + lean * lean) / (1.0 + min(lean * lean, 1.5))) / (0.003 + 0.003 / d)) * 0.13;
        // Light comes from the left, low over the land.
        let lit = 0.16 + 1.15 * smoothstep(-0.3, 1.6, lean);
        let high = smoothstep(0.08, 0.62, h);
        var dye = mix(vec3(0.02, 0.2, 0.62), vec3(0.75, 0.1, 0.42), smoothstep(0.0, 0.45, high));
        dye = mix(dye, vec3(1.0, 0.66, 0.26), smoothstep(0.4, 1.0, high));
        let fade = smoothstep(0.0, 0.25, z) * (0.12 + 0.88 * near);
        let spark = 1.0 + 2.2 * u.music.w * pow(high, 2.0);
        c += open * dye * lit * fade * spark * (line * 1.35 + glow);
        // The land hides what is behind it.
        open *= smoothstep(-e, e, q);
        if (open < 0.004) { break; }
    }
    // The last light behind the mountains.
    let sky = exp(-abs(s.y - 0.12) * 16.0) * exp(-s.x * s.x * 1.6);
    c += open * vec3(0.5, 0.12, 0.2) * sky * 0.45;
    return pow(1.0 - exp(-c * 1.5), vec3(1.0 / 1.45));
}
