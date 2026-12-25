// M7Wallpaper interactive WGSL shader: ronin_storm.wgsl
// Faithful port of assets/shaders/ronin_storm.hlsl matching M7Uniforms + M7Arena.

struct WallpaperUniforms {
    viewport: vec4f, // xy = pixels, z = seconds, w = aspect
    tint: vec4f,
    audio: vec4f,    // bass / low-mid / high-mid / overall
    geometry: vec4f, // canvas scale for Fill/Fit/Stretch
    mouse: vec4f,    // xy = pointer uv (bottom-left origin), z = left button, w = pointer here
}

struct ArenaUniforms {
    hero: vec4f,
    hero_anim: vec4f,
    camera: vec4f,
    stats: vec4f,
    cursor_state: vec4f,
    enemies: array<vec4f, 16>,
    enemy_meta: array<vec4f, 16>,
    slashes: array<vec4f, 8>,
    slash_meta: array<vec4f, 8>,
    sparks: array<vec4f, 12>,
}

@group(0) @binding(0) var<uniform> m7: WallpaperUniforms;
@group(0) @binding(1) var<uniform> arena: ArenaUniforms;

const HORIZON_Y: f32 = 0.14;

fn hash21(p: vec2f) -> f32 {
    var p3 = fract(vec3f(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + vec3f(33.33));
    return fract((p3.x + p3.y) * p3.z);
}

fn hash11(p_in: f32) -> f32 {
    var p = fract(p_in * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2f(1.0, 0.0));
    let c = hash21(i + vec2f(0.0, 1.0));
    let d = hash21(i + vec2f(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm2(p_in: vec2f) -> f32 {
    var p = p_in;
    let v = 0.58 * noise(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(1.7, 9.2);
    return v + 0.42 * noise(p);
}

fn fbm3(p_in: vec2f) -> f32 {
    var p = p_in;
    var v = 0.52 * noise(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(1.7, 9.2);
    v += 0.30 * noise(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(4.3, 2.7);
    return v + 0.18 * noise(p);
}

fn wrap_angle(a: f32) -> f32 {
    return atan2(sin(a), cos(a));
}

fn sd_segment(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

fn sd_tapered_seg(p: vec2f, a: vec2f, b: vec2f, ra: f32, rb: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h) - mix(ra, rb, h);
}

fn sd_box(p: vec2f, b: vec2f) -> f32 {
    let d = abs(p) - b;
    return length(max(d, vec2f(0.0))) + min(max(d.x, d.y), 0.0);
}

fn sd_quad3(p: vec2f, a: vec2f, b: vec2f, c: vec2f, ra: f32, rc: f32) -> f32 {
    let p1 = 0.4444 * a + 0.4444 * b + 0.1111 * c;
    let p2 = 0.1111 * a + 0.4444 * b + 0.4444 * c;
    let r1 = mix(ra, rc, 0.3333);
    let r2 = mix(ra, rc, 0.6667);
    var d = sd_tapered_seg(p, a, p1, ra, r1);
    d = min(d, sd_tapered_seg(p, p1, p2, r1, r2));
    return min(d, sd_tapered_seg(p, p2, c, r2, rc));
}

fn sd_triangle(p: vec2f, a: vec2f, b: vec2f, c: vec2f) -> f32 {
    let e0 = b - a;
    let e1 = c - b;
    let e2 = a - c;
    let v0 = p - a;
    let v1 = p - b;
    let v2 = p - c;
    let pq0 = v0 - e0 * clamp(dot(v0, e0) / max(dot(e0, e0), 1e-6), 0.0, 1.0);
    let pq1 = v1 - e1 * clamp(dot(v1, e1) / max(dot(e1, e1), 1e-6), 0.0, 1.0);
    let pq2 = v2 - e2 * clamp(dot(v2, e2) / max(dot(e2, e2), 1e-6), 0.0, 1.0);
    let s = select(-1.0, 1.0, (e0.x * e2.y - e0.y * e2.x) >= 0.0);
    let d = min(
        min(
            vec2f(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
            vec2f(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x)),
        ),
        vec2f(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x)),
    );
    return -sqrt(max(d.x, 0.0)) * sign(d.y);
}

fn bamboo_stalk(p: vec2f, base_x: f32, lean: f32, thick: f32) -> f32 {
    let y = p.y - (HORIZON_Y - 0.02);
    if y < 0.0 || y > 0.56 {
        return 0.0;
    }
    let u = y * 1.85;
    let cx = base_x + lean * u * u;
    if abs(p.x - cx) > 0.095 {
        return 0.0;
    }
    let node = smoothstep(0.015, 0.0, abs(fract(u * 5.0) - 0.5)) * thick * 0.30;
    let d = abs(p.x - cx) - thick * mix(1.0, 0.72, u) - node;
    var mask = smoothstep(0.0016, -0.0005, d);
    let leaf_y = HORIZON_Y + 0.16;
    if p.y > leaf_y {
        let dir = select(-1.0, 1.0, base_x < 0.0);
        let a = vec2f(base_x + lean * 0.42, leaf_y + 0.09);
        let b = vec2f(base_x + lean * 0.72, leaf_y + 0.21);
        mask = max(mask, smoothstep(0.0012, -0.0004, sd_quad3(p, a, a + vec2f(dir * 0.036, 0.020), a + vec2f(dir * 0.072, 0.016), 0.0038, 0.0005)));
        mask = max(mask, smoothstep(0.0012, -0.0004, sd_quad3(p, b, b + vec2f(dir * 0.030, -0.002), b + vec2f(dir * 0.060, -0.014), 0.0034, 0.0005)));
    }
    return mask;
}

fn temple_gate(p: vec2f, base: vec2f, s: f32) -> f32 {
    let q = (p - base) / s;
    if abs(q.x) > 1.48 || q.y < -0.04 || q.y > 1.30 {
        return 0.0;
    }
    var d = sd_tapered_seg(q, vec2f(-0.66, 0.0), vec2f(-0.60, 1.05), 0.068, 0.056);
    d = min(d, sd_tapered_seg(q, vec2f(0.66, 0.0), vec2f(0.60, 1.05), 0.068, 0.056));
    d = min(d, sd_box(q - vec2f(0.0, 0.78), vec2f(0.96, 0.040)));
    d = min(d, sd_quad3(q, vec2f(-1.26, 1.12), vec2f(0.0, 0.96), vec2f(1.26, 1.12), 0.042, 0.042));
    d = min(d, sd_quad3(q, vec2f(-1.34, 1.19), vec2f(0.0, 1.03), vec2f(1.34, 1.19), 0.028, 0.028));
    d = min(d, sd_box(q - vec2f(0.0, 0.89), vec2f(0.075, 0.10)));
    return smoothstep(0.015, -0.005, d);
}

fn shrine_rail(p: vec2f) -> f32 {
    let y = p.y - HORIZON_Y;
    if y < -0.004 || y > 0.040 || abs(p.x) < 0.24 {
        return 0.0;
    }
    let rail_top = smoothstep(0.0025, 0.0, abs(y - 0.032));
    let rail_mid = smoothstep(0.0018, 0.0, abs(y - 0.016)) * 0.75;
    let post = smoothstep(0.0065, 0.0035, abs(fract(p.x * 4.5 + 0.5) - 0.5) / 4.5) * step(y, 0.037);
    return clamp(max(max(rail_top, rail_mid), post), 0.0, 1.0);
}

fn rain_streak(p: vec2f, t: f32, cols: f32, rows: f32, speed: f32, density: f32, seed: f32) -> f32 {
    let q = vec2f(p.x + p.y * 0.22, p.y);
    let col_f = q.x * cols + seed;
    let col_id = floor(col_f);
    let c_rnd = hash11(col_id * 23.17 + seed * 5.3);
    let x_dist = abs(fract(col_f) - 0.5 - (c_rnd - 0.5) * 0.62) / cols;
    if x_dist > 0.0012 {
        return 0.0;
    }
    let y_f = q.y * rows + t * speed * (0.85 + 0.35 * c_rnd) + c_rnd * 19.0;
    let r_rnd = hash21(vec2f(col_id, floor(y_f)));
    if r_rnd < 1.0 - density {
        return 0.0;
    }
    let row_v = fract(y_f);
    let drop_start = 0.20 + 0.28 * hash11(r_rnd * 41.7);
    let v_norm = (row_v - drop_start) / (0.14 + 0.18 * hash11(r_rnd * 17.9));
    if v_norm < 0.0 || v_norm > 1.0 {
        return 0.0;
    }
    return smoothstep(0.0, 0.22, v_norm) * smoothstep(1.0, 0.72, v_norm) * smoothstep(0.0011, 0.00025, x_dist) * mix(0.45, 1.0, 1.0 - v_norm);
}

fn drifting_petal(p: vec2f, t: f32, scale: f32, speed: f32, seed: f32) -> f32 {
    let q = p * scale + vec2f(t * speed * 1.15, t * speed * 0.34);
    let cell = floor(q);
    let r = hash21(cell + vec2f(seed));
    if r < 0.895 {
        return 0.0;
    }
    let ph = r * 37.0 + t * (2.2 + r * 2.0);
    let lp = (fract(q) - vec2f(0.5)) - vec2f(sin(ph * 0.85) * 0.22, cos(ph * 1.1) * 0.16);
    let ca = cos(ph * 1.3);
    let sa = sin(ph * 1.3);
    let rp = vec2f(ca * lp.x - sa * lp.y, sa * lp.x + ca * lp.y);
    return smoothstep(0.03, -0.015, abs(rp.x) * 2.0 + abs(rp.y) * 5.8 - 0.13);
}

fn render_sky(p: vec2f, t: f32, lightning: f32, frenzy: f32, bass: f32) -> vec3f {
    let sky_h = clamp((p.y - HORIZON_Y) / (0.52 - HORIZON_Y), 0.0, 1.0);
    var col = mix(
        mix(vec3f(0.115, 0.135, 0.168), vec3f(0.140, 0.122, 0.134), frenzy * 0.32),
        vec3f(0.044, 0.058, 0.082),
        smoothstep(0.0, 0.52, sky_h),
    );
    col = mix(col, vec3f(0.016, 0.022, 0.036), smoothstep(0.45, 1.0, sky_h));

    let moon_pos = vec2f(0.0, 0.255);
    let moon_r = 0.205 + bass * 0.004;
    let mp = p - moon_pos;
    let md = length(mp);
    col += vec3f(0.58, 0.65, 0.76) * (exp(-md * 4.8) * 0.25 + exp(-md * 2.2) * 0.08);

    if md < moon_r + 0.008 {
        let moon_mask = smoothstep(moon_r + 0.0026, moon_r - 0.0026, md);
        let muv = mp / moon_r;
        let shade = smoothstep(0.28, 0.80, fbm3(muv * 2.6 + vec2f(1.2, -0.8)));
        let limb = sqrt(clamp(1.0 - dot(muv, muv) * 0.76, 0.0, 1.0));
        let moon_col = mix(vec3f(0.48, 0.50, 0.55), vec3f(0.95, 0.92, 0.86), shade) * mix(0.76, 1.05, limb);
        col = mix(col, moon_col, moon_mask);
    }

    let cloud_density = smoothstep(0.47, 0.82, fbm3(vec2f(p.x * 1.9 + t * 0.016, p.y * 5.6 + 0.8)));
    let back_lit = exp(-md * 3.8) * (1.0 - cloud_density * 0.7);
    let cloud_col = vec3f(0.032, 0.042, 0.062) + vec3f(0.36, 0.40, 0.48) * back_lit * 0.62 + vec3f(0.40, 0.48, 0.64) * lightning * 0.35;
    col = mix(col, cloud_col, cloud_density * 0.64 * smoothstep(HORIZON_Y - 0.02, 0.40, p.y));
    col += vec3f(0.28, 0.34, 0.46) * lightning * 0.38;

    let valley = pow(abs(p.x) * 1.15, 1.8) * 0.055;
    let m_far = HORIZON_Y + 0.038 + valley + 0.056 * fbm2(vec2f(p.x * 1.7 + 0.9, 0.4));
    col = mix(col, vec3f(0.054, 0.068, 0.092), smoothstep(m_far + 0.0025, m_far - 0.0025, p.y) * 0.88);
    let m_mid = HORIZON_Y + 0.014 + valley * 0.45 + 0.034 * fbm2(vec2f(p.x * 2.6 + 3.8, 1.3));
    col = mix(col, vec3f(0.028, 0.037, 0.052), smoothstep(m_mid + 0.002, m_mid - 0.002, p.y) * 0.95);

    let torii = temple_gate(p, vec2f(-0.52, HORIZON_Y - 0.002), 0.145);
    col = mix(col, vec3f(0.015, 0.019, 0.029), torii * 0.96);

    if abs(p.x) > 0.56 {
        let sway = sin(t * 1.4) * 0.010;
        var b = 0.0;
        if p.x < 0.0 {
            b = max(bamboo_stalk(p, -0.84, 0.05 + sway, 0.009),
                    max(bamboo_stalk(p, -0.77, 0.08 + sway * 0.8, 0.0075),
                        bamboo_stalk(p, -0.70, 0.06 + sway * 1.1, 0.0055)));
        } else {
            b = max(bamboo_stalk(p, 0.84, -0.05 + sway, 0.0095),
                    max(bamboo_stalk(p, 0.76, -0.08 + sway * 0.9, 0.0075),
                        bamboo_stalk(p, 0.69, -0.06 + sway * 1.1, 0.0055)));
        }
        col = mix(col, vec3f(0.013, 0.017, 0.026), b * 0.95);
    }

    let rail = shrine_rail(p);
    col = mix(col, vec3f(0.018, 0.022, 0.032), rail * 0.85);

    if p.x > -0.62 && p.x < -0.24 && p.y < HORIZON_Y + 0.26 {
        let lan_top = vec2f(-0.43, HORIZON_Y + 0.115);
        let lan_pos = lan_top + vec2f(sin(t * 1.5) * 0.005, -0.022);
        let cord = smoothstep(0.0014, 0.0004, sd_segment(p, lan_top, lan_pos + vec2f(0.0, 0.011)));
        let lan_mask = smoothstep(0.0018, -0.0008, sd_box(p - lan_pos, vec2f(0.0085, 0.013)));
        col = mix(col, vec3f(0.015, 0.016, 0.022), cord);
        col += vec3f(1.0, 0.50, 0.20) * exp(-length(p - lan_pos) * 28.0) * 0.26;
        col = mix(col, vec3f(0.95, 0.62, 0.32), lan_mask);
    }

    let mist_band = exp(-max(p.y - HORIZON_Y, 0.0) * 14.0) * (0.48 + 0.52 * fbm2(vec2f(p.x * 2.1 + t * 0.03, p.y * 7.5)));
    col = mix(col, vec3f(0.098, 0.118, 0.152), mist_band * 0.56);
    return col;
}

fn render_floor(p: vec2f, t: f32, lightning: f32, frenzy: f32) -> vec3f {
    let depth = max(HORIZON_Y - p.y, 0.005);
    let z = 0.22 / depth;
    let fp = vec2f(p.x * z * 0.68, z * 0.48);

    let grain = fbm2(fp * 1.9);
    var stone = vec3f(0.046, 0.055, 0.072) * mix(0.76, 1.24, grain);

    let row_id = floor(fp.y * 0.80);
    let row_shift = hash11(row_id * 7.3) * 0.62;
    let seam = smoothstep(0.474, 0.495, max(abs(fract(fp.x * 0.56 + row_shift) - 0.5), abs(fract(fp.y * 0.80) - 0.5)));
    stone *= (1.0 - seam * smoothstep(0.0, 0.14, depth) * 0.48);

    let puddle = smoothstep(0.35, 0.70, fbm2(fp * 0.45 + vec2f(2.3, -1.6)));
    let shimmer = smoothstep(0.38, 0.90, noise(vec2f(fp.x * 2.6, fp.y * 5.8 + t * 0.15)));
    let moon_refl = exp(-pow(p.x * 2.6, 2.0)) * smoothstep(0.0, 0.15, depth) * exp(-depth * 1.45);
    stone += vec3f(0.56, 0.60, 0.70) * moon_refl * (0.18 + puddle * 0.34 * shimmer);

    if p.x < -0.18 && depth < 0.36 {
        let lan_refl_x = exp(-pow((p.x + 0.43) * 9.5, 2.0)) * exp(-depth * 4.5);
        stone += vec3f(0.88, 0.44, 0.18) * lan_refl_x * puddle * 0.20 * shimmer;
    }

    let rip_uv = fp * 1.45;
    let rip_seed = hash21(floor(rip_uv));
    if rip_seed > 0.58 && puddle > 0.15 {
        let rip_t = fract(t * 0.95 + rip_seed * 7.1);
        let rip_ring = exp(-pow(abs(length(fract(rip_uv) - vec2f(0.5)) - rip_t * 0.40) * 36.0, 2.0)) * (1.0 - rip_t);
        stone += vec3f(0.38, 0.44, 0.56) * rip_ring * puddle * 0.36 * smoothstep(0.02, 0.16, depth);
    }

    let mist = exp(-depth * 9.5);
    let fog_col = vec3f(0.098, 0.118, 0.152) + vec3f(0.24, 0.30, 0.42) * lightning * 0.42;
    stone = mix(stone, fog_col, mist * 0.78);

    stone += vec3f(0.22, 0.27, 0.38) * lightning * (0.16 + puddle * 0.22);
    let outer = smoothstep(0.50, 1.12, abs(p.x) * 0.68 + max(-p.y - 0.24, 0.0));
    stone *= mix(1.0, 0.68, outer);
    stone += vec3f(0.032, 0.006, 0.009) * frenzy * smoothstep(0.45, 0.0, length(p - arena.hero.xy));
    return stone;
}

fn eval_slash(p: vec2f, s: vec4f, sm: vec4f, floor_glow: ptr<function, f32>) -> vec3f {
    let age = s.w;
    if age >= 1.0 {
        return vec3f(0.0);
    }
    let q = p - s.xy;
    let r = length(q);
    let radius = sm.y * 1.15;
    let half_span = sm.x;

    if p.y < HORIZON_Y && sm.w < 1.5 {
        let pool_d = length(vec2f(p.x - s.xy.x, (p.y - (s.xy.y - 0.11)) * 2.8));
        *floor_glow += exp(-pool_d * 4.8) * (1.0 - age) * sm.z * 0.22;
    }

    if r > radius + 0.10 || r < max(radius - 0.15, 0.0) {
        return vec3f(0.0);
    }
    let ang = atan2(q.y, q.x);
    let diff = wrap_angle(ang - s.z);
    if abs(diff) > half_span {
        return vec3f(0.0);
    }

    let prog = clamp(age, 0.0, 1.0);
    let fade = pow(1.0 - prog, 1.42);
    let norm_span = abs(diff) / max(half_span, 0.01);
    let taper = pow(clamp(1.0 - norm_span, 0.0, 1.0), 0.78);
    let sweep_r = radius * mix(0.93, 1.05, prog);
    let width = mix(0.032, 0.004, prog) * (0.14 + 0.86 * taper);

    let brush = noise(vec2f(diff * 20.0, r * 44.0 - prog * 5.0));
    let dist_edge = r - sweep_r;
    let outer_solid = smoothstep(width * 0.34, -width * 0.04, dist_edge)
                    * smoothstep(-width * 0.88, -width * 0.12, dist_edge);
    let inner_whisp = smoothstep(-width * 0.28, -width * 0.68, dist_edge)
                    * smoothstep(-width * 1.70, -width * 0.58, dist_edge)
                    * smoothstep(0.35, 0.78, brush);
    let body = clamp(outer_solid + inner_whisp * 0.65, 0.0, 1.0) * taper;
    let leading = exp(-pow(abs(dist_edge - width * 0.20) / 0.0020, 2.0)) * taper;
    let echo_line = exp(-pow(abs(dist_edge + width * 1.15) / 0.0014, 2.0)) * taper * 0.42;

    var trail_col = vec3f(0.84, 0.08, 0.12);
    if sm.w > 1.5 {
        trail_col = vec3f(0.72, 0.80, 0.92);
    } else if sm.w > 0.5 {
        trail_col = vec3f(0.96, 0.11, 0.14);
    }
    let core_col = vec3f(1.20, 1.16, 1.10);
    return (trail_col * body * 0.95 + core_col * (leading * 1.18 + echo_line)) * (sm.z * fade * 0.88);
}

fn eval_spark(p: vec2f, sp: vec4f) -> vec3f {
    let age = sp.w;
    if age >= 1.0 {
        return vec3f(0.0);
    }
    let q = p - sp.xy;
    if dot(q, q) > 0.08 {
        return vec3f(0.0);
    }
    let fade = 1.0 - age;
    var sum = vec3f(0.0);
    for (var i: i32 = 0; i < 6; i = i + 1) {
        let fi = f32(i);
        let a = sp.z + (fi - 2.5) * 0.38 + (hash11(fi * 17.1 + sp.x * 11.3) - 0.5) * 0.35;
        let speed = 0.28 + 0.32 * hash11(fi * 29.7 + sp.y * 9.1);
        let dir = vec2f(cos(a), sin(a));
        let head = dir * (age * speed) + vec2f(0.0, -0.35 * age * age);
        let tail = dir * max(age * speed - 0.032 * fade, 0.0) + vec2f(0.0, -0.30 * age * age);
        let d = sd_segment(q, tail, head);
        sum += mix(vec3f(0.95, 0.16, 0.12), vec3f(1.22, 1.00, 0.72), fade * 0.85) * (smoothstep(0.0016, 0.0003, d) * fade);
    }
    return sum;
}

fn draw_enemy(p: vec2f, e: vec4f, meta: vec4f, lightning: f32, col: ptr<function, vec3f>) {
    let kind = e.z;
    if kind < 0.5 {
        return;
    }
    let sc = max(meta.z, 0.6) * 1.38;
    let rel = p - e.xy;
    let bound = select(0.16 * sc, 0.24 * sc, kind > 2.5);
    if abs(rel.x) > bound || abs(rel.y) > bound {
        return;
    }

    let face_x = select(-1.0, 1.0, meta.x >= 0.0);
    let phase = e.w;
    let death_t = select(0.0, clamp(e.w, 0.0, 1.0), kind > 2.5);
    let alpha = select(1.0, 1.0 - smoothstep(0.36, 1.0, death_t), kind > 2.5);
    if alpha <= 0.005 {
        return;
    }

    if kind < 2.5 {
        let sp = vec2f(rel.x, (rel.y + 0.056 * sc) * 4.4);
        *col *= (1.0 - exp(-dot(sp, sp) / (0.0014 * sc * sc)) * 0.56);
    }

    let slice_dir = normalize(meta.xy + vec2f(1e-4, 0.0));
    let slice_norm = vec2f(-slice_dir.y, slice_dir.x);
    let side = dot(rel, slice_norm);
    var q = rel;
    var cut_line = 0.0;
    var ink_spray = 0.0;
    if kind > 2.5 {
        let sep = (0.010 + death_t * 0.058) * sc;
        q -= slice_norm * select(-sep, sep, side >= 0.0);
        q.y += select(death_t * 0.026, -death_t * 0.022, side >= 0.0) * sc;
        cut_line = smoothstep(0.0020 * sc, 0.0004 * sc, abs(side))
                 * (1.0 - smoothstep(0.18, 0.72, death_t))
                 * smoothstep(0.064 * sc, 0.012 * sc, abs(dot(rel, slice_dir)));
        let spray_coord = dot(rel, slice_dir) - death_t * 0.095 * sc;
        ink_spray = smoothstep(0.022 * sc, 0.0, abs(side))
                  * smoothstep(0.0, 0.09 * sc, dot(rel, slice_dir))
                  * exp(-abs(spray_coord) * 18.0 / sc)
                  * step(0.42, noise(rel * 55.0 / sc))
                  * (1.0 - death_t);
    }

    q = vec2f(q.x * face_x, q.y) / sc;
    let is_brute = kind > 1.5 && kind < 2.5;
    let stride = select(0.45, sin(phase), kind < 2.5);
    let lean = select(0.028, 0.015, is_brute);
    let top_y = select(0.028, 0.036, is_brute);
    let tk = select(0.0062, 0.0110, is_brute);

    let hip = vec2f(0.0, -0.012);
    let neck = vec2f(lean, top_y);
    let head = vec2f(lean + 0.004, top_y + select(0.015, 0.019, is_brute));
    let f_a = vec2f(0.030 * stride, -0.056);
    let f_b = vec2f(-0.030 * stride, -0.056);
    let k_a = mix(hip, f_a, 0.50) + vec2f(0.012, 0.007 * max(stride, 0.0));
    let k_b = mix(hip, f_b, 0.50) + vec2f(0.011, 0.007 * max(-stride, 0.0));
    let hand_f = neck + vec2f(0.027, -0.010 - 0.005 * stride);
    let hand_b = neck + vec2f(-0.022, -0.016 + 0.005 * stride);

    let d_head = length(q - head) - select(0.0105, 0.0135, is_brute);
    let d_torso = sd_tapered_seg(q, hip, neck, tk * 0.82, tk * 1.12);
    var d = min(d_head, d_torso);
    d = min(d, sd_tapered_seg(q, hip, k_a, tk * 0.68, tk * 0.48));
    d = min(d, sd_tapered_seg(q, k_a, f_a, tk * 0.48, tk * 0.36));
    d = min(d, sd_tapered_seg(q, hip, k_b, tk * 0.68, tk * 0.48));
    d = min(d, sd_tapered_seg(q, k_b, f_b, tk * 0.48, tk * 0.36));
    d = min(d, sd_tapered_seg(q, neck, hand_f, tk * 0.55, tk * 0.36));
    d = min(d, sd_tapered_seg(q, neck, hand_b, tk * 0.48, tk * 0.32));

    if is_brute {
        d = min(d, sd_quad3(q, head + vec2f(-0.006, 0.010), head + vec2f(-0.021, 0.024), head + vec2f(-0.014, 0.038), 0.0032, 0.0007));
        d = min(d, sd_quad3(q, head + vec2f(0.006, 0.010), head + vec2f(0.023, 0.022), head + vec2f(0.017, 0.036), 0.0032, 0.0007));
        d = min(d, sd_triangle(q, neck + vec2f(-0.024, -0.002), neck + vec2f(0.024, 0.002), neck + vec2f(0.0, 0.013)) - 0.002);
        d = min(d, sd_triangle(q, hip + vec2f(-0.020, -0.023), hip + vec2f(0.012, -0.018), hip + vec2f(0.0, 0.006)) - 0.001);
    } else if kind < 1.5 {
        let b0 = head + vec2f(-0.008, 0.002);
        d = min(d, sd_quad3(q, b0, b0 + vec2f(-0.024, -0.002 + 0.004 * sin(phase * 1.4)), b0 + vec2f(-0.042, -0.006 + 0.008 * sin(phase * 1.4 - 1.2)), 0.0022, 0.0006));
    }

    let body_mask = smoothstep(0.0012, -0.0005, d) * alpha;
    let head_rim = smoothstep(0.0018, 0.0, abs(d_head)) * smoothstep(0.001, 0.009, q.y - head.y) * alpha;
    let shoulder_rim = smoothstep(0.0016, 0.0, abs(d_torso)) * smoothstep(0.010, 0.028, q.y - hip.y) * smoothstep(-0.002, 0.008, (q.x - neck.x) * -sign(e.x + 1e-4) * face_x) * alpha;

    let w_tip = hand_f + select(vec2f(0.052, 0.016), vec2f(0.068, -0.020), is_brute);
    let w_mid = mix(hand_f, w_tip, 0.52) + vec2f(-0.003, 0.006);
    let blade_mask = smoothstep(0.0010, -0.0003, sd_quad3(q, hand_f, w_mid, w_tip, select(0.0012, 0.0018, is_brute), 0.0003)) * alpha;
    let eye = smoothstep(0.0022, 0.0006, length(q - (head + vec2f(0.005, 0.0015)))) * alpha;

    let telegraph = clamp(meta.w, 0.0, 1.0);
    let rim_col = mix(vec3f(0.68, 0.74, 0.84), vec3f(1.0, 1.0, 1.08), lightning * 0.65);
    *col = mix(*col, vec3f(0.008, 0.010, 0.016), body_mask);
    *col += rim_col * clamp(head_rim + shoulder_rim * 0.75, 0.0, 1.0) * 0.82;
    *col = mix(*col, mix(vec3f(0.55, 0.60, 0.70), vec3f(1.10, 0.88, 0.62), telegraph * 0.85), blade_mask);
    *col += select(vec3f(0.95, 0.18, 0.22), vec3f(1.15, 0.45, 0.16), is_brute) * eye;
    *col += vec3f(1.20, 1.05, 0.96) * cut_line * 1.15;
    *col = mix(*col, vec3f(0.62, 0.05, 0.08), ink_spray * 0.88);
}

fn draw_hero(p: vec2f, t: f32, lightning: f32, col: ptr<function, vec3f>) {
    let sc = 1.58;
    let rel = p - arena.hero.xy;
    let facing = arena.hero.z;
    let dash = clamp(arena.hero.w, 0.0, 1.0);
    let swing = clamp(arena.hero_anim.x, 0.0, 1.0);
    let blade_ang = arena.hero_anim.y;
    let frenzy = clamp(arena.hero_anim.z, 0.0, 1.0);

    let sp = vec2f(rel.x, (rel.y + 0.062 * sc) * 3.8);
    *col *= (1.0 - exp(-dot(sp, sp) / (0.0022 * sc * sc)) * 0.65);
    if abs(rel.x) > 0.36 || abs(rel.y) > 0.36 {
        return;
    }

    let face_x = select(-1.0, 1.0, cos(facing) >= 0.0);
    let q = vec2f(rel.x * face_x, rel.y) / sc;

    let breath = sin(t * 2.8) * 0.0022;
    let lean = mix(0.010, 0.044, dash);
    let crouch = mix(0.004, 0.014, dash);
    let hip = vec2f(-0.006 * dash, -0.013 - crouch + breath);
    let neck = vec2f(lean, 0.032 - crouch + breath);
    let head = vec2f(lean + 0.005, 0.050 - crouch + breath);
    let f_f = vec2f(mix(0.028, 0.052, dash), -0.062);
    let f_b = vec2f(mix(-0.028, -0.058, dash), -0.062);
    let k_f = mix(hip, f_f, 0.50) + vec2f(0.016, 0.006);
    let k_b = mix(hip, f_b, 0.50) + vec2f(-0.008, 0.007);

    let collar = neck + vec2f(0.0, 0.003);
    let d_collar = sd_segment(q, collar + vec2f(-0.011, 0.001), collar + vec2f(0.011, -0.001)) - 0.0042;
    let s_len = mix(0.074, 0.130, frenzy * 0.6 + dash * 0.4);
    let w_spd = mix(5.5, 13.5, frenzy);
    let d_scarf = min(
        d_collar,
        min(
            sd_quad3(q, collar + vec2f(-0.005, 0.001), collar + vec2f(-s_len * 0.45, -0.002 + sin(t * w_spd) * 0.010), collar + vec2f(-s_len, -0.012 + sin(t * w_spd - 1.8) * 0.018), 0.0044, 0.0010),
            sd_quad3(q, collar + vec2f(-0.006, -0.002), collar + vec2f(-s_len * 0.36, -0.010 + sin(t * w_spd - 0.7) * 0.008), collar + vec2f(-s_len * 0.76, -0.022 + sin(t * w_spd - 2.3) * 0.014), 0.0034, 0.0008),
        ),
    );
    let scarf_col = vec3f(0.78, 0.06, 0.095) * (0.92 + 0.28 * lightning);
    *col = mix(*col, scarf_col, smoothstep(0.0012, -0.0004, d_scarf));

    let b_dir = vec2f(cos(blade_ang), sin(blade_ang));
    let b_norm = vec2f(-b_dir.y, b_dir.x);
    let grip_w = arena.hero.xy + vec2f(face_x * (neck.x + 0.020), neck.y - 0.011) * sc;
    let pommel_w = grip_w - b_dir * (0.030 * sc);
    let tip_w = grip_w + b_dir * ((0.126 + frenzy * 0.012) * sc);
    let mid_w = mix(grip_w, tip_w, 0.56) + b_norm * (0.008 * sc);
    let d_blade = sd_quad3(p, grip_w, mid_w, tip_w, 0.0020 * sc, 0.0004 * sc);
    let d_hilt = sd_segment(p, pommel_w, grip_w) - 0.0020 * sc;
    let d_guard = sd_segment(p, grip_w - b_norm * 0.0080 * sc, grip_w + b_norm * 0.0080 * sc) - 0.0014 * sc;

    let hand_t = vec2f((grip_w.x - arena.hero.x) * face_x, grip_w.y - arena.hero.y) / sc;
    let elbow_f = mix(neck, hand_t, 0.52) + vec2f(0.005, -0.010);

    var d = length(q - head) - 0.0118;
    d = min(d, sd_tapered_seg(q, hip, neck, 0.0076, 0.0102));
    d = min(d, sd_triangle(q, hip + vec2f(-0.030 - dash * 0.012, -0.024), hip + vec2f(0.012, -0.016), hip + vec2f(0.004, 0.010)) - 0.0012);
    let cloak_wave = sin(t * 7.0) * 0.004;
    d = min(d, sd_triangle(q, neck + vec2f(-0.004, 0.001), neck + vec2f(-0.034 - dash * 0.016, -0.028 + cloak_wave), neck + vec2f(-0.010, -0.036)));
    d = min(d, sd_tapered_seg(q, hip, k_f, 0.0066, 0.0048));
    d = min(d, sd_tapered_seg(q, k_f, f_f, 0.0048, 0.0034));
    d = min(d, sd_tapered_seg(q, hip, k_b, 0.0066, 0.0048));
    d = min(d, sd_tapered_seg(q, k_b, f_b, 0.0048, 0.0034));
    d = min(d, sd_tapered_seg(q, neck, elbow_f, 0.0052, 0.0040));
    d = min(d, sd_tapered_seg(q, elbow_f, hand_t, 0.0040, 0.0032));

    let hat_w = 0.052;
    let hat_base_y = head.y + 0.0025;
    let hat_apex_y = head.y + 0.024;
    let dx_h = abs(q.x - (head.x + 0.001));
    let hat_profile = hat_base_y + (hat_apex_y - hat_base_y) * pow(clamp(1.0 - dx_h / hat_w, 0.0, 1.0), 1.35);
    var d_hat = 1e4;
    if dx_h <= hat_w + 0.004 && q.y >= hat_base_y - 0.004 && q.y <= hat_apex_y + 0.004 {
        d_hat = max(q.y - hat_profile, (hat_base_y - 0.0005) - q.y);
    }
    d_hat = min(d_hat, sd_quad3(q, vec2f(head.x - hat_w, hat_base_y), vec2f(head.x + 0.001, hat_apex_y + 0.0015), vec2f(head.x + hat_w, hat_base_y), 0.0012, 0.0012));

    let body_mask = smoothstep(0.0011, -0.0004, min(d, d_hat));
    let hat_rim = smoothstep(0.0018, 0.0, abs(q.y - hat_profile)) * step(dx_h, hat_w * 0.96);
    let shoulder_rim = smoothstep(0.0015, 0.0, abs(d)) * smoothstep(0.015, 0.032, q.y - hip.y) * step(q.y, hat_base_y);
    let rim_col = mix(vec3f(0.84, 0.88, 0.94), vec3f(1.12, 1.08, 1.05), lightning * 0.65);

    *col = mix(*col, vec3f(0.007, 0.009, 0.014), body_mask);
    *col = mix(*col, scarf_col * 1.08, smoothstep(0.0010, -0.0003, d_collar));
    *col += rim_col * clamp(hat_rim * 1.05 + shoulder_rim * 0.55, 0.0, 1.0);

    *col = mix(*col, vec3f(0.10, 0.08, 0.09), smoothstep(0.0011 * sc, -0.0003 * sc, min(d_hilt, d_guard)));
    *col = mix(*col, mix(vec3f(0.78, 0.84, 0.92), vec3f(1.20, 1.17, 1.12), max(frenzy, swing)), smoothstep(0.0010 * sc, -0.0003 * sc, d_blade));

    *col += mix(vec3f(0.95, 0.16, 0.20), vec3f(1.15, 0.94, 0.72), frenzy * 0.45)
          * smoothstep(0.0022, 0.0006, length(q - (head + vec2f(0.0058, -0.0018))))
          * (0.60 + 0.40 * frenzy);
}

fn aces_tonemap(x: vec3f) -> vec3f {
    return clamp((x * (2.51 * x + vec3f(0.03))) / max(x * (2.43 * x + vec3f(0.59)) + vec3f(0.14), vec3f(1e-4)), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = max(m7.viewport.w, 0.5);
    let t = m7.viewport.z;
    let frenzy = clamp(arena.hero_anim.z, 0.0, 1.0);
    let shockwave = clamp(arena.camera.z, 0.0, 1.0);
    let lightning = clamp(arena.camera.w, 0.0, 1.0);
    let impact_flash = clamp(arena.hero_anim.w, 0.0, 1.0);

    var p = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5) - arena.camera.xy;
    if shockwave > 0.02 {
        let d_h = p - arena.hero.xy;
        let dist = length(d_h) + 1e-4;
        let wave = exp(-pow((dist - ((1.0 - shockwave) * 0.74 + 0.09)) * 28.0, 2.0)) * shockwave;
        p -= (d_h / dist) * wave * 0.012;
    }

    var col = select(
        render_floor(p, t, lightning, frenzy),
        render_sky(p, t, lightning, frenzy, m7.audio.x),
        p.y >= HORIZON_Y,
    );

    let rain_far = rain_streak(p, t, 88.0, 7.5, 5.2, 0.30, 1.9);
    col += vec3f(0.48, 0.54, 0.64) * rain_far * 0.18;
    col = mix(col, vec3f(0.44, 0.05, 0.07), drifting_petal(p, t, 7.2, 0.32, 4.1) * 0.75);

    for (var i: i32 = 0; i < 16; i = i + 1) {
        draw_enemy(p, arena.enemies[i], arena.enemy_meta[i], lightning, &col);
    }

    draw_hero(p, t, lightning, &col);

    var slash_sum = vec3f(0.0);
    var floor_glow = 0.0;
    for (var j: i32 = 0; j < 8; j = j + 1) {
        slash_sum += eval_slash(p, arena.slashes[j], arena.slash_meta[j], &floor_glow);
    }
    col += slash_sum + vec3f(0.75, 0.08, 0.11) * clamp(floor_glow, 0.0, 1.0);

    var spark_sum = vec3f(0.0);
    for (var k: i32 = 0; k < 12; k = k + 1) {
        spark_sum += eval_spark(p, arena.sparks[k]);
    }
    col += spark_sum;

    let rain_near = rain_streak(p, t, 54.0, 4.2, 7.8, 0.26, 7.4);
    col += mix(vec3f(0.62, 0.68, 0.80), vec3f(0.95, 0.98, 1.05), lightning) * rain_near * 0.34;
    col = mix(col, vec3f(0.66, 0.07, 0.09), drifting_petal(p, t, 4.4, 0.58 + frenzy * 0.42, 11.7) * 0.86);

    if m7.mouse.w > 0.5 && arena.cursor_state.z > 0.05 {
        col += vec3f(0.95, 0.92, 0.88) * smoothstep(0.015, 0.0, length(p - arena.cursor_state.xy)) * arena.cursor_state.z * 0.38;
    }

    col = mix(col, vec3f(0.92, 0.90, 0.86), impact_flash * 0.14);
    col *= mix(0.60, 1.0, 1.0 - smoothstep(0.44, 0.99, length(vec2f((uv.x - 0.5) * 1.12, (uv.y - 0.5) * 1.24))));
    col = aces_tonemap(col * m7.tint.rgb);
    let grain = (hash21(uv * m7.viewport.xy + vec2f(fract(t) * 100.0)) - 0.5) / 255.0;
    return vec4f(clamp(col + vec3f(grain), vec3f(0.0), vec3f(1.0)), 1.0);
}
