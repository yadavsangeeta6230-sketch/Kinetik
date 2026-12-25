#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform vec4 uViewport; // xy = pixels, z = seconds, w = aspect
uniform vec4 uTint;
uniform vec4 uAudio;    // bass, low-mid, high-mid, overall
uniform vec4 uGeometry; // canvas scale for Fill/Fit/Stretch
uniform vec4 uMouse;    // xy = touch uv (bottom-left origin), z = pressed, w = inside

const float RS = 1.05;
const float DISK_IN = 1.65;
const float DISK_OUT = 7.80;

float hash21(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

float hash31(vec3 p) {
    p = fract(p * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

float noise2(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2(1.0, 0.0)), u.x),
        mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), u.x),
        u.y
    );
}

float fbm3(vec2 p) {
    float v = 0.52 * noise2(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(1.7, 9.2);
    v += 0.30 * noise2(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(5.1, 2.3);
    return v + 0.18 * noise2(p);
}

vec3 sampleSpace(vec3 rd) {
    vec3 d = normalize(rd);
    vec3 col = vec3(0.008, 0.010, 0.018);

    float u = atan(d.z, d.x);
    float bandCoord = d.y + d.x * 0.28 - 0.04;
    float band = exp(-bandCoord * bandCoord * 14.0);
    float n1 = fbm3(vec2(u * 2.2, bandCoord * 6.5) + vec2(1.4, -0.8));
    float n2 = fbm3(vec2(u * 4.8 + n1 * 1.4, bandCoord * 11.0) + vec2(3.7, 2.1));
    float dustRift = smoothstep(0.32, 0.72, n2);
    col += vec3(0.055, 0.072, 0.115) * band * n1 * 1.15;
    col += vec3(0.115, 0.088, 0.068) * exp(-bandCoord * bandCoord * 42.0) * dustRift * 0.90;
    col *= mix(1.0, 0.42, exp(-bandCoord * bandCoord * 68.0) * smoothstep(0.50, 0.78, n1));

    float neb = fbm3(vec2(u * 1.4 + 2.3, d.y * 4.2));
    col += vec3(0.032, 0.046, 0.078) * smoothstep(0.52, 0.85, neb) * 0.8;

    vec3 g1 = floor(d * 135.0);
    vec3 f1 = fract(d * 135.0) - 0.5;
    float r1 = hash31(g1);
    if (r1 > 0.972) {
        vec3 off = vec3(hash31(g1 + 7.1), hash31(g1 + 13.7), hash31(g1 + 21.3)) - 0.5;
        float sd = length(f1 - off * 0.52);
        float b = smoothstep(0.17, 0.0, sd) * pow(max((r1 - 0.972) / 0.028, 0.0), 1.6);
        vec3 sc = mix(vec3(0.75, 0.86, 1.0), vec3(1.0, 0.88, 0.72), hash31(g1 + 29.3));
        col += sc * b * 1.35;
    }

    vec3 g2 = floor(d * 62.0 + 4.3);
    vec3 f2 = fract(d * 62.0 + 4.3) - 0.5;
    float r2 = hash31(g2);
    if (r2 > 0.986) {
        vec3 off = vec3(hash31(g2 + 3.3), hash31(g2 + 19.1), hash31(g2 + 31.7)) - 0.5;
        float sd = length(f2 - off * 0.45);
        float core = exp(-sd * 22.0);
        float halo = exp(-sd * 5.8) * 0.25;
        vec3 sc = mix(vec3(0.72, 0.84, 1.0), vec3(1.0, 0.82, 0.62), hash31(g2 + 11.7));
        col += sc * (core * 1.35 + halo) * mix(0.55, 1.15, (r2 - 0.986) / 0.014);
    }
    return col;
}

vec4 sampleDiskVolume(vec3 pos, vec3 vel, float t, float bass) {
    float r = length(pos.xz);
    if (r < DISK_IN - 0.25 || r > DISK_OUT + 0.4) return vec4(0.0);

    float rn = clamp((r - DISK_IN) / (DISK_OUT - DISK_IN), 0.0, 1.0);
    float halfH = mix(0.10, 0.52, pow(max(rn, 0.0), 0.72));
    float hNorm = abs(pos.y) / max(halfH, 0.05);
    if (hNorm > 2.2) return vec4(0.0);
    float vert = exp(-hNorm * hNorm * 1.9);

    float ang = atan(pos.z, pos.x);
    float omega = 1.9 / max(pow(max(r, 0.1), 1.12), 0.45);
    float swirl = ang + t * (0.26 + bass * 0.09) * omega;

    vec2 spiral = vec2(r * 2.2 + sin(swirl) * 0.65, r * 1.4 + cos(swirl) * 0.65);
    float f1 = fbm3(spiral + vec2(swirl * 0.45, -t * 0.05));
    float streaks = sin(r * 10.5 - swirl * 2.0 + f1 * 5.2) * 0.5 + 0.5;
    float bands = sin(r * 21.0 + f1 * 4.0) * 0.5 + 0.5;
    float density = clamp(f1 * 0.56 + streaks * 0.30 + bands * 0.14, 0.0, 1.0);

    float env = smoothstep(-0.02, 0.10, rn) * pow(max(1.0 - rn, 0.0), 1.55);
    float innerRim = exp(-rn * 8.5) * smoothstep(-0.01, 0.035, rn);
    float d = vert * (density * env * 1.45 + innerRim * 1.10);

    vec3 tangent = normalize(vec3(-pos.z, 0.0, pos.x) + vec3(1e-4, 0.0, 0.0));
    float doppler = dot(tangent, -vel);
    float beam = mix(0.36, 1.85, clamp(doppler * 0.56 + 0.48, 0.0, 1.0));

    float temp = clamp(innerRim * 0.90 + (1.0 - rn) * 0.55 + doppler * 0.24 + (density - 0.5) * 0.22, 0.0, 1.0);
    vec3 cCool = vec3(0.42, 0.09, 0.02);
    vec3 cMid  = vec3(1.18, 0.52, 0.14);
    vec3 cHot  = vec3(1.55, 1.38, 1.12);
    vec3 rgb = mix(cCool, cMid, smoothstep(0.0, 0.48, temp));
    rgb = mix(rgb, cHot, smoothstep(0.46, 1.0, temp));
    rgb += vec3(1.25, 0.92, 0.58) * innerRim * 0.35;

    return vec4(rgb * beam * d, d);
}

vec3 acesToneMap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4), 0.0, 1.0);
}

