// M7Wallpaper interactive WGSL shader: koi_eclipse.wgsl
// Faithful port of assets/shaders/koi_eclipse.hlsl matching M7Uniforms.

struct WallpaperUniforms {
    viewport: vec4f, // xy = pixels, z = seconds, w = aspect
    tint: vec4f,
    audio: vec4f,    // bass / low-mid / high-mid / overall
    geometry: vec4f, // canvas scale for Fill/Fit/Stretch
    mouse: vec4f,    // xy = pointer uv (bottom-left origin), z = left button, w = pointer here
}
@group(0) @binding(0) var<uniform> m7: WallpaperUniforms;

const PI: f32 = 3.14159265;

fn hash21(p: vec2f) -> f32 {
    var p3 = fract(vec3f(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + vec3f(33.33));
    return fract((p3.x + p3.y) * p3.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2f(1.0, 0.0)), u.x),
        mix(hash21(i + vec2f(0.0, 1.0)), hash21(i + vec2f(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm2(p_in: vec2f) -> f32 {
    var p = p_in;
    let v = 0.58 * noise(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(2.3, 7.1);
    return v + 0.42 * noise(p);
}

fn caustic_pool(p: vec2f, t: f32) -> f32 {
    let w1 = vec2f(
        fbm2(p * 1.9 + vec2f(t * 0.12, -t * 0.09)),
        fbm2(p * 1.9 + vec2f(-t * 0.10, t * 0.11) + vec2f(4.3)),
    );
    let f1 = abs(fbm2(p * 3.1 + w1 * 1.35 + vec2f(t * 0.08, -t * 0.06)) - 0.52);
    let f2 = abs(fbm2(p * 3.8 - w1 * 1.10 + vec2f(-t * 0.07, t * 0.09) + vec2f(2.7)) - 0.50);
    let c1 = exp(-f1 * 13.0);
    let c2 = exp(-f2 * 15.0);
    let s = c1 * 0.58 + c2 * 0.52;
    return clamp(s * s * 1.45, 0.0, 1.0);
}

fn water_height(p: vec2f, t: f32, mp: vec2f, active_m: f32, click_m: f32) -> f32 {
    var h = sin(p.x * 11.0 + p.y * 5.0 + t * 1.6) * 0.25
          + sin(p.y * 14.0 - p.x * 7.0 - t * 1.3) * 0.22
          + noise(p * 7.5 + vec2f(t * 0.35, -t * 0.28)) * 0.55;
    if active_m > 0.5 {
        let dm = length(p - mp);
        h += sin(dm * 38.0 - t * 9.0) * exp(-dm * 5.8) * (0.28 + click_m * 0.52);
    }
    return h;
}

fn draw_koi(
    p: vec2f,
    center: vec2f,
    heading: f32,
    scale: f32,
    swim_phase: f32,
    kind: f32,
    caust: f32,
    col: ptr<function, vec3f>,
    shadow_only: bool,
) {
    let rel = p - center;
    let bound = 0.34 * scale;
    if abs(rel.x) > bound || abs(rel.y) > bound {
        return;
    }
    let ca = cos(-heading);
    let sa = sin(-heading);
    let q = vec2f(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y) / scale;
    if q.x < -0.30 || q.x > 0.16 || abs(q.y) > 0.18 {
        return;
    }

    let s_norm = clamp((0.12 - q.x) / 0.38, 0.0, 1.0);
    let spine_y = sin(swim_phase - s_norm * 4.3) * (0.004 + 0.040 * s_norm * s_norm);
    let dy = q.y - spine_y;

    let body_u = clamp((0.115 - q.x) / 0.265, 0.0, 1.0);
    var half_w = 0.041 * pow(max(sin(body_u * PI), 0.0), 0.62) * mix(1.06, 0.34, body_u);
    var snout = 1.0;
    if q.x > 0.082 {
        let ex = (q.x - 0.082) / 0.036;
        half_w = 0.026 * sqrt(max(1.0 - ex * ex, 0.0));
        snout = step(q.x, 0.118);
    }
    let body_mask = select(
        0.0,
        smoothstep(half_w + 0.0045, half_w - 0.0025, abs(dy)) * snout,
        q.x >= -0.150 && q.x <= 0.120,
    );

    let tail_u = clamp((-0.128 - q.x) / 0.145, 0.0, 1.0);
    let fork = 0.012 * pow(tail_u, 1.8);
    let tail_w = mix(0.011, 0.056, pow(tail_u, 0.78));
    let veil_edge = (1.0 - smoothstep(0.65, 1.0, tail_u)) * smoothstep(fork - 0.004, fork + 0.018, abs(dy));
    let tail_mask = select(
        0.0,
        smoothstep(tail_w + 0.008, tail_w * 0.55, abs(dy)) * veil_edge * (0.86 + 0.14 * sin(dy * 120.0)),
        q.x <= -0.125 && q.x >= -0.275,
    );

    let f_swing = sin(swim_phase * 0.5 + 0.4) * 0.12;
    let f_l = vec2f(q.x - 0.028, q.y - spine_y - 0.032);
    let f_r = vec2f(q.x - 0.028, q.y - spine_y + 0.032);
    let cl = cos(0.75 + f_swing);
    let sl = sin(0.75 + f_swing);
    let cr = cos(-0.75 - f_swing);
    let sr = sin(-0.75 - f_swing);
    let pl = vec2f(cl * f_l.x - sl * f_l.y, sl * f_l.x + cl * f_l.y);
    let pr = vec2f(cr * f_r.x - sr * f_r.y, sr * f_r.x + cr * f_r.y);
    let pec_l = smoothstep(0.030, 0.010, length(vec2f(pl.x * 0.54, pl.y * 1.15)));
    let pec_r = smoothstep(0.030, 0.010, length(vec2f(pr.x * 0.54, pr.y * 1.15)));
    let fin_mask = clamp(max(tail_mask * 0.90, max(pec_l, pec_r) * 0.78), 0.0, 1.0);

    if shadow_only {
        *col *= (1.0 - clamp(body_mask * 0.52 + fin_mask * 0.22, 0.0, 1.0) * 0.58);
        return;
    }

    let fin_col = select(vec3f(0.94, 0.89, 0.82), vec3f(0.95, 0.78, 0.44), kind > 1.5);
    *col = mix(*col, fin_col, fin_mask * 0.48 * (1.0 - body_mask * 0.45));

    if body_mask > 0.002 {
        let pat = fbm2(vec2f(q.x * 13.0 + kind * 5.7, dy * 15.0 + 1.1));
        let pat2 = fbm2(vec2f(q.x * 19.0 + 8.3, dy * 16.0 - kind * 2.9));
        var base: vec3f;
        if kind < 0.5 {
            base = mix(vec3f(0.95, 0.91, 0.84), vec3f(0.90, 0.20, 0.09), smoothstep(0.45, 0.56, pat));
        } else if kind < 1.5 {
            base = vec3f(0.93, 0.89, 0.82);
            base = mix(base, vec3f(0.86, 0.16, 0.09), smoothstep(0.44, 0.55, pat));
            base = mix(base, vec3f(0.06, 0.07, 0.08), smoothstep(0.56, 0.63, pat2));
        } else {
            base = mix(vec3f(0.76, 0.48, 0.16), vec3f(0.98, 0.82, 0.40), smoothstep(0.28, 0.74, pat));
        }
        let scales = sin(q.x * 185.0 + abs(dy) * 70.0) * sin(dy * 220.0);
        base *= (0.94 + 0.06 * clamp(scales, 0.0, 1.0));

        let ny = clamp(dy / max(half_w, 0.004), -1.0, 1.0);
        let nz = sqrt(clamp(1.0 - ny * ny, 0.0, 1.0));
        let n = normalize(vec3f(-0.14, ny * 0.72, nz));
        let l = normalize(vec3f(0.45, 0.38, 0.81));
        let diff = clamp(dot(n, l), 0.0, 1.0) * 0.68 + 0.36;
        let spec = pow(clamp(dot(n, normalize(l + vec3f(0.0, 0.0, 1.0))), 0.0, 1.0), 26.0);
        let dorsal = exp(-pow(dy * 95.0, 2.0)) * smoothstep(0.06, -0.02, q.x) * smoothstep(-0.13, -0.06, q.x);
        base = base * diff + vec3f(1.0, 0.94, 0.84) * (spec * 0.48 + dorsal * 0.24);
        base += vec3f(0.20, 0.34, 0.32) * caust * 0.18;

        let eyes = max(
            smoothstep(0.0052, 0.0030, length(q - vec2f(0.088, 0.0145))),
            smoothstep(0.0052, 0.0030, length(q - vec2f(0.088, -0.0145))),
        );
        base = mix(base, vec3f(0.02, 0.02, 0.03), eyes);
        *col = mix(*col, base, body_mask);
    }
}

fn draw_lily_pad(p: vec2f, c: vec2f, r: f32, rot: f32, col: ptr<function, vec3f>) {
    let rel = p - c;
    if dot(rel, rel) > (r * 1.45) * (r * 1.45) {
        return;
    }

    let sh = smoothstep(r * 1.12, r * 0.52, length(p - (c + vec2f(-0.022, -0.028))));
    *col *= (1.0 - sh * 0.52);

    let ca = cos(rot);
    let sa = sin(rot);
    let q = vec2f(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y);
    let dist = length(q);
    let ang = atan2(q.y, q.x);
    let notch = smoothstep(0.14, 0.25, abs(ang));
    let edge_r = r * (0.95 + 0.045 * sin(ang * 8.0 + rot) + 0.015 * sin(ang * 17.0));
    let mask = smoothstep(edge_r + 0.003, edge_r - 0.002, dist) * notch;
    if mask <= 0.002 {
        return;
    }

    let rn = clamp(dist / max(r, 1e-4), 0.0, 1.0);
    let pleat = sin(ang * 14.0) * 0.5 + 0.5;
    let leaf_n = fbm2(q * 22.0 + c * 9.0);
    let center_g = vec3f(0.145, 0.275, 0.145);
    let outer_g = vec3f(0.048, 0.125, 0.072);
    var pad = mix(center_g, outer_g, pow(rn, 0.85)) * mix(0.82, 1.16, leaf_n);
    let sun_lit = clamp(dot(normalize(rel + vec2f(1e-4, 0.0)), normalize(vec2f(0.55, 0.65))) * 0.5 + 0.5, 0.0, 1.0);
    pad *= mix(0.74, 1.24, sun_lit * (0.7 + 0.3 * pleat));
    pad = mix(pad, vec3f(0.28, 0.12, 0.08), smoothstep(0.88, 1.0, rn) * 0.35);
    pad += vec3f(0.55, 0.68, 0.62) * smoothstep(0.90, 0.99, rn) * sun_lit * 0.28;
    let dew = smoothstep(0.935, 0.985, noise(q * 42.0 + c * 13.0));
    pad += vec3f(0.95, 0.94, 0.86) * dew * 0.45;
    *col = mix(*col, pad, mask);
}

fn draw_lotus(p: vec2f, c: vec2f, r: f32, col: ptr<function, vec3f>) {
    let q = p - c;
    let d = length(q);
    if d > r * 1.35 {
        return;
    }
    let ang = atan2(q.y, q.x);
    let rn = clamp(d / max(r, 1e-4), 0.0, 1.0);

    *col *= (1.0 - smoothstep(r * 1.05, r * 0.35, length(q + vec2f(0.008, 0.010))) * 0.42);

    for (var ring: i32 = 0; ring < 3; ring = ring + 1) {
        let rf = f32(ring);
        let scale = mix(1.0, 0.46, rf * 0.5);
        let rot = rf * 0.39;
        let petals = select(8.0, 10.0, ring == 0);
        let petal_shape = pow(abs(cos((ang + rot) * petals * 0.5)), 0.58);
        let p_rad = r * scale * (0.42 + 0.62 * petal_shape);
        let m = smoothstep(p_rad + 0.002, p_rad - 0.002, d);
        let shade = clamp(0.55 + 0.45 * (d / max(p_rad, 1e-4)), 0.0, 1.0);
        let tip_c = mix(vec3f(0.96, 0.72, 0.76), vec3f(0.99, 0.95, 0.92), rf * 0.45);
        let base_c = mix(vec3f(0.76, 0.48, 0.54), vec3f(0.98, 0.92, 0.86), rf * 0.45);
        *col = mix(*col, mix(base_c, tip_c, shade), m);
    }
    let heart = smoothstep(r * 0.22, r * 0.08, d);
    *col = mix(*col, vec3f(0.98, 0.76, 0.22), heart);
    *col += vec3f(1.0, 0.86, 0.48) * smoothstep(0.04, 0.0, abs(d - r * 0.16)) * 0.25 * (1.0 - rn);
}

fn aces_tonemap(x: vec3f) -> vec3f {
    return clamp((x * (2.51 * x + vec3f(0.03))) / max(x * (2.43 * x + vec3f(0.59)) + vec3f(0.14), vec3f(1e-4)), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = max(m7.viewport.w, 0.5);
    let t = m7.viewport.z;
    let bass = m7.audio.x;
    let p = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5);
    let mp = vec2f((m7.mouse.x - 0.5) * aspect, m7.mouse.y - 0.5);
    let active_m = m7.mouse.w;
    let click_m = select(0.0, m7.mouse.z, active_m > 0.5);

    let eps = 0.008;
    let h_c = water_height(p, t, mp, active_m, click_m);
    let h_x = water_height(p + vec2f(eps, 0.0), t, mp, active_m, click_m);
    let h_y = water_height(p + vec2f(0.0, eps), t, mp, active_m, click_m);
    let w_norm = normalize(vec3f((h_c - h_x) * 1.4, (h_c - h_y) * 1.4, 1.0));
    let refr = w_norm.xy * 0.018;
    let bed_p = p + refr;

    let bed_h = fbm2(bed_p * 5.2) * 0.65 + noise(bed_p * 14.0) * 0.35;
    let bed_hx = fbm2((bed_p + vec2f(0.015, 0.0)) * 5.2);
    let bed_hy = fbm2((bed_p + vec2f(0.0, 0.015)) * 5.2);
    let bed_n = normalize(vec3f((bed_h - bed_hx) * 5.5, (bed_h - bed_hy) * 5.5, 1.0));
    let sun_dir = normalize(vec3f(0.45, 0.38, 0.81));
    let bed_lit = clamp(dot(bed_n, sun_dir), 0.0, 1.0) * 0.65 + 0.35;

    let deep_col = vec3f(0.014, 0.044, 0.052);
    let shallow_col = vec3f(0.055, 0.145, 0.148) * mix(0.65, 1.32, bed_h);
    let pool_light = smoothstep(1.05, 0.0, length(p - vec2f(0.14, 0.10)));
    var col = mix(deep_col, shallow_col * bed_lit, 0.42 + 0.52 * pool_light);

    let caust = caustic_pool(bed_p, t);
    col += vec3f(0.32, 0.62, 0.56) * caust * (0.26 + 0.42 * pool_light + bass * 0.18);

    let shaft = exp(-pow((p.x - p.y * 0.55 - 0.18) * 2.6, 2.0)) * smoothstep(-0.35, 0.48, p.y);
    col += vec3f(0.36, 0.30, 0.16) * shaft * 0.16;

    let attract = select(vec2f(0.0), mp * 0.25, active_m > 0.5);
    let a0 = t * 0.40;
    let k0 = vec2f(cos(a0) * 0.33, sin(a0 * 1.15) * 0.19) + attract;
    let h0 = atan2(cos(a0 * 1.15) * 0.19 * 1.15, -sin(a0) * 0.33);
    let a1 = t * 0.33 + 2.35;
    let k1 = vec2f(cos(a1) * 0.43, sin(a1 * 0.90) * 0.24) + attract * 0.65;
    let h1 = atan2(cos(a1 * 0.90) * 0.24 * 0.90, -sin(a1) * 0.43);
    let a2 = -t * 0.27 + 4.4;
    let k2 = vec2f(cos(a2) * 0.26, sin(a2 * 1.30) * 0.15) + attract * 0.45;
    let h2 = atan2(cos(a2 * 1.30) * 0.15 * 1.30, -sin(a2) * 0.26);

    let sh_off = vec2f(-0.024, -0.030);
    draw_koi(p - sh_off, k0, h0, 1.12, t * 6.0, 0.0, caust, &col, true);
    draw_koi(p - sh_off, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, &col, true);
    draw_koi(p - sh_off, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, &col, true);

    draw_koi(p, k0, h0, 1.12, t * 6.0, 0.0, caust, &col, false);
    draw_koi(p, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, &col, false);
    draw_koi(p, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, &col, false);

    let spec = pow(clamp(dot(w_norm, normalize(sun_dir + vec3f(0.0, 0.0, 1.0))), 0.0, 1.0), 48.0);
    col += vec3f(0.95, 0.88, 0.72) * spec * 0.55;

    draw_lily_pad(p, vec2f(-0.56, 0.22), 0.125, 0.55 + sin(t * 0.35) * 0.04, &col);
    draw_lily_pad(p, vec2f(-0.46, 0.31), 0.086, 2.15, &col);
    draw_lily_pad(p, vec2f(0.58, -0.22), 0.132, -1.25 + sin(t * 0.32 + 1.0) * 0.04, &col);
    draw_lily_pad(p, vec2f(0.47, -0.32), 0.090, 0.92, &col);
    draw_lily_pad(p, vec2f(-0.62, -0.28), 0.098, -2.4, &col);
    draw_lotus(p, vec2f(-0.55, 0.22), 0.052, &col);
    draw_lotus(p, vec2f(0.57, -0.21), 0.046, &col);

    col *= mix(0.58, 1.0, 1.0 - smoothstep(0.46, 1.04, length(vec2f((uv.x - 0.5) * 1.1, (uv.y - 0.5) * 1.2))));
    col = aces_tonemap(col * m7.tint.rgb);
    let grain = (hash21(uv * m7.viewport.xy + vec2f(fract(t) * 100.0)) - 0.5) / 255.0;
    return vec4f(clamp(col + vec3f(grain), vec3f(0.0), vec3f(1.0)), 1.0);
}
