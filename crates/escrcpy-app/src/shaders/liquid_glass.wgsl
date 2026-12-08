struct LiquidGlassUniforms {
    bounds_size: vec2<f32>,
    corner_radius: f32,
    rim_band_px: f32,
    refraction_shift_px: f32,
    blur_radius_px: f32,
    rim_strength: f32,
    sheen_strength: f32,
    tint_rgba: vec4<f32>,
    dimming_alpha: f32,
    mode_flags: u32,
    time_sec: f32,
    extend_mirrored: f32,
    ambient_colors: array<vec4<f32>, 3>,
}

@group(0) @binding(0)
var<uniform> u: LiquidGlassUniforms;

@group(0) @binding(1)
var ambient_tex: texture_2d<f32>;

@group(0) @binding(2)
var ambient_samp: sampler;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    // Fullscreen quad via 2 triangles (6 vertices)
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
    );

    var out: VertexOut;
    out.pos = vec4<f32>(positions[idx], 0.0, 1.0);
    out.uv = uvs[idx];
    return out;
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r, r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2<f32>(0.0, 0.0))) - r;
}

fn sd_rounded_box_normal(p: vec2<f32>, b: vec2<f32>, r: f32) -> vec2<f32> {
    let eps = 0.75;
    let dx = sd_rounded_box(p + vec2<f32>(eps, 0.0), b, r) - sd_rounded_box(p - vec2<f32>(eps, 0.0), b, r);
    let dy = sd_rounded_box(p + vec2<f32>(0.0, eps), b, r) - sd_rounded_box(p - vec2<f32>(0.0, eps), b, r);
    let g = vec2<f32>(dx, dy);
    let len = length(g);
    if len < 1e-5 {
        return vec2<f32>(0.0, -1.0);
    }
    return g / len;
}

fn sample_ambient_field(raw_uv: vec2<f32>, is_motion_reduced: bool) -> vec3<f32> {
    var uv = clamp(raw_uv, vec2<f32>(0.002, 0.002), vec2<f32>(0.998, 0.998));
    if u.extend_mirrored > 0.5 {
        // Mirror horizontally so content colors extend seamlessly beneath sidebars
        uv.x = 1.0 - uv.x;
    }

    let tex_rgb = textureSampleLevel(ambient_tex, ambient_samp, uv, 0.0).rgb;

    // Analytical multi-stop ambient glow (subtle motion when reduce_motion is off)
    let phase = select(u.time_sec * 0.15, 0.0, is_motion_reduced);
    let c0 = u.ambient_colors[0].rgb;
    let c1 = u.ambient_colors[1].rgb;
    let c2 = u.ambient_colors[2].rgb;

    let d0 = length(uv - vec2<f32>(0.22 + 0.03 * sin(phase), 0.25));
    let d1 = length(uv - vec2<f32>(0.78 + 0.03 * cos(phase * 0.8), 0.35));
    let d2 = length(uv - vec2<f32>(0.48, 0.85));

    let w0 = exp(-d0 * 2.4);
    let w1 = exp(-d1 * 2.2);
    let w2 = exp(-d2 * 2.0);
    let w_sum = max(w0 + w1 + w2, 0.001);
    let analytical = (c0 * w0 + c1 * w1 + c2 * w2) / w_sum;

    return mix(tex_rgb, analytical, 0.45);
}

