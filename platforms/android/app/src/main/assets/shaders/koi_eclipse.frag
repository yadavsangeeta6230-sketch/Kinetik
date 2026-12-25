#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform vec4 uViewport; // xy = pixels, z = seconds, w = aspect
uniform vec4 uTint;
uniform vec4 uAudio;    // bass, low-mid, high-mid, overall
uniform vec4 uGeometry; // canvas scale for Fill/Fit/Stretch
uniform vec4 uMouse;    // xy = touch uv (bottom-left origin), z = pressed, w = inside

const float PI = 3.14159265;

float hash21(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash21(i), hash21(i + vec2(1.0, 0.0)), u.x),
        mix(hash21(i + vec2(0.0, 1.0)), hash21(i + vec2(1.0, 1.0)), u.x),
        u.y
    );
}

float fbm2(vec2 p) {
    float v = 0.58 * noise(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(2.3, 7.1);
    return v + 0.42 * noise(p);
}

float causticPool(vec2 p, float t) {
    vec2 w1 = vec2(fbm2(p * 1.9 + vec2(t * 0.12, -t * 0.09)), fbm2(p * 1.9 + vec2(-t * 0.10, t * 0.11) + 4.3));
    float f1 = abs(fbm2(p * 3.1 + w1 * 1.35 + vec2(t * 0.08, -t * 0.06)) - 0.52);
    float f2 = abs(fbm2(p * 3.8 - w1 * 1.10 + vec2(-t * 0.07, t * 0.09) + 2.7) - 0.50);
    float c1 = exp(-f1 * 13.0);
    float c2 = exp(-f2 * 15.0);
    float s = c1 * 0.58 + c2 * 0.52;
    return clamp(s * s * 1.45, 0.0, 1.0);
}

float waterHeight(vec2 p, float t, vec2 mp, float activeM, float clickM) {
    float h = sin(p.x * 11.0 + p.y * 5.0 + t * 1.6) * 0.25
            + sin(p.y * 14.0 - p.x * 7.0 - t * 1.3) * 0.22
            + noise(p * 7.5 + vec2(t * 0.35, -t * 0.28)) * 0.55;
    if (activeM > 0.5) {
        float dm = length(p - mp);
        h += sin(dm * 38.0 - t * 9.0) * exp(-dm * 5.8) * (0.28 + clickM * 0.52);
    }
    return h;
}

void drawKoi(
    vec2 p,
    vec2 center,
    float heading,
    float scale,
    float swimPhase,
    float kind,
    float caust,
    inout vec3 col,
    bool shadowOnly
) {
    vec2 rel = p - center;
    float bound = 0.34 * scale;
    if (abs(rel.x) > bound || abs(rel.y) > bound) return;
    float ca = cos(-heading), sa = sin(-heading);
    vec2 q = vec2(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y) / scale;
    if (q.x < -0.30 || q.x > 0.16 || abs(q.y) > 0.18) return;

    float sNorm = clamp((0.12 - q.x) / 0.38, 0.0, 1.0);
    float spineY = sin(swimPhase - sNorm * 4.3) * (0.004 + 0.040 * sNorm * sNorm);
    float dy = q.y - spineY;

    float bodyU = clamp((0.115 - q.x) / 0.265, 0.0, 1.0);
    float halfW = 0.041 * pow(max(sin(bodyU * PI), 0.0), 0.62) * mix(1.06, 0.34, bodyU);
    float snout = 1.0;
    if (q.x > 0.082) {
        float ex = (q.x - 0.082) / 0.036;
        halfW = 0.026 * sqrt(max(1.0 - ex * ex, 0.0));
        snout = step(q.x, 0.118);
    }
    float bodyMask = (q.x >= -0.150 && q.x <= 0.120)
                   ? smoothstep(halfW + 0.0045, halfW - 0.0025, abs(dy)) * snout
                   : 0.0;

    float tailU = clamp((-0.128 - q.x) / 0.145, 0.0, 1.0);
    float fork = 0.012 * pow(tailU, 1.8);
    float tailW = mix(0.011, 0.056, pow(tailU, 0.78));
    float veilEdge = (1.0 - smoothstep(0.65, 1.0, tailU)) * smoothstep(fork - 0.004, fork + 0.018, abs(dy));
    float tailMask = (q.x <= -0.125 && q.x >= -0.275)
                   ? smoothstep(tailW + 0.008, tailW * 0.55, abs(dy)) * veilEdge * (0.86 + 0.14 * sin(dy * 120.0))
                   : 0.0;

    float fSwing = sin(swimPhase * 0.5 + 0.4) * 0.12;
    vec2 fL = vec2(q.x - 0.028, q.y - spineY - 0.032);
    vec2 fR = vec2(q.x - 0.028, q.y - spineY + 0.032);
    float cl = cos(0.75 + fSwing), sl = sin(0.75 + fSwing);
    float cr = cos(-0.75 - fSwing), sr = sin(-0.75 - fSwing);
    vec2 pl = vec2(cl * fL.x - sl * fL.y, sl * fL.x + cl * fL.y);
    vec2 pr = vec2(cr * fR.x - sr * fR.y, sr * fR.x + cr * fR.y);
    float pecL = smoothstep(0.030, 0.010, length(vec2(pl.x * 0.54, pl.y * 1.15)));
    float pecR = smoothstep(0.030, 0.010, length(vec2(pr.x * 0.54, pr.y * 1.15)));
    float finMask = clamp(max(tailMask * 0.90, max(pecL, pecR) * 0.78), 0.0, 1.0);

    if (shadowOnly) {
        col *= (1.0 - clamp(bodyMask * 0.52 + finMask * 0.22, 0.0, 1.0) * 0.58);
        return;
    }

    vec3 finCol = (kind > 1.5) ? vec3(0.95, 0.78, 0.44) : vec3(0.94, 0.89, 0.82);
    col = mix(col, finCol, finMask * 0.48 * (1.0 - bodyMask * 0.45));

    if (bodyMask > 0.002) {
        float pat = fbm2(vec2(q.x * 13.0 + kind * 5.7, dy * 15.0 + 1.1));
        float pat2 = fbm2(vec2(q.x * 19.0 + 8.3, dy * 16.0 - kind * 2.9));
        vec3 base;
        if (kind < 0.5) {
            base = mix(vec3(0.95, 0.91, 0.84), vec3(0.90, 0.20, 0.09), smoothstep(0.45, 0.56, pat));
        } else if (kind < 1.5) {
            base = vec3(0.93, 0.89, 0.82);
            base = mix(base, vec3(0.86, 0.16, 0.09), smoothstep(0.44, 0.55, pat));
            base = mix(base, vec3(0.06, 0.07, 0.08), smoothstep(0.56, 0.63, pat2));
        } else {
            base = mix(vec3(0.76, 0.48, 0.16), vec3(0.98, 0.82, 0.40), smoothstep(0.28, 0.74, pat));
        }
        float scales = sin(q.x * 185.0 + abs(dy) * 70.0) * sin(dy * 220.0);
        base *= (0.94 + 0.06 * clamp(scales, 0.0, 1.0));

        float ny = clamp(dy / max(halfW, 0.004), -1.0, 1.0);
        float nz = sqrt(clamp(1.0 - ny * ny, 0.0, 1.0));
        vec3 n = normalize(vec3(-0.14, ny * 0.72, nz));
        vec3 l = normalize(vec3(0.45, 0.38, 0.81));
        float diff = clamp(dot(n, l), 0.0, 1.0) * 0.68 + 0.36;
        float spec = pow(clamp(dot(n, normalize(l + vec3(0.0, 0.0, 1.0))), 0.0, 1.0), 26.0);
        float dorsal = exp(-pow(dy * 95.0, 2.0)) * smoothstep(0.06, -0.02, q.x) * smoothstep(-0.13, -0.06, q.x);
        base = base * diff + vec3(1.0, 0.94, 0.84) * (spec * 0.48 + dorsal * 0.24);
        base += vec3(0.20, 0.34, 0.32) * caust * 0.18;

        float eyes = max(smoothstep(0.0052, 0.0030, length(q - vec2(0.088, 0.0145))),
                         smoothstep(0.0052, 0.0030, length(q - vec2(0.088, -0.0145))));
        base = mix(base, vec3(0.02, 0.02, 0.03), eyes);
        col = mix(col, base, bodyMask);
    }
}

void drawLilyPad(vec2 p, vec2 c, float r, float rot, inout vec3 col) {
    vec2 rel = p - c;
    if (dot(rel, rel) > (r * 1.45) * (r * 1.45)) return;

    float sh = smoothstep(r * 1.12, r * 0.52, length(p - (c + vec2(-0.022, -0.028))));
    col *= (1.0 - sh * 0.52);

    float ca = cos(rot), sa = sin(rot);
    vec2 q = vec2(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y);
    float dist = length(q);
    float ang = atan(q.y, q.x);
    float notch = smoothstep(0.14, 0.25, abs(ang));
    float edgeR = r * (0.95 + 0.045 * sin(ang * 8.0 + rot) + 0.015 * sin(ang * 17.0));
    float mask = smoothstep(edgeR + 0.003, edgeR - 0.002, dist) * notch;
    if (mask <= 0.002) return;

    float rn = clamp(dist / max(r, 1e-4), 0.0, 1.0);
    float pleat = sin(ang * 14.0) * 0.5 + 0.5;
    float leafN = fbm2(q * 22.0 + c * 9.0);
    vec3 centerG = vec3(0.145, 0.275, 0.145);
    vec3 outerG  = vec3(0.048, 0.125, 0.072);
    vec3 pad = mix(centerG, outerG, pow(rn, 0.85)) * mix(0.82, 1.16, leafN);
    float sunLit = clamp(dot(normalize(rel + vec2(1e-4, 0.0)), normalize(vec2(0.55, 0.65))) * 0.5 + 0.5, 0.0, 1.0);
    pad *= mix(0.74, 1.24, sunLit * (0.7 + 0.3 * pleat));
    pad = mix(pad, vec3(0.28, 0.12, 0.08), smoothstep(0.88, 1.0, rn) * 0.35);
    pad += vec3(0.55, 0.68, 0.62) * smoothstep(0.90, 0.99, rn) * sunLit * 0.28;
    float dew = smoothstep(0.935, 0.985, noise(q * 42.0 + c * 13.0));
    pad += vec3(0.95, 0.94, 0.86) * dew * 0.45;
    col = mix(col, pad, mask);
}

void drawLotus(vec2 p, vec2 c, float r, inout vec3 col) {
    vec2 q = p - c;
    float d = length(q);
    if (d > r * 1.35) return;
    float ang = atan(q.y, q.x);
    float rn = clamp(d / max(r, 1e-4), 0.0, 1.0);

    col *= (1.0 - smoothstep(r * 1.05, r * 0.35, length(q + vec2(0.008, 0.010))) * 0.42);

    for (int ring = 0; ring < 3; ++ring) {
        float rf = float(ring);
        float scale = mix(1.0, 0.46, rf * 0.5);
        float rot = rf * 0.39;
        float petals = (ring == 0) ? 10.0 : 8.0;
        float petalShape = pow(abs(cos((ang + rot) * petals * 0.5)), 0.58);
        float pRad = r * scale * (0.42 + 0.62 * petalShape);
        float m = smoothstep(pRad + 0.002, pRad - 0.002, d);
        float shade = clamp(0.55 + 0.45 * (d / max(pRad, 1e-4)), 0.0, 1.0);
        vec3 tipC = mix(vec3(0.96, 0.72, 0.76), vec3(0.99, 0.95, 0.92), rf * 0.45);
        vec3 baseC = mix(vec3(0.76, 0.48, 0.54), vec3(0.98, 0.92, 0.86), rf * 0.45);
        col = mix(col, mix(baseC, tipC, shade), m);
    }
    float heart = smoothstep(r * 0.22, r * 0.08, d);
    col = mix(col, vec3(0.98, 0.76, 0.22), heart);
    col += vec3(1.0, 0.86, 0.48) * smoothstep(0.04, 0.0, abs(d - r * 0.16)) * 0.25 * (1.0 - rn);
}

vec3 acesToneMap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4), 0.0, 1.0);
}

