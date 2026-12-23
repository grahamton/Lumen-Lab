// GPU Projection Mapping Compositor, Arbitrary N-gon Polygon Mask,
// Multiply Ping-Pong Blend, Procedural Test Patterns, Blackout, and Blit.

struct CompositorUniforms {
    // The w of the first row is 1 if `mask_tex` limits the surface, that of the second is 1 to
    // show where the surface is lit instead of its picture.
    h_row0: vec4<f32>,
    h_row1: vec4<f32>,
    h_row2: vec4<f32>,

    opacity: f32,
    mask_count: u32,
    pattern_type: u32,
    pattern_mode: u32,

    viewport_size: vec2<f32>,
    blackout: u32,
    linearize_srgb: u32,

    // Packs 2 vertices per vec4 = up to 64 polygon mask vertices.
    mask_points: array<vec4<f32>, 32>,
}

@group(0) @binding(0) var<uniform> c: CompositorUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var dst_stage_tex: texture_2d<f32>;
@group(0) @binding(4) var mask_tex: texture_2d<f32>;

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

fn project_inv(p: vec2<f32>) -> vec3<f32> {
    let x = c.h_row0.x * p.x + c.h_row0.y * p.y + c.h_row0.z;
    let y = c.h_row1.x * p.x + c.h_row1.y * p.y + c.h_row1.z;
    let w = c.h_row2.x * p.x + c.h_row2.y * p.y + c.h_row2.z;
    return vec3<f32>(x, y, w);
}

fn get_mask_vertex(idx: u32) -> vec2<f32> {
    let packed = c.mask_points[idx >> 1u];
    if ((idx & 1u) == 0u) {
        return packed.xy;
    }
    return packed.zw;
}

fn dist_to_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-10);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

// Even-odd winding ray cast with 1px fwidth anti-aliased edge feathering.
fn eval_polygon_mask(uv: vec2<f32>) -> f32 {
    if (c.mask_count < 3u) {
        return 1.0;
    }

    let n = min(c.mask_count, 64u);
    var inside = false;
    var min_dist = 1e9;
    var j = n - 1u;

    for (var i: u32 = 0u; i < n; i = i + 1u) {
        let vi = get_mask_vertex(i);
        let vj = get_mask_vertex(j);

        let crosses = ((vi.y > uv.y) != (vj.y > uv.y))
            && (uv.x < (vj.x - vi.x) * (uv.y - vi.y) / (vj.y - vi.y + 1e-10) + vi.x);
        if (crosses) {
            inside = !inside;
        }
        min_dist = min(min_dist, dist_to_segment(uv, vj, vi));
        j = i;
    }

    let signed_dist = select(-min_dist, min_dist, inside);
    let aa = max(fwidth(uv.x) + fwidth(uv.y), 0.0005) * 0.5;
    return smoothstep(-aa, aa, signed_dist);
}

fn eval_surface_sample(viewport_uv: vec2<f32>) -> vec4<f32> {
    let proj = project_inv(viewport_uv);
    // Compute derivatives before any early return to keep control flow uniform for fwidth.
    let safe_w = select(1.0, proj.z, abs(proj.z) > 1e-6);
    let surf_uv = proj.xy / safe_w;
    var mask_alpha = eval_polygon_mask(surf_uv);
    if (c.h_row0.w > 0.5) {
        mask_alpha *= textureSampleLevel(mask_tex, linear_sampler, surf_uv, 0.0).r;
    }

    let in_bounds = proj.z > 1e-6
        && surf_uv.x >= 0.0 && surf_uv.x <= 1.0
        && surf_uv.y >= 0.0 && surf_uv.y <= 1.0;

    var texel = textureSampleLevel(src_tex, linear_sampler, clamp(surf_uv, vec2<f32>(0.0), vec2<f32>(1.0)), 0.0);
    if (c.h_row1.w > 0.5) {
        texel = vec4<f32>(0.1, 0.9, 1.0, 1.0);
    }
    let factor = select(0.0, c.opacity * mask_alpha, in_bounds);
    return texel * factor;
}

// Hardware-blended surface pass (Normal / Screen / Add).
@fragment
fn fs_surface(in: VsOut) -> @location(0) vec4<f32> {
    let col = eval_surface_sample(in.uv);
    if (col.a <= 0.0001 && col.r <= 0.0001 && col.g <= 0.0001 && col.b <= 0.0001) {
        discard;
    }
    return col;
}