fn saturate_rgb(rgb: vec3<f32>, amount: f32) -> vec3<f32> {
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    return clamp(mix(vec3<f32>(luma, luma, luma), rgb, amount), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let size = max(u.bounds_size, vec2<f32>(1.0, 1.0));
    let px = in.uv * size;
    let half_size = size * 0.5;
    let p = px - half_size;
    let r = min(u.corner_radius, min(half_size.x, half_size.y));
    let box_half = max(half_size - vec2<f32>(0.5, 0.5), vec2<f32>(1.0, 1.0));

    let dist = sd_rounded_box(p, box_half, r);
    let coverage = 1.0 - smoothstep(-0.75, 0.75, dist);
    if coverage <= 0.001 {
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    let is_dark = (u.mode_flags & 1u) != 0u;
    let is_clear = (u.mode_flags & 2u) != 0u;
    let reduce_transparency = (u.mode_flags & 4u) != 0u;
    let reduce_motion = (u.mode_flags & 8u) != 0u;
    let increase_contrast = (u.mode_flags & 16u) != 0u;

    let normal = sd_rounded_box_normal(p, box_half, r);

    // Accessibility fallback: Reduce Transparency -> solid high-contrast material
    if reduce_transparency {
        let edge_ring = smoothstep(-1.25, 0.0, dist) * (1.0 - smoothstep(-0.25, 0.75, dist));
        let border_col = select(
            vec3<f32>(0.24, 0.24, 0.26),
            vec3<f32>(0.78, 0.78, 0.82),
            is_dark
        );
        let border_alpha = select(0.18, 0.42, increase_contrast);
        let rgb = mix(u.tint_rgba.rgb, border_col, edge_ring * border_alpha);
        return vec4<f32>(rgb, coverage);
    }

    // Rim refraction: inside bezel band [-rim_band_px, 0], sample inward to bend edge content
    var refract_offset_px = vec2<f32>(0.0, 0.0);
    if dist > -u.rim_band_px && u.rim_band_px > 0.5 {
        let rim_t = smoothstep(-u.rim_band_px, 0.0, dist);
        // Stronger lens curve right at the outer bevel
        let curve = rim_t * rim_t;
        refract_offset_px = normal * (curve * u.refraction_shift_px);
    }
    let refracted_uv = in.uv - (refract_offset_px / size);

    // Multi-tap soft blur over ambient field
    let blur_uv = vec2<f32>(u.blur_radius_px, u.blur_radius_px) / size;
    var blurred = sample_ambient_field(refracted_uv, reduce_motion) * 0.24;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>( blur_uv.x,  0.0), reduce_motion) * 0.12;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>(-blur_uv.x,  0.0), reduce_motion) * 0.12;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>( 0.0,  blur_uv.y), reduce_motion) * 0.12;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>( 0.0, -blur_uv.y), reduce_motion) * 0.12;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>( blur_uv.x * 0.7,  blur_uv.y * 0.7), reduce_motion) * 0.07;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>(-blur_uv.x * 0.7,  blur_uv.y * 0.7), reduce_motion) * 0.07;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>( blur_uv.x * 0.7, -blur_uv.y * 0.7), reduce_motion) * 0.07;
    blurred += sample_ambient_field(refracted_uv + vec2<f32>(-blur_uv.x * 0.7, -blur_uv.y * 0.7), reduce_motion) * 0.07;

    let vibrant_bg = saturate_rgb(blurred, select(1.45, 1.25, is_dark));

    // Directional 1px rim highlight (135 deg: brightest upper-left, faint sides, bounce lower-right)
    let rim_mask = smoothstep(-1.6, -0.25, dist);
    let key_dir = normalize(vec2<f32>(-0.70710677, -0.70710677));
    let key_dot = max(dot(normal, key_dir), 0.0);
    let bounce_dot = max(dot(normal, -key_dir), 0.0);
    let rim_intensity = (0.14 + 0.86 * pow(key_dot, 1.5) + 0.42 * pow(bounce_dot, 2.0)) * u.rim_strength;

    // Top specular sheen
    let sheen_band = (1.0 - smoothstep(0.0, 0.58, in.uv.y)) * (1.0 - smoothstep(-1.5, 0.0, dist) * 0.4);
    let sheen = sheen_band * u.sheen_strength;

    let rim_color = select(vec3<f32>(1.0, 1.0, 1.0), vec3<f32>(0.92, 0.95, 1.0), is_dark);

    if is_clear {
        // Clear Liquid Glass: 35% dark dimming veil + translucent tint + bright refraction rim
        let veil_rgb = vec3<f32>(0.02, 0.03, 0.05);
        let base_rgb = mix(veil_rgb, vibrant_bg, 0.28);
        var clear_rgb = mix(base_rgb, u.tint_rgba.rgb, u.tint_rgba.a);
        clear_rgb = mix(clear_rgb, rim_color, clamp(rim_mask * rim_intensity, 0.0, 0.85));
        clear_rgb += rim_color * (sheen * 0.55);

        let clear_alpha = clamp(
            max(u.dimming_alpha, u.tint_rgba.a * 0.95)
                + rim_mask * rim_intensity * 0.45
                + sheen * 0.15,
            0.22,
            0.88
        );
        return vec4<f32>(clamp(clear_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), clear_alpha * coverage);
    }

    // Regular Liquid Glass (toolbars, edge-to-edge sidebar, popovers)
    var regular_rgb = mix(vibrant_bg, u.tint_rgba.rgb, u.tint_rgba.a);
    regular_rgb = mix(regular_rgb, rim_color, clamp(rim_mask * rim_intensity, 0.0, 0.82));
    regular_rgb += rim_color * sheen;

    let contrast_boost = select(0.0, 0.12, increase_contrast);
    let regular_alpha = clamp(u.tint_rgba.a + 0.24 + contrast_boost + rim_mask * 0.08, 0.0, 1.0);
    return vec4<f32>(clamp(regular_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), regular_alpha * coverage);
}