void main() {
    vec2 uv = vUv;
    float aspect = max(uViewport.w, 0.4);
    float t = uViewport.z;
    float bass = uAudio.x;
    float clickPulse = (uMouse.w > 0.5) ? clamp(uMouse.z, 0.0, 1.0) : 0.0;

    // Fit cleanly on both landscape tablets and tall portrait phones.
    float zoom = (aspect < 1.0) ? (2.15 / max(aspect * 1.15, 0.62)) : 2.15;
    vec2 sp = vec2((uv.x - 0.5) * aspect, uv.y - 0.5) * zoom;
    float yaw = (uMouse.w > 0.5) ? (uMouse.x - 0.5) * 1.1 : sin(t * 0.07) * 0.24;
    float pitch = 0.155 + ((uMouse.w > 0.5) ? (uMouse.y - 0.5) * 0.42 : sin(t * 0.05) * 0.03);
    float roll = -0.115;
    float cr = cos(roll), sr = sin(roll);
    sp = vec2(cr * sp.x - sr * sp.y, sr * sp.x + cr * sp.y);

    float distCam = 16.5 - clickPulse * 1.1;
    float cy = cos(yaw), sy = sin(yaw);
    float cp = cos(pitch), spitch = sin(pitch);
    vec3 ro = vec3(sy * cp, spitch, cy * cp) * distCam;
    vec3 fwd = normalize(-ro);
    vec3 right = normalize(cross(vec3(0.0, 1.0, 0.0), fwd));
    vec3 up = cross(fwd, right);
    vec3 rd = normalize(fwd * 2.05 + right * sp.x + up * sp.y);

    vec3 pos = ro;
    vec3 vel = rd;
    vec3 plasma = vec3(0.0);
    float trans = 1.0;
    bool hitHorizon = false;
    float minR = 1e4;
    float bend = 1.85 + clickPulse * 0.20;

    for (int i = 0; i < 42; ++i) {
        float r2 = dot(pos, pos);
        float r = sqrt(max(r2, 1e-4));
        minR = min(minR, r);
        if (r < RS) {
            hitHorizon = true;
            break;
        }
        if (r > 23.0 && i > 10) break;

        float diskDist = abs(pos.y) + max(DISK_IN - r, 0.0) + max(r - DISK_OUT, 0.0);
        float stepSize = min(
            clamp((r - RS * 0.85) * 0.22, 0.07, 0.95),
            clamp(diskDist * 0.45 + 0.095, 0.095, 0.78)
        );
        vec3 accel = -pos * (bend / max(r2 * r, 0.25));
        vel = normalize(vel + accel * stepSize);
        vec3 nextPos = pos + vel * stepSize;

        vec4 vol = sampleDiskVolume(0.5 * (pos + nextPos), vel, t, bass);
        if (vol.a > 0.001) {
            float absorb = exp(-vol.a * stepSize * 1.45);
            plasma += vol.rgb * trans * stepSize * 1.55;
            trans *= absorb;
            if (trans < 0.015) break;
        }
        pos = nextPos;
    }

    vec3 ring = vec3(0.0);
    if (!hitHorizon) {
        float pr = exp(-pow((minR - RS * 1.18) * 14.0, 2.0));
        float corona = exp(-max(minR - RS * 1.12, 0.0) * 1.65) * 0.28;
        ring = vec3(1.55, 1.18, 0.78) * pr * 0.88 + vec3(0.95, 0.44, 0.16) * corona;
    }

    vec3 bg = hitHorizon ? vec3(0.0) : sampleSpace(vel);
    vec3 col = bg * trans + plasma + ring;

    float centerD = length(sp);
    col += vec3(0.55, 0.22, 0.07) * exp(-centerD * 1.45) * 0.12 * trans;

    col = acesToneMap(col * uTint.rgb * 1.08);
    float grain = (hash21(uv * uViewport.xy + fract(t) * 100.0) - 0.5) / 255.0;
    fragColor = vec4(clamp(col + grain, 0.0, 1.0), 1.0);
}
