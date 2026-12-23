// Post-processing shader: Three.js UnrealBloom (5-mip separable bilinear Gaussian),
// chromatic aberration, and Overlay film grain (matching `src/shaders/effectsPipeline.js`
// and `three/addons/tsl/display/BloomNode.js`).

override KERNEL_IDX: u32 = 0u;

struct PostFxUniforms {
    inv_size: vec2<f32>,
    direction: vec2<f32>,

    threshold: f32,
    smooth_width: f32,
    radius: f32,
    strength: f32,

    ca_offset: vec2<f32>,
    grain_opacity: f32,
    time: f32,

    flags: u32, // bit 0 = use_ca, bit 1 = use_grain
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

@group(0) @binding(0) var<uniform> p: PostFxUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

// Composite-only additional mip bindings
@group(0) @binding(3) var blur1_tex: texture_2d<f32>;
@group(0) @binding(4) var blur2_tex: texture_2d<f32>;
@group(0) @binding(5) var blur3_tex: texture_2d<f32>;
@group(0) @binding(6) var blur4_tex: texture_2d<f32>;
@group(0) @binding(7) var graded_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) vid: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uvs = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(2.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(positions[vid], 0.0, 1.0);
    out.uv = uvs[vid];
    return out;
}

// --- BLOOM SUB-PASS 1: LUMINOSITY HIGH-PASS ---

@fragment
fn fs_bloom_highpass(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0);
    // Three.js TSL luminance() weights
    let v = dot(c.rgb, vec3<f32>(0.2125, 0.7154, 0.0721));
    let alpha = smoothstep(p.threshold, p.threshold + p.smooth_width, v);
    return mix(vec4<f32>(0.0), c, alpha);
}

// --- BLOOM SUB-PASSES 2..11: SEPARABLE BILINEAR GAUSSIAN BLUR ---
// Exact BloomNode.js coefficients for kernelRadius = [6, 10, 14, 18, 22], sigma = R / 3.0,
// merged into linear-filtered tap pairs: offset = (i*wa + (i+1)*wb)/(wa+wb), weight = wa+wb.

fn gaussian_coeff(i: f32, sigma: f32) -> f32 {
    return 0.39894 * exp(-0.5 * i * i / (sigma * sigma)) / sigma;
}

@fragment
fn fs_bloom_blur(in: VsOut) -> @location(0) vec4<f32> {
    var radius_i: i32 = 6;
    if (KERNEL_IDX == 1u) {
        radius_i = 10;
    } else if (KERNEL_IDX == 2u) {
        radius_i = 14;
    } else if (KERNEL_IDX == 3u) {
        radius_i = 18;
    } else if (KERNEL_IDX == 4u) {
        radius_i = 22;
    }

    let sigma = f32(radius_i) / 3.0;
    let center_w = gaussian_coeff(0.0, sigma);
    var sum = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0).rgb * center_w;

    for (var i: i32 = 1; i < radius_i; i = i + 2) {
        let wa = gaussian_coeff(f32(i), sigma);
        let wb = select(0.0, gaussian_coeff(f32(i + 1), sigma), (i + 1) < radius_i);
        let w = wa + wb;
        let off = (f32(i) * wa + f32(i + 1) * wb) / w;
        let uv_offset = p.direction * p.inv_size * off;
        let s1 = textureSampleLevel(src_tex, linear_sampler, in.uv + uv_offset, 0.0).rgb;
        let s2 = textureSampleLevel(src_tex, linear_sampler, in.uv - uv_offset, 0.0).rgb;
        sum = sum + (s1 + s2) * w;
    }

    return vec4<f32>(sum, 1.0);
}

// --- BLOOM SUB-PASS 12: 5-MIP COMPOSITE + ADD ONTO GRADED ---

fn lerp_bloom_factor(factor: f32, radius: f32) -> f32 {
    let mirror_factor = 1.2 - factor;
    return mix(factor, mirror_factor, radius);
}

@fragment
fn fs_bloom_composite(in: VsOut) -> @location(0) vec4<f32> {
    let c0 = lerp_bloom_factor(1.0, p.radius) * textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0).rgb;
    let c1 = lerp_bloom_factor(0.8, p.radius) * textureSampleLevel(blur1_tex, linear_sampler, in.uv, 0.0).rgb;
    let c2 = lerp_bloom_factor(0.6, p.radius) * textureSampleLevel(blur2_tex, linear_sampler, in.uv, 0.0).rgb;
    let c3 = lerp_bloom_factor(0.4, p.radius) * textureSampleLevel(blur3_tex, linear_sampler, in.uv, 0.0).rgb;
    let c4 = lerp_bloom_factor(0.2, p.radius) * textureSampleLevel(blur4_tex, linear_sampler, in.uv, 0.0).rgb;

    let bloom_rgb = (c0 + c1 + c2 + c3 + c4) * p.strength;
    let base = textureSampleLevel(graded_tex, linear_sampler, in.uv, 0.0);
    return vec4<f32>(base.rgb + bloom_rgb, base.a);
}

// --- FINAL POST PASS: CHROMATIC ABERRATION + OVERLAY FILM GRAIN ---

@fragment
fn fs_final_post(in: VsOut) -> @location(0) vec4<f32> {
    var col = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0);

    // Bit 0: chromatic aberration
    if ((p.flags & 1u) != 0u) {
        let r = textureSampleLevel(src_tex, linear_sampler, in.uv + p.ca_offset, 0.0).r;
        let b = textureSampleLevel(src_tex, linear_sampler, in.uv - p.ca_offset, 0.0).b;
        col = vec4<f32>(r, col.g, b, col.a);
    }

    // Bit 1: overlay film grain
    if ((p.flags & 2u) != 0u && p.grain_opacity > 0.0) {
        let seed = in.uv + vec2<f32>(fract(p.time * 0.6180339));
        let n = fract(sin(dot(seed, vec2<f32>(12.9898, 78.233))) * 43758.5453);
        let base = col.rgb;
        let darken = base * n * 2.0;
        let lighten = vec3<f32>(1.0) - (vec3<f32>(1.0) - base) * (1.0 - n) * 2.0;
        let overlay = mix(darken, lighten, step(vec3<f32>(0.5), base));
        col = vec4<f32>(mix(base, overlay, p.grain_opacity), col.a);
    }

    return col;
}