void main() {
    vec2 uv = vUv;
    float aspect = max(uViewport.w, 0.4);
    float t = uViewport.z;
    float bass = uAudio.x;
    vec2 p = vec2((uv.x - 0.5) * aspect, uv.y - 0.5);
    vec2 mp = vec2((uMouse.x - 0.5) * aspect, uMouse.y - 0.5);
    float activeM = uMouse.w;
    float clickM = (activeM > 0.5) ? uMouse.z : 0.0;

    float eps = 0.008;
    float hC = waterHeight(p, t, mp, activeM, clickM);
    float hX = waterHeight(p + vec2(eps, 0.0), t, mp, activeM, clickM);
    float hY = waterHeight(p + vec2(0.0, eps), t, mp, activeM, clickM);
    vec3 wNorm = normalize(vec3((hC - hX) * 1.4, (hC - hY) * 1.4, 1.0));
    vec2 refr = wNorm.xy * 0.018;
    vec2 bedP = p + refr;

    float bedH = fbm2(bedP * 5.2) * 0.65 + noise(bedP * 14.0) * 0.35;
    float bedHx = fbm2((bedP + vec2(0.015, 0.0)) * 5.2);
    float bedHy = fbm2((bedP + vec2(0.0, 0.015)) * 5.2);
    vec3 bedN = normalize(vec3((bedH - bedHx) * 5.5, (bedH - bedHy) * 5.5, 1.0));
    vec3 sunDir = normalize(vec3(0.45, 0.38, 0.81));
    float bedLit = clamp(dot(bedN, sunDir), 0.0, 1.0) * 0.65 + 0.35;

    vec3 deepCol = vec3(0.014, 0.044, 0.052);
    vec3 shallowCol = vec3(0.055, 0.145, 0.148) * mix(0.65, 1.32, bedH);
    float poolLight = smoothstep(1.05, 0.0, length(p - vec2(0.10, 0.08)));
    vec3 col = mix(deepCol, shallowCol * bedLit, 0.42 + 0.52 * poolLight);

    float caust = causticPool(bedP, t);
    col += vec3(0.32, 0.62, 0.56) * caust * (0.26 + 0.42 * poolLight + bass * 0.18);

    float shaft = exp(-pow((p.x - p.y * 0.55 - 0.18) * 2.6, 2.0)) * smoothstep(-0.35, 0.48, p.y);
    col += vec3(0.36, 0.30, 0.16) * shaft * 0.16;

    // Fit swimming orbits smoothly for portrait phones and landscape tablets.
    float rxScale = (aspect < 1.0) ? max(aspect * 1.15, 0.55) : 1.0;
    vec2 attract = (activeM > 0.5) ? (mp * 0.25) : vec2(0.0);
    float a0 = t * 0.40;
    vec2 k0 = vec2(cos(a0) * 0.33 * rxScale, sin(a0 * 1.15) * 0.19) + attract;
    float h0 = atan(cos(a0 * 1.15) * 0.19 * 1.15, -sin(a0) * 0.33 * rxScale);
    float a1 = t * 0.33 + 2.35;
    vec2 k1 = vec2(cos(a1) * 0.43 * rxScale, sin(a1 * 0.90) * 0.24) + attract * 0.65;
    float h1 = atan(cos(a1 * 0.90) * 0.24 * 0.90, -sin(a1) * 0.43 * rxScale);
    float a2 = -t * 0.27 + 4.4;
    vec2 k2 = vec2(cos(a2) * 0.26 * rxScale, sin(a2 * 1.30) * 0.15) + attract * 0.45;
    float h2 = atan(cos(a2 * 1.30) * 0.15 * 1.30, -sin(a2) * 0.26 * rxScale);

    vec2 shOff = vec2(-0.024, -0.030);
    drawKoi(p - shOff, k0, h0, 1.12, t * 6.0, 0.0, caust, col, true);
    drawKoi(p - shOff, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, col, true);
    drawKoi(p - shOff, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, col, true);

    drawKoi(p, k0, h0, 1.12, t * 6.0, 0.0, caust, col, false);
    drawKoi(p, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, col, false);
    drawKoi(p, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, col, false);

    float spec = pow(clamp(dot(wNorm, normalize(sunDir + vec3(0.0, 0.0, 1.0))), 0.0, 1.0), 48.0);
    col += vec3(0.95, 0.88, 0.72) * spec * 0.55;

    float px = min(aspect * 0.52, 0.58);
    drawLilyPad(p, vec2(-px * 0.96, 0.22), 0.125, 0.55 + sin(t * 0.35) * 0.04, col);
    drawLilyPad(p, vec2(-px * 0.78, 0.31), 0.086, 2.15, col);
    drawLilyPad(p, vec2(px, -0.22), 0.132, -1.25 + sin(t * 0.32 + 1.0) * 0.04, col);
    drawLilyPad(p, vec2(px * 0.81, -0.32), 0.090, 0.92, col);
    drawLilyPad(p, vec2(-px * 1.05, -0.28), 0.098, -2.4, col);
    drawLotus(p, vec2(-px * 0.94, 0.22), 0.052, col);
    drawLotus(p, vec2(px * 0.98, -0.21), 0.046, col);

    col *= mix(0.58, 1.0, 1.0 - smoothstep(0.46, 1.04, length(vec2((uv.x - 0.5) * 1.1, (uv.y - 0.5) * 1.2))));
    col = acesToneMap(col * uTint.rgb);
    float grain = (hash21(uv * uViewport.xy + fract(t) * 100.0) - 0.5) / 255.0;
    fragColor = vec4(clamp(col + grain, 0.0, 1.0), 1.0);
}