// Darkens everything except a band of depth around mask_points[0].x. `src_tex` is the depth
// picture. Places with unknown depth stay dim.
@fragment
fn fs_depth_sweep(in: VsOut) -> @location(0) vec4<f32> {
    let texel = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0);
    let depth = texel.r / max(texel.a, 0.001);
    let away = (depth - c.mask_points[0].x) / 0.12;
    let light = 0.06 + 0.94 * exp(-away * away) * step(0.5, texel.a);
    return vec4<f32>(0.0, 0.0, 0.0, 1.0 - light);
}

// Ping-pong Multiply surface pass (W3C premultiplied multiply compositing).
@fragment
fn fs_surface_multiply(in: VsOut) -> @location(0) vec4<f32> {
    let dst = textureSampleLevel(dst_stage_tex, linear_sampler, in.uv, 0.0);
    let src = eval_surface_sample(in.uv);

    let out_rgb = src.rgb * dst.rgb + src.rgb * (1.0 - dst.a) + dst.rgb * (1.0 - src.a);
    let out_a = src.a + dst.a * (1.0 - src.a);
    return vec4<f32>(out_rgb, out_a);
}

// --- PROCEDURAL CALIBRATION TEST PATTERNS & BLACKOUT ---

fn blend_over(dst: vec4<f32>, src: vec4<f32>) -> vec4<f32> {
    let rgb = src.rgb * src.a + dst.rgb * (1.0 - src.a);
    let a = src.a + dst.a * (1.0 - src.a);
    return vec4<f32>(rgb, a);
}

// Structured-light image in raw output pixels. Packed in mask_points[0]:
// x = 0 black, 1 white, 2 column stripes, 3 row stripes; y = cell shift, z = bit, w = inverted.
// Must match `ScanPlan::is_lit` in lumenlab-core.
fn scan_pattern(pos: vec2<f32>) -> vec4<f32> {
    let params = vec4<u32>(c.mask_points[0]);
    var lit = params.x == 1u;
    if (params.x >= 2u) {
        let pixel = vec2<u32>(pos);
        let cell = select(pixel.x, pixel.y, params.x == 3u) >> params.y;
        let gray = cell ^ (cell >> 1u);
        lit = ((gray >> params.z) & 1u) != params.w;
    }
    return vec4<f32>(vec3<f32>(select(0.0, 1.0, lit)), 1.0);
}

