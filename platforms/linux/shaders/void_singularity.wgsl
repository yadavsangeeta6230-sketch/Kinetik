// M7Wallpaper interactive WGSL shader: void_singularity.wgsl
// Faithful port of assets/shaders/void_singularity.hlsl matching M7Uniforms.

struct WallpaperUniforms {
    viewport: vec4f, // xy = pixels, z = seconds, w = aspect
    tint: vec4f,
    audio: vec4f,    // bass / low-mid / high-mid / overall
    geometry: vec4f, // canvas scale for Fill/Fit/Stretch
    mouse: vec4f,    // xy = pointer uv (bottom-left origin), z = left button, w = pointer here
}
@group(0) @binding(0) var<uniform> m7: WallpaperUniforms;

const RS: f32 = 1.05;
const DISK_IN: f32 = 1.65;
const DISK_OUT: f32 = 7.80;

fn hash21(p: vec2f) -> f32 {
    var p3 = fract(vec3f(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + vec3f(33.33));
    return fract((p3.x + p3.y) * p3.z);
}

fn hash31(p_in: vec3f) -> f32 {
    var p = fract(p_in * 0.1031);
    p += dot(p, p.yzx + vec3f(33.33));
    return fract((p.x + p.y) * p.z);
}

fn noise2(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2f(1.0, 0.0)), u.x),
        mix(hash21(i + vec2f(0.0, 1.0)), hash21(i + vec2f(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm3(p_in: vec2f) -> f32 {
    var p = p_in;
    var v = 0.52 * noise2(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(1.7, 9.2);
    v += 0.30 * noise2(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2f(5.1, 2.3);
    return v + 0.18 * noise2(p);
}

fn sample_space(rd: vec3f) -> vec3f {
    let d = normalize(rd);
    var col = vec3f(0.008, 0.010, 0.018);

    let u = atan2(d.z, d.x);
    let band_coord = d.y + d.x * 0.28 - 0.04;
    let band = exp(-band_coord * band_coord * 14.0);
    let n1 = fbm3(vec2f(u * 2.2, band_coord * 6.5) + vec2f(1.4, -0.8));
    let n2 = fbm3(vec2f(u * 4.8 + n1 * 1.4, band_coord * 11.0) + vec2f(3.7, 2.1));
    let dust_rift = smoothstep(0.32, 0.72, n2);
    col += vec3f(0.055, 0.072, 0.115) * band * n1 * 1.15;
    col += vec3f(0.115, 0.088, 0.068) * exp(-band_coord * band_coord * 42.0) * dust_rift * 0.90;
    col *= mix(1.0, 0.42, exp(-band_coord * band_coord * 68.0) * smoothstep(0.50, 0.78, n1));

    let neb = fbm3(vec2f(u * 1.4 + 2.3, d.y * 4.2));
    col += vec3f(0.032, 0.046, 0.078) * smoothstep(0.52, 0.85, neb) * 0.8;

    let g1 = floor(d * 135.0);
    let f1 = fract(d * 135.0) - vec3f(0.5);
    let r1 = hash31(g1);
    if r1 > 0.972 {
        let off = vec3f(hash31(g1 + 7.1), hash31(g1 + 13.7), hash31(g1 + 21.3)) - vec3f(0.5);
        let sd = length(f1 - off * 0.52);
        let b = smoothstep(0.17, 0.0, sd) * pow(max((r1 - 0.972) / 0.028, 0.0), 1.6);
        let sc = mix(vec3f(0.75, 0.86, 1.0), vec3f(1.0, 0.88, 0.72), hash31(g1 + 29.3));
        col += sc * b * 1.35;
    }

    let g2 = floor(d * 62.0 + vec3f(4.3));
    let f2 = fract(d * 62.0 + vec3f(4.3)) - vec3f(0.5);
    let r2 = hash31(g2);
    if r2 > 0.986 {
        let off = vec3f(hash31(g2 + 3.3), hash31(g2 + 19.1), hash31(g2 + 31.7)) - vec3f(0.5);
        let sd = length(f2 - off * 0.45);
        let core = exp(-sd * 22.0);
        let halo = exp(-sd * 5.8) * 0.25;
        let sc = mix(vec3f(0.72, 0.84, 1.0), vec3f(1.0, 0.82, 0.62), hash31(g2 + 11.7));
        col += sc * (core * 1.35 + halo) * mix(0.55, 1.15, (r2 - 0.986) / 0.014);
    }
    return col;
}

fn sample_disk_volume(pos: vec3f, vel: vec3f, t: f32, bass: f32) -> vec4f {
    let r = length(pos.xz);
    if r < DISK_IN - 0.25 || r > DISK_OUT + 0.4 {
        return vec4f(0.0);
    }

    let rn = clamp((r - DISK_IN) / (DISK_OUT - DISK_IN), 0.0, 1.0);
    let half_h = mix(0.10, 0.52, pow(max(rn, 0.0), 0.72));
    let h_norm = abs(pos.y) / max(half_h, 0.05);
    if h_norm > 2.2 {
        return vec4f(0.0);
    }
    let vert = exp(-h_norm * h_norm * 1.9);

    let ang = atan2(pos.z, pos.x);
    let omega = 1.9 / max(pow(max(r, 0.1), 1.12), 0.45);
    let swirl = ang + t * (0.26 + bass * 0.09) * omega;

    let spiral = vec2f(r * 2.2 + sin(swirl) * 0.65, r * 1.4 + cos(swirl) * 0.65);
    let f1 = fbm3(spiral + vec2f(swirl * 0.45, -t * 0.05));
    let streaks = sin(r * 10.5 - swirl * 2.0 + f1 * 5.2) * 0.5 + 0.5;
    let bands = sin(r * 21.0 + f1 * 4.0) * 0.5 + 0.5;
    let density = clamp(f1 * 0.56 + streaks * 0.30 + bands * 0.14, 0.0, 1.0);

    let env = smoothstep(-0.02, 0.10, rn) * pow(max(1.0 - rn, 0.0), 1.55);
    let inner_rim = exp(-rn * 8.5) * smoothstep(-0.01, 0.035, rn);
    let d = vert * (density * env * 1.45 + inner_rim * 1.10);

    let tangent = normalize(vec3f(-pos.z, 0.0, pos.x) + vec3f(1e-4, 0.0, 0.0));
    let doppler = dot(tangent, -vel);
    let beam = mix(0.36, 1.85, clamp(doppler * 0.56 + 0.48, 0.0, 1.0));

    let temp = clamp(inner_rim * 0.90 + (1.0 - rn) * 0.55 + doppler * 0.24 + (density - 0.5) * 0.22, 0.0, 1.0);
    let c_cool = vec3f(0.42, 0.09, 0.02);
    let c_mid = vec3f(1.18, 0.52, 0.14);
    let c_hot = vec3f(1.55, 1.38, 1.12);
    var rgb = mix(c_cool, c_mid, smoothstep(0.0, 0.48, temp));
    rgb = mix(rgb, c_hot, smoothstep(0.46, 1.0, temp));
    rgb += vec3f(1.25, 0.92, 0.58) * inner_rim * 0.35;

    return vec4f(rgb * beam * d, d);
}

fn aces_tonemap(x: vec3f) -> vec3f {
    return clamp((x * (2.51 * x + vec3f(0.03))) / max(x * (2.43 * x + vec3f(0.59)) + vec3f(0.14), vec3f(1e-4)), vec3f(0.0), vec3f(1.0));
}

@fragment
fn fs_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = max(m7.viewport.w, 0.5);
    let t = m7.viewport.z;
    let bass = m7.audio.x;
    let click_pulse = select(0.0, clamp(m7.mouse.z, 0.0, 1.0), m7.mouse.w > 0.5);

    var sp = vec2f((uv.x - 0.5) * aspect, uv.y - 0.5) * 2.15;
    let yaw = select(sin(t * 0.07) * 0.24, (m7.mouse.x - 0.5) * 1.1, m7.mouse.w > 0.5);
    let pitch = 0.155 + select(sin(t * 0.05) * 0.03, (m7.mouse.y - 0.5) * 0.42, m7.mouse.w > 0.5);
    let roll = -0.115;
    let cr = cos(roll);
    let sr = sin(roll);
    sp = vec2f(cr * sp.x - sr * sp.y, sr * sp.x + cr * sp.y);

    let dist_cam = 16.5 - click_pulse * 1.1;
    let cy = cos(yaw);
    let sy = sin(yaw);
    let cp = cos(pitch);
    let spitch = sin(pitch);
    let ro = vec3f(sy * cp, spitch, cy * cp) * dist_cam;
    let fwd = normalize(-ro);
    let right = normalize(cross(vec3f(0.0, 1.0, 0.0), fwd));
    let up = cross(fwd, right);
    let rd = normalize(fwd * 2.05 + right * sp.x + up * sp.y);

    var pos = ro;
    var vel = rd;
    var plasma = vec3f(0.0);
    var trans = 1.0;
    var hit_horizon = false;
    var min_r = 1e4;
    let bend = 1.85 + click_pulse * 0.20;

    for (var i: i32 = 0; i < 48; i = i + 1) {
        let r2 = dot(pos, pos);
        let r = sqrt(max(r2, 1e-4));
        min_r = min(min_r, r);
        if r < RS {
            hit_horizon = true;
            break;
        }
        if r > 23.0 && i > 10 {
            break;
        }

        let disk_dist = abs(pos.y) + max(DISK_IN - r, 0.0) + max(r - DISK_OUT, 0.0);
        let step_size = min(
            clamp((r - RS * 0.85) * 0.20, 0.06, 0.90),
            clamp(disk_dist * 0.42 + 0.085, 0.085, 0.72),
        );
        let accel = -pos * (bend / max(r2 * r, 0.25));
        vel = normalize(vel + accel * step_size);
        let next_pos = pos + vel * step_size;

        let vol = sample_disk_volume(0.5 * (pos + next_pos), vel, t, bass);
        if vol.a > 0.001 {
            let absorb = exp(-vol.a * step_size * 1.45);
            plasma += vol.rgb * trans * step_size * 1.55;
            trans *= absorb;
            if trans < 0.015 {
                break;
            }
        }
        pos = next_pos;
    }

    var ring = vec3f(0.0);
    if !hit_horizon {
        let pr = exp(-pow((min_r - RS * 1.18) * 14.0, 2.0));
        let corona = exp(-max(min_r - RS * 1.12, 0.0) * 1.65) * 0.28;
        ring = vec3f(1.55, 1.18, 0.78) * pr * 0.88 + vec3f(0.95, 0.44, 0.16) * corona;
    }

    let bg = select(sample_space(vel), vec3f(0.0), hit_horizon);
    var col = bg * trans + plasma + ring;

    let center_d = length(sp);
    col += vec3f(0.55, 0.22, 0.07) * exp(-center_d * 1.45) * 0.12 * trans;

    col = aces_tonemap(col * m7.tint.rgb * 1.08);
    let grain = (hash21(uv * m7.viewport.xy + vec2f(fract(t) * 100.0)) - 0.5) / 255.0;
    return vec4f(clamp(col + vec3f(grain), vec3f(0.0), vec3f(1.0)), 1.0);
}