@fragment
fn fs_pattern(in: VsOut) -> @location(0) vec4<f32> {
    let proj = project_inv(in.uv);
    let safe_w = select(1.0, proj.z, abs(proj.z) > 1e-6);
    let su = proj.xy / safe_w;
    let aa = max(fwidth(su.x) + fwidth(su.y), 0.001) * 0.5;

    let in_bounds = proj.z > 1e-6 && su.x >= 0.0 && su.x <= 1.0 && su.y >= 0.0 && su.y <= 1.0;
    if (c.pattern_type == 10u) {
        return scan_pattern(in.pos.xy);
    }
    if (!in_bounds) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    if (c.blackout > 0u) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    if (c.pattern_mode == 0u) {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    // Replace mode starts on solid black; Overlay starts transparent.
    var out_col = select(vec4<f32>(0.0, 0.0, 0.0, 0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0), c.pattern_mode == 2u);

    if (c.pattern_type == 2u) {
        // 8x8 Checkerboard
        let cell = vec2<i32>(floor(su * 8.0));
        let is_white = ((cell.x + cell.y) & 1) == 0;
        let cell_col = select(vec4<f32>(0.0, 0.0, 0.0, 0.9), vec4<f32>(1.0, 1.0, 1.0, 0.9), is_white);
        out_col = blend_over(out_col, cell_col);
        return vec4<f32>(out_col.rgb * out_col.a, out_col.a);
    }

    let cyan = vec3<f32>(34.0 / 255.0, 211.0 / 255.0, 238.0 / 255.0);
    let red = vec3<f32>(1.0, 80.0 / 255.0, 80.0 / 255.0);

    // Outer border (matching rect x=0.5, y=0.5, w=99, h=99, strokeWidth=1 in 0..100 SVG)
    let edge_d = min(min(su.x, 1.0 - su.x), min(su.y, 1.0 - su.y));
    let border_cov = 1.0 - smoothstep(0.005 - aa, 0.005 + aa, abs(edge_d - 0.005));
    if (border_cov > 0.0) {
        out_col = blend_over(out_col, vec4<f32>(1.0, 1.0, 1.0, 0.92 * border_cov));
    }

    if (c.pattern_type == 0u) {
        // Grid: 9 interior lines at 10% intervals, 50% highlighted cyan
        let gx = abs(fract(su.x * 10.0 + 0.5) - 0.5) / 10.0;
        let gy = abs(fract(su.y * 10.0 + 0.5) - 0.5) / 10.0;
        let g_cov = 1.0 - smoothstep(0.0022 - aa, 0.0022 + aa, min(gx, gy));
        if (g_cov > 0.0) {
            out_col = blend_over(out_col, vec4<f32>(1.0, 1.0, 1.0, 0.4 * g_cov));
        }

        let center_d = min(abs(su.x - 0.5), abs(su.y - 0.5));
        let c_cov = 1.0 - smoothstep(0.004 - aa, 0.004 + aa, center_d);
        if (c_cov > 0.0) {
            out_col = blend_over(out_col, vec4<f32>(cyan, 0.95 * c_cov));
        }
    } else if (c.pattern_type == 1u) {
        // Crosshair: cyan 50% cross + concentric circles r=0.12 and r=0.24
        let center_d = min(abs(su.x - 0.5), abs(su.y - 0.5));
        let c_cov = 1.0 - smoothstep(0.0045 - aa, 0.0045 + aa, center_d);
        if (c_cov > 0.0) {
            out_col = blend_over(out_col, vec4<f32>(cyan, 0.95 * c_cov));
        }

        let r = length(su - vec2<f32>(0.5, 0.5));
        let ring1 = 1.0 - smoothstep(0.0035 - aa, 0.0035 + aa, abs(r - 0.12));
        if (ring1 > 0.0) {
            out_col = blend_over(out_col, vec4<f32>(1.0, 1.0, 1.0, 0.75 * ring1));
        }
        let ring2 = 1.0 - smoothstep(0.0025 - aa, 0.0025 + aa, abs(r - 0.24));
        if (ring2 > 0.0) {
            out_col = blend_over(out_col, vec4<f32>(1.0, 1.0, 1.0, 0.35 * ring2));
        }
    }

    // Center red dot (r = 0.014)
    let center_dot = 1.0 - smoothstep(0.014 - aa, 0.014 + aa, length(su - vec2<f32>(0.5, 0.5)));
    if (center_dot > 0.0) {
        out_col = blend_over(out_col, vec4<f32>(red, 0.95 * center_dot));
    }

    // 4 white corner dots (r = 0.009 at 0.008 / 0.992)
    let d_tl = length(su - vec2<f32>(0.008, 0.008));
    let d_tr = length(su - vec2<f32>(0.992, 0.008));
    let d_br = length(su - vec2<f32>(0.992, 0.992));
    let d_bl = length(su - vec2<f32>(0.008, 0.992));
    let corner_d = min(min(d_tl, d_tr), min(d_br, d_bl));
    let corner_cov = 1.0 - smoothstep(0.009 - aa, 0.009 + aa, corner_d);
    if (corner_cov > 0.0) {
        out_col = blend_over(out_col, vec4<f32>(1.0, 1.0, 1.0, 0.95 * corner_cov));
    }

    return vec4<f32>(out_col.rgb * out_col.a, out_col.a);
}

// --- SWAPCHAIN BLIT ---

fn srgb_to_linear_channel(x: f32) -> f32 {
    let clamped = clamp(x, 0.0, 1.0);
    if (clamped <= 0.04045) {
        return clamped / 12.92;
    }
    return pow((clamped + 0.055) / 1.055, 2.4);
}

@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    var col = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0);
    // Composite over opaque black background for presentation.
    var rgb = col.rgb;
    if (c.linearize_srgb > 0u) {
        rgb = vec3<f32>(
            srgb_to_linear_channel(rgb.r),
            srgb_to_linear_channel(rgb.g),
            srgb_to_linear_channel(rgb.b),
        );
    }
    return vec4<f32>(rgb, 1.0);
}
