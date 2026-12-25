#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform vec4 uViewport;
uniform vec4 uTint;
uniform vec4 uAudio;
uniform vec4 uGeometry;
uniform vec4 uMouse;

uniform vec4 uHero;
uniform vec4 uHeroAnim;
uniform vec4 uCamera;
uniform vec4 uStats;
uniform vec4 uCursorState;
uniform vec4 uEnemies[16];
uniform vec4 uEnemyMeta[16];
uniform vec4 uSlashes[8];
uniform vec4 uSlashMeta[8];
uniform vec4 uSparks[12];

const float HORIZON_Y = 0.14;

float hash21(vec2 p) {
    vec3 p3 = fract(vec3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

float hash11(float p) {
    p = fract(p * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return fract(p);
}

float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = hash21(i);
    float b = hash21(i + vec2(1.0, 0.0));
    float c = hash21(i + vec2(0.0, 1.0));
    float d = hash21(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float fbm2(vec2 p) {
    float v = 0.58 * noise(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(1.7, 9.2);
    return v + 0.42 * noise(p);
}

float fbm3(vec2 p) {
    float v = 0.52 * noise(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(1.7, 9.2);
    v += 0.30 * noise(p);
    p = vec2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + vec2(4.3, 2.7);
    return v + 0.18 * noise(p);
}

float wrapAngle(float a) {
    return atan(sin(a), cos(a));
}

float sdSegment(vec2 p, vec2 a, vec2 b) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h);
}

float sdTaperedSeg(vec2 p, vec2 a, vec2 b, float ra, float rb) {
    vec2 pa = p - a;
    vec2 ba = b - a;
    float h = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-6), 0.0, 1.0);
    return length(pa - ba * h) - mix(ra, rb, h);
}

float sdBox(vec2 p, vec2 b) {
    vec2 d = abs(p) - b;
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
}

float sdQuad3(vec2 p, vec2 a, vec2 b, vec2 c, float ra, float rc) {
    vec2 p1 = 0.4444 * a + 0.4444 * b + 0.1111 * c;
    vec2 p2 = 0.1111 * a + 0.4444 * b + 0.4444 * c;
    float r1 = mix(ra, rc, 0.3333);
    float r2 = mix(ra, rc, 0.6667);
    float d = sdTaperedSeg(p, a, p1, ra, r1);
    d = min(d, sdTaperedSeg(p, p1, p2, r1, r2));
    return min(d, sdTaperedSeg(p, p2, c, r2, rc));
}

float sdTriangle(vec2 p, vec2 a, vec2 b, vec2 c) {
    vec2 e0 = b - a, e1 = c - b, e2 = a - c;
    vec2 v0 = p - a, v1 = p - b, v2 = p - c;
    vec2 pq0 = v0 - e0 * clamp(dot(v0, e0) / max(dot(e0, e0), 1e-6), 0.0, 1.0);
    vec2 pq1 = v1 - e1 * clamp(dot(v1, e1) / max(dot(e1, e1), 1e-6), 0.0, 1.0);
    vec2 pq2 = v2 - e2 * clamp(dot(v2, e2) / max(dot(e2, e2), 1e-6), 0.0, 1.0);
    float s = (e0.x * e2.y - e0.y * e2.x) >= 0.0 ? 1.0 : -1.0;
    vec2 d = min(
        min(
            vec2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
            vec2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))
        ),
        vec2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x))
    );
    return -sqrt(max(d.x, 0.0)) * sign(d.y);
}

float bambooStalk(vec2 p, float baseX, float lean, float thick) {
    float y = p.y - (HORIZON_Y - 0.02);
    if (y < 0.0 || y > 0.56) return 0.0;
    float u = y * 1.85;
    float cx = baseX + lean * u * u;
    if (abs(p.x - cx) > 0.095) return 0.0;
    float node = smoothstep(0.015, 0.0, abs(fract(u * 5.0) - 0.5)) * thick * 0.30;
    float d = abs(p.x - cx) - thick * mix(1.0, 0.72, u) - node;
    float mask = smoothstep(0.0016, -0.0005, d);
    float leafY = HORIZON_Y + 0.16;
    if (p.y > leafY) {
        float dir = (baseX < 0.0) ? 1.0 : -1.0;
        vec2 a = vec2(baseX + lean * 0.42, leafY + 0.09);
        vec2 b = vec2(baseX + lean * 0.72, leafY + 0.21);
        mask = max(mask, smoothstep(0.0012, -0.0004, sdQuad3(p, a, a + vec2(dir * 0.036, 0.020), a + vec2(dir * 0.072, 0.016), 0.0038, 0.0005)));
        mask = max(mask, smoothstep(0.0012, -0.0004, sdQuad3(p, b, b + vec2(dir * 0.030, -0.002), b + vec2(dir * 0.060, -0.014), 0.0034, 0.0005)));
    }
    return mask;
}

float templeGate(vec2 p, vec2 base, float s) {
    vec2 q = (p - base) / s;
    if (abs(q.x) > 1.48 || q.y < -0.04 || q.y > 1.30) return 0.0;
    float d = sdTaperedSeg(q, vec2(-0.66, 0.0), vec2(-0.60, 1.05), 0.068, 0.056);
    d = min(d, sdTaperedSeg(q, vec2(0.66, 0.0), vec2(0.60, 1.05), 0.068, 0.056));
    d = min(d, sdBox(q - vec2(0.0, 0.78), vec2(0.96, 0.040)));
    d = min(d, sdQuad3(q, vec2(-1.26, 1.12), vec2(0.0, 0.96), vec2(1.26, 1.12), 0.042, 0.042));
    d = min(d, sdQuad3(q, vec2(-1.34, 1.19), vec2(0.0, 1.03), vec2(1.34, 1.19), 0.028, 0.028));
    d = min(d, sdBox(q - vec2(0.0, 0.89), vec2(0.075, 0.10)));
    return smoothstep(0.015, -0.005, d);
}

float shrineRail(vec2 p) {
    float y = p.y - HORIZON_Y;
    if (y < -0.004 || y > 0.040 || abs(p.x) < 0.24) return 0.0;
    float railTop = smoothstep(0.0025, 0.0, abs(y - 0.032));
    float railMid = smoothstep(0.0018, 0.0, abs(y - 0.016)) * 0.75;
    float post = smoothstep(0.0065, 0.0035, abs(fract(p.x * 4.5 + 0.5) - 0.5) / 4.5) * step(y, 0.037);
    return clamp(max(max(railTop, railMid), post), 0.0, 1.0);
}

float rainStreak(vec2 p, float t, float cols, float rows, float speed, float density, float seed) {
    vec2 q = vec2(p.x + p.y * 0.22, p.y);
    float colF = q.x * cols + seed;
    float colId = floor(colF);
    float cRnd = hash11(colId * 23.17 + seed * 5.3);
    float xDist = abs(fract(colF) - 0.5 - (cRnd - 0.5) * 0.62) / cols;
    if (xDist > 0.0012) return 0.0;
    float yF = q.y * rows + t * speed * (0.85 + 0.35 * cRnd) + cRnd * 19.0;
    float rRnd = hash21(vec2(colId, floor(yF)));
    if (rRnd < 1.0 - density) return 0.0;
    float rowV = fract(yF);
    float dropStart = 0.20 + 0.28 * hash11(rRnd * 41.7);
    float vNorm = (rowV - dropStart) / (0.14 + 0.18 * hash11(rRnd * 17.9));
    if (vNorm < 0.0 || vNorm > 1.0) return 0.0;
    return smoothstep(0.0, 0.22, vNorm) * smoothstep(1.0, 0.72, vNorm) * smoothstep(0.0011, 0.00025, xDist) * mix(0.45, 1.0, 1.0 - vNorm);
}

float driftingPetal(vec2 p, float t, float scale, float speed, float seed) {
    vec2 q = p * scale + vec2(t * speed * 1.15, t * speed * 0.34);
    vec2 cell = floor(q);
    float r = hash21(cell + seed);
    if (r < 0.895) return 0.0;
    float ph = r * 37.0 + t * (2.2 + r * 2.0);
    vec2 lp = (fract(q) - 0.5) - vec2(sin(ph * 0.85) * 0.22, cos(ph * 1.1) * 0.16);
    float ca = cos(ph * 1.3), sa = sin(ph * 1.3);
    vec2 rp = vec2(ca * lp.x - sa * lp.y, sa * lp.x + ca * lp.y);
    return smoothstep(0.03, -0.015, abs(rp.x) * 2.0 + abs(rp.y) * 5.8 - 0.13);
}

vec3 renderSky(vec2 p, float t, float lightning, float frenzy, float bass) {
    float skyH = clamp((p.y - HORIZON_Y) / (0.52 - HORIZON_Y), 0.0, 1.0);
    vec3 col = mix(
        mix(vec3(0.115, 0.135, 0.168), vec3(0.140, 0.122, 0.134), frenzy * 0.32),
        vec3(0.044, 0.058, 0.082),
        smoothstep(0.0, 0.52, skyH)
    );
    col = mix(col, vec3(0.016, 0.022, 0.036), smoothstep(0.45, 1.0, skyH));

    vec2 moonPos = vec2(0.0, 0.255);
    float moonR = 0.205 + bass * 0.004;
    vec2 mp = p - moonPos;
    float md = length(mp);
    col += vec3(0.58, 0.65, 0.76) * (exp(-md * 4.8) * 0.25 + exp(-md * 2.2) * 0.08);

    if (md < moonR + 0.008) {
        float moonMask = smoothstep(moonR + 0.0026, moonR - 0.0026, md);
        vec2 muv = mp / moonR;
        float shade = smoothstep(0.28, 0.80, fbm3(muv * 2.6 + vec2(1.2, -0.8)));
        float limb = sqrt(clamp(1.0 - dot(muv, muv) * 0.76, 0.0, 1.0));
        vec3 moonCol = mix(vec3(0.48, 0.50, 0.55), vec3(0.95, 0.92, 0.86), shade) * mix(0.76, 1.05, limb);
        col = mix(col, moonCol, moonMask);
    }

    float cloudDensity = smoothstep(0.47, 0.82, fbm3(vec2(p.x * 1.9 + t * 0.016, p.y * 5.6 + 0.8)));
    float backLit = exp(-md * 3.8) * (1.0 - cloudDensity * 0.7);
    vec3 cloudCol = vec3(0.032, 0.042, 0.062) + vec3(0.36, 0.40, 0.48) * backLit * 0.62 + vec3(0.40, 0.48, 0.64) * lightning * 0.35;
    col = mix(col, cloudCol, cloudDensity * 0.64 * smoothstep(HORIZON_Y - 0.02, 0.40, p.y));
    col += vec3(0.28, 0.34, 0.46) * lightning * 0.38;

    float valley = pow(abs(p.x) * 1.15, 1.8) * 0.055;
    float mFar = HORIZON_Y + 0.038 + valley + 0.056 * fbm2(vec2(p.x * 1.7 + 0.9, 0.4));
    col = mix(col, vec3(0.054, 0.068, 0.092), smoothstep(mFar + 0.0025, mFar - 0.0025, p.y) * 0.88);
    float mMid = HORIZON_Y + 0.014 + valley * 0.45 + 0.034 * fbm2(vec2(p.x * 2.6 + 3.8, 1.3));
    col = mix(col, vec3(0.028, 0.037, 0.052), smoothstep(mMid + 0.002, mMid - 0.002, p.y) * 0.95);

    float torii = templeGate(p, vec2(-0.52, HORIZON_Y - 0.002), 0.145);
    col = mix(col, vec3(0.015, 0.019, 0.029), torii * 0.96);

    if (abs(p.x) > 0.56) {
        float sway = sin(t * 1.4) * 0.010;
        float b = 0.0;
        if (p.x < 0.0) {
            b = max(bambooStalk(p, -0.84, 0.05 + sway, 0.009),
                    max(bambooStalk(p, -0.77, 0.08 + sway * 0.8, 0.0075),
                        bambooStalk(p, -0.70, 0.06 + sway * 1.1, 0.0055)));
        } else {
            b = max(bambooStalk(p, 0.84, -0.05 + sway, 0.0095),
                    max(bambooStalk(p, 0.76, -0.08 + sway * 0.9, 0.0075),
                        bambooStalk(p, 0.69, -0.06 + sway * 1.1, 0.0055)));
        }
        col = mix(col, vec3(0.013, 0.017, 0.026), b * 0.95);
    }

    float rail = shrineRail(p);
    col = mix(col, vec3(0.018, 0.022, 0.032), rail * 0.85);

    if (p.x > -0.62 && p.x < -0.24 && p.y < HORIZON_Y + 0.26) {
        vec2 lanTop = vec2(-0.43, HORIZON_Y + 0.115);
        vec2 lanPos = lanTop + vec2(sin(t * 1.5) * 0.005, -0.022);
        float cord = smoothstep(0.0014, 0.0004, sdSegment(p, lanTop, lanPos + vec2(0.0, 0.011)));
        float lanMask = smoothstep(0.0018, -0.0008, sdBox(p - lanPos, vec2(0.0085, 0.013)));
        col = mix(col, vec3(0.015, 0.016, 0.022), cord);
        col += vec3(1.0, 0.50, 0.20) * exp(-length(p - lanPos) * 28.0) * 0.26;
        col = mix(col, vec3(0.95, 0.62, 0.32), lanMask);
    }

    float mistBand = exp(-max(p.y - HORIZON_Y, 0.0) * 14.0) * (0.48 + 0.52 * fbm2(vec2(p.x * 2.1 + t * 0.03, p.y * 7.5)));
    col = mix(col, vec3(0.098, 0.118, 0.152), mistBand * 0.56);
    return col;
}

vec3 renderFloor(vec2 p, float t, float lightning, float frenzy) {
    float depth = max(HORIZON_Y - p.y, 0.005);
    float z = 0.22 / depth;
    vec2 fp = vec2(p.x * z * 0.68, z * 0.48);

    float grain = fbm2(fp * 1.9);
    vec3 stone = vec3(0.046, 0.055, 0.072) * mix(0.76, 1.24, grain);

    float rowId = floor(fp.y * 0.80);
    float rowShift = hash11(rowId * 7.3) * 0.62;
    float seam = smoothstep(0.474, 0.495, max(abs(fract(fp.x * 0.56 + rowShift) - 0.5), abs(fract(fp.y * 0.80) - 0.5)));
    stone *= (1.0 - seam * smoothstep(0.0, 0.14, depth) * 0.48);

    float puddle = smoothstep(0.35, 0.70, fbm2(fp * 0.45 + vec2(2.3, -1.6)));
    float shimmer = smoothstep(0.38, 0.90, noise(vec2(fp.x * 2.6, fp.y * 5.8 + t * 0.15)));
    float moonRefl = exp(-pow(p.x * 2.6, 2.0)) * smoothstep(0.0, 0.15, depth) * exp(-depth * 1.45);
    stone += vec3(0.56, 0.60, 0.70) * moonRefl * (0.18 + puddle * 0.34 * shimmer);

    if (p.x < -0.18 && depth < 0.36) {
        float lanReflX = exp(-pow((p.x + 0.43) * 9.5, 2.0)) * exp(-depth * 4.5);
        stone += vec3(0.88, 0.44, 0.18) * lanReflX * puddle * 0.20 * shimmer;
    }

    vec2 ripUv = fp * 1.45;
    float ripSeed = hash21(floor(ripUv));
    if (ripSeed > 0.58 && puddle > 0.15) {
        float ripT = fract(t * 0.95 + ripSeed * 7.1);
        float ripRing = exp(-pow(abs(length(fract(ripUv) - 0.5) - ripT * 0.40) * 36.0, 2.0)) * (1.0 - ripT);
        stone += vec3(0.38, 0.44, 0.56) * ripRing * puddle * 0.36 * smoothstep(0.02, 0.16, depth);
    }

    float mist = exp(-depth * 9.5);
    vec3 fogCol = vec3(0.098, 0.118, 0.152) + vec3(0.24, 0.30, 0.42) * lightning * 0.42;
    stone = mix(stone, fogCol, mist * 0.78);

    stone += vec3(0.22, 0.27, 0.38) * lightning * (0.16 + puddle * 0.22);
    float outer = smoothstep(0.50, 1.12, abs(p.x) * 0.68 + max(-p.y - 0.24, 0.0));
    stone *= mix(1.0, 0.68, outer);
    stone += vec3(0.032, 0.006, 0.009) * frenzy * smoothstep(0.45, 0.0, length(p - uHero.xy));
    return stone;
}

vec3 evalSlash(vec2 p, vec4 s, vec4 sm, inout float floorGlow) {
    float age = s.w;
    if (age >= 1.0) return vec3(0.0);
    vec2 q = p - s.xy;
    float r = length(q);
    float radius = sm.y * 1.15;
    float halfSpan = sm.x;

    if (p.y < HORIZON_Y && sm.w < 1.5) {
        float poolD = length(vec2(p.x - s.xy.x, (p.y - (s.xy.y - 0.11)) * 2.8));
        floorGlow += exp(-poolD * 4.8) * (1.0 - age) * sm.z * 0.22;
    }

    if (r > radius + 0.10 || r < max(radius - 0.15, 0.0)) return vec3(0.0);
    float ang = atan(q.y, q.x);
    float diff = wrapAngle(ang - s.z);
    if (abs(diff) > halfSpan) return vec3(0.0);

    float prog = clamp(age, 0.0, 1.0);
    float fade = pow(1.0 - prog, 1.42);
    float normSpan = abs(diff) / max(halfSpan, 0.01);
    float taper = pow(clamp(1.0 - normSpan, 0.0, 1.0), 0.78);
    float sweepR = radius * mix(0.93, 1.05, prog);
    float width = mix(0.032, 0.004, prog) * (0.14 + 0.86 * taper);

    float brush = noise(vec2(diff * 20.0, r * 44.0 - prog * 5.0));
    float distEdge = r - sweepR;
    float outerSolid = smoothstep(width * 0.34, -width * 0.04, distEdge)
                     * smoothstep(-width * 0.88, -width * 0.12, distEdge);
    float innerWhisp = smoothstep(-width * 0.28, -width * 0.68, distEdge)
                     * smoothstep(-width * 1.70, -width * 0.58, distEdge)
                     * smoothstep(0.35, 0.78, brush);
    float body = clamp(outerSolid + innerWhisp * 0.65, 0.0, 1.0) * taper;
    float leading = exp(-pow(abs(distEdge - width * 0.20) / 0.0020, 2.0)) * taper;
    float echoLine = exp(-pow(abs(distEdge + width * 1.15) / 0.0014, 2.0)) * taper * 0.42;

    vec3 trailCol = (sm.w > 1.5) ? vec3(0.72, 0.80, 0.92) : (sm.w > 0.5) ? vec3(0.96, 0.11, 0.14) : vec3(0.84, 0.08, 0.12);
    vec3 coreCol = vec3(1.20, 1.16, 1.10);
    return (trailCol * body * 0.95 + coreCol * (leading * 1.18 + echoLine)) * (sm.z * fade * 0.88);
}

vec3 evalSpark(vec2 p, vec4 sp) {
    float age = sp.w;
    if (age >= 1.0) return vec3(0.0);
    vec2 q = p - sp.xy;
    if (dot(q, q) > 0.08) return vec3(0.0);
    float fade = 1.0 - age;
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 6; ++i) {
        float fi = float(i);
        float a = sp.z + (fi - 2.5) * 0.38 + (hash11(fi * 17.1 + sp.x * 11.3) - 0.5) * 0.35;
        float speed = 0.28 + 0.32 * hash11(fi * 29.7 + sp.y * 9.1);
        vec2 dir = vec2(cos(a), sin(a));
        vec2 head = dir * (age * speed) + vec2(0.0, -0.35 * age * age);
        vec2 tail = dir * max(age * speed - 0.032 * fade, 0.0) + vec2(0.0, -0.30 * age * age);
        float d = sdSegment(q, tail, head);
        sum += mix(vec3(0.95, 0.16, 0.12), vec3(1.22, 1.00, 0.72), fade * 0.85) * (smoothstep(0.0016, 0.0003, d) * fade);
    }
    return sum;
}

void drawEnemy(vec2 p, vec4 e, vec4 meta, float lightning, inout vec3 col) {
    float kind = e.z;
    if (kind < 0.5) return;
    float sc = max(meta.z, 0.6) * 1.38;
    vec2 rel = p - e.xy;
    float bound = (kind > 2.5) ? 0.24 * sc : 0.16 * sc;
    if (abs(rel.x) > bound || abs(rel.y) > bound) return;

    float faceX = (meta.x >= 0.0) ? 1.0 : -1.0;
    float phase = e.w;
    float deathT = (kind > 2.5) ? clamp(e.w, 0.0, 1.0) : 0.0;
    float alpha = (kind > 2.5) ? (1.0 - smoothstep(0.36, 1.0, deathT)) : 1.0;
    if (alpha <= 0.005) return;

    if (kind < 2.5) {
        vec2 sp = vec2(rel.x, (rel.y + 0.056 * sc) * 4.4);
        col *= (1.0 - exp(-dot(sp, sp) / (0.0014 * sc * sc)) * 0.56);
    }

    vec2 sliceDir = normalize(meta.xy + vec2(1e-4, 0.0));
    vec2 sliceNorm = vec2(-sliceDir.y, sliceDir.x);
    float side = dot(rel, sliceNorm);
    vec2 q = rel;
    float cutLine = 0.0;
    float inkSpray = 0.0;
    if (kind > 2.5) {
        float sep = (0.010 + deathT * 0.058) * sc;
        q -= sliceNorm * ((side >= 0.0) ? sep : -sep);
        q.y += ((side >= 0.0) ? -deathT * 0.022 : deathT * 0.026) * sc;
        cutLine = smoothstep(0.0020 * sc, 0.0004 * sc, abs(side))
                * (1.0 - smoothstep(0.18, 0.72, deathT))
                * smoothstep(0.064 * sc, 0.012 * sc, abs(dot(rel, sliceDir)));
        float sprayCoord = dot(rel, sliceDir) - deathT * 0.095 * sc;
        inkSpray = smoothstep(0.022 * sc, 0.0, abs(side))
                 * smoothstep(0.0, 0.09 * sc, dot(rel, sliceDir))
                 * exp(-abs(sprayCoord) * 18.0 / sc)
                 * step(0.42, noise(rel * 55.0 / sc))
                 * (1.0 - deathT);
    }

    q = vec2(q.x * faceX, q.y) / sc;
    bool isBrute = (kind > 1.5 && kind < 2.5);
    float stride = (kind < 2.5) ? sin(phase) : 0.45;
    float lean = isBrute ? 0.015 : 0.028;
    float topY = isBrute ? 0.036 : 0.028;
    float tk = isBrute ? 0.0110 : 0.0062;

    vec2 hip = vec2(0.0, -0.012);
    vec2 neck = vec2(lean, topY);
    vec2 head = vec2(lean + 0.004, topY + (isBrute ? 0.019 : 0.015));
    vec2 fA = vec2(0.030 * stride, -0.056);
    vec2 fB = vec2(-0.030 * stride, -0.056);
    vec2 kA = mix(hip, fA, 0.50) + vec2(0.012, 0.007 * max(stride, 0.0));
    vec2 kB = mix(hip, fB, 0.50) + vec2(0.011, 0.007 * max(-stride, 0.0));
    vec2 handF = neck + vec2(0.027, -0.010 - 0.005 * stride);
    vec2 handB = neck + vec2(-0.022, -0.016 + 0.005 * stride);

    float dHead = length(q - head) - (isBrute ? 0.0135 : 0.0105);
    float dTorso = sdTaperedSeg(q, hip, neck, tk * 0.82, tk * 1.12);
    float d = min(dHead, dTorso);
    d = min(d, sdTaperedSeg(q, hip, kA, tk * 0.68, tk * 0.48));
    d = min(d, sdTaperedSeg(q, kA, fA, tk * 0.48, tk * 0.36));
    d = min(d, sdTaperedSeg(q, hip, kB, tk * 0.68, tk * 0.48));
    d = min(d, sdTaperedSeg(q, kB, fB, tk * 0.48, tk * 0.36));
    d = min(d, sdTaperedSeg(q, neck, handF, tk * 0.55, tk * 0.36));
    d = min(d, sdTaperedSeg(q, neck, handB, tk * 0.48, tk * 0.32));

    if (isBrute) {
        d = min(d, sdQuad3(q, head + vec2(-0.006, 0.010), head + vec2(-0.021, 0.024), head + vec2(-0.014, 0.038), 0.0032, 0.0007));
        d = min(d, sdQuad3(q, head + vec2(0.006, 0.010), head + vec2(0.023, 0.022), head + vec2(0.017, 0.036), 0.0032, 0.0007));
        d = min(d, sdTriangle(q, neck + vec2(-0.024, -0.002), neck + vec2(0.024, 0.002), neck + vec2(0.0, 0.013)) - 0.002);
        d = min(d, sdTriangle(q, hip + vec2(-0.020, -0.023), hip + vec2(0.012, -0.018), hip + vec2(0.0, 0.006)) - 0.001);
    } else if (kind < 1.5) {
        vec2 b0 = head + vec2(-0.008, 0.002);
        d = min(d, sdQuad3(q, b0, b0 + vec2(-0.024, -0.002 + 0.004 * sin(phase * 1.4)), b0 + vec2(-0.042, -0.006 + 0.008 * sin(phase * 1.4 - 1.2)), 0.0022, 0.0006));
    }

    float bodyMask = smoothstep(0.0012, -0.0005, d) * alpha;
    float headRim = smoothstep(0.0018, 0.0, abs(dHead)) * smoothstep(0.001, 0.009, q.y - head.y) * alpha;
    float shoulderRim = smoothstep(0.0016, 0.0, abs(dTorso)) * smoothstep(0.010, 0.028, q.y - hip.y) * smoothstep(-0.002, 0.008, (q.x - neck.x) * -sign(e.x + 1e-4) * faceX) * alpha;

    vec2 wTip = handF + (isBrute ? vec2(0.068, -0.020) : vec2(0.052, 0.016));
    vec2 wMid = mix(handF, wTip, 0.52) + vec2(-0.003, 0.006);
    float bladeMask = smoothstep(0.0010, -0.0003, sdQuad3(q, handF, wMid, wTip, isBrute ? 0.0018 : 0.0012, 0.0003)) * alpha;
    float eye = smoothstep(0.0022, 0.0006, length(q - (head + vec2(0.005, 0.0015)))) * alpha;

    float telegraph = clamp(meta.w, 0.0, 1.0);
    vec3 rimCol = mix(vec3(0.68, 0.74, 0.84), vec3(1.0, 1.0, 1.08), lightning * 0.65);
    col = mix(col, vec3(0.008, 0.010, 0.016), bodyMask);
    col += rimCol * clamp(headRim + shoulderRim * 0.75, 0.0, 1.0) * 0.82;
    col = mix(col, mix(vec3(0.55, 0.60, 0.70), vec3(1.10, 0.88, 0.62), telegraph * 0.85), bladeMask);
    col += (isBrute ? vec3(1.15, 0.45, 0.16) : vec3(0.95, 0.18, 0.22)) * eye;
    col += vec3(1.20, 1.05, 0.96) * cutLine * 1.15;
    col = mix(col, vec3(0.62, 0.05, 0.08), inkSpray * 0.88);
}

void drawHero(vec2 p, float t, float lightning, inout vec3 col) {
    float sc = 1.58;
    vec2 rel = p - uHero.xy;
    float facing = uHero.z;
    float dash = clamp(uHero.w, 0.0, 1.0);
    float swing = clamp(uHeroAnim.x, 0.0, 1.0);
    float bladeAng = uHeroAnim.y;
    float frenzy = clamp(uHeroAnim.z, 0.0, 1.0);

    vec2 sp = vec2(rel.x, (rel.y + 0.062 * sc) * 3.8);
    col *= (1.0 - exp(-dot(sp, sp) / (0.0022 * sc * sc)) * 0.65);
    if (abs(rel.x) > 0.36 || abs(rel.y) > 0.36) return;

    float faceX = (cos(facing) >= 0.0) ? 1.0 : -1.0;
    vec2 q = vec2(rel.x * faceX, rel.y) / sc;

    float breath = sin(t * 2.8) * 0.0022;
    float lean = mix(0.010, 0.044, dash);
    float crouch = mix(0.004, 0.014, dash);
    vec2 hip = vec2(-0.006 * dash, -0.013 - crouch + breath);
    vec2 neck = vec2(lean, 0.032 - crouch + breath);
    vec2 head = vec2(lean + 0.005, 0.050 - crouch + breath);
    vec2 fF = vec2(mix(0.028, 0.052, dash), -0.062);
    vec2 fB = vec2(mix(-0.028, -0.058, dash), -0.062);
    vec2 kF = mix(hip, fF, 0.50) + vec2(0.016, 0.006);
    vec2 kB = mix(hip, fB, 0.50) + vec2(-0.008, 0.007);

    vec2 collar = neck + vec2(0.0, 0.003);
    float dCollar = sdSegment(q, collar + vec2(-0.011, 0.001), collar + vec2(0.011, -0.001)) - 0.0042;
    float sLen = mix(0.074, 0.130, frenzy * 0.6 + dash * 0.4);
    float wSpd = mix(5.5, 13.5, frenzy);
    float dScarf = min(
        dCollar,
        min(sdQuad3(q, collar + vec2(-0.005, 0.001), collar + vec2(-sLen * 0.45, -0.002 + sin(t * wSpd) * 0.010), collar + vec2(-sLen, -0.012 + sin(t * wSpd - 1.8) * 0.018), 0.0044, 0.0010),
            sdQuad3(q, collar + vec2(-0.006, -0.002), collar + vec2(-sLen * 0.36, -0.010 + sin(t * wSpd - 0.7) * 0.008), collar + vec2(-sLen * 0.76, -0.022 + sin(t * wSpd - 2.3) * 0.014), 0.0034, 0.0008))
    );
    vec3 scarfCol = vec3(0.78, 0.06, 0.095) * (0.92 + 0.28 * lightning);
    col = mix(col, scarfCol, smoothstep(0.0012, -0.0004, dScarf));

    vec2 bDir = vec2(cos(bladeAng), sin(bladeAng));
    vec2 bNorm = vec2(-bDir.y, bDir.x);
    vec2 gripW = uHero.xy + vec2(faceX * (neck.x + 0.020), neck.y - 0.011) * sc;
    vec2 pommelW = gripW - bDir * (0.030 * sc);
    vec2 tipW = gripW + bDir * ((0.126 + frenzy * 0.012) * sc);
    vec2 midW = mix(gripW, tipW, 0.56) + bNorm * (0.008 * sc);
    float dBlade = sdQuad3(p, gripW, midW, tipW, 0.0020 * sc, 0.0004 * sc);
    float dHilt = sdSegment(p, pommelW, gripW) - 0.0020 * sc;
    float dGuard = sdSegment(p, gripW - bNorm * 0.0080 * sc, gripW + bNorm * 0.0080 * sc) - 0.0014 * sc;

    vec2 handT = vec2((gripW.x - uHero.x) * faceX, gripW.y - uHero.y) / sc;
    vec2 elbowF = mix(neck, handT, 0.52) + vec2(0.005, -0.010);

    float d = length(q - head) - 0.0118;
    d = min(d, sdTaperedSeg(q, hip, neck, 0.0076, 0.0102));
    d = min(d, sdTriangle(q, hip + vec2(-0.030 - dash * 0.012, -0.024), hip + vec2(0.012, -0.016), hip + vec2(0.004, 0.010)) - 0.0012);
    float cloakWave = sin(t * 7.0) * 0.004;
    d = min(d, sdTriangle(q, neck + vec2(-0.004, 0.001), neck + vec2(-0.034 - dash * 0.016, -0.028 + cloakWave), neck + vec2(-0.010, -0.036)));
    d = min(d, sdTaperedSeg(q, hip, kF, 0.0066, 0.0048));
    d = min(d, sdTaperedSeg(q, kF, fF, 0.0048, 0.0034));
    d = min(d, sdTaperedSeg(q, hip, kB, 0.0066, 0.0048));
    d = min(d, sdTaperedSeg(q, kB, fB, 0.0048, 0.0034));
    d = min(d, sdTaperedSeg(q, neck, elbowF, 0.0052, 0.0040));
    d = min(d, sdTaperedSeg(q, elbowF, handT, 0.0040, 0.0032));

    float hatW = 0.052;
    float hatBaseY = head.y + 0.0025;
    float hatApexY = head.y + 0.024;
    float dxH = abs(q.x - (head.x + 0.001));
    float hatProfile = hatBaseY + (hatApexY - hatBaseY) * pow(clamp(1.0 - dxH / hatW, 0.0, 1.0), 1.35);
    float dHat = 1e4;
    if (dxH <= hatW + 0.004 && q.y >= hatBaseY - 0.004 && q.y <= hatApexY + 0.004) {
        dHat = max(q.y - hatProfile, (hatBaseY - 0.0005) - q.y);
    }
    dHat = min(dHat, sdQuad3(q, vec2(head.x - hatW, hatBaseY), vec2(head.x + 0.001, hatApexY + 0.0015), vec2(head.x + hatW, hatBaseY), 0.0012, 0.0012));

    float bodyMask = smoothstep(0.0011, -0.0004, min(d, dHat));
    float hatRim = smoothstep(0.0018, 0.0, abs(q.y - hatProfile)) * step(dxH, hatW * 0.96);
    float shoulderRim = smoothstep(0.0015, 0.0, abs(d)) * smoothstep(0.015, 0.032, q.y - hip.y) * step(q.y, hatBaseY);
    vec3 rimCol = mix(vec3(0.84, 0.88, 0.94), vec3(1.12, 1.08, 1.05), lightning * 0.65);

    col = mix(col, vec3(0.007, 0.009, 0.014), bodyMask);
    col = mix(col, scarfCol * 1.08, smoothstep(0.0010, -0.0003, dCollar));
    col += rimCol * clamp(hatRim * 1.05 + shoulderRim * 0.55, 0.0, 1.0);

    col = mix(col, vec3(0.10, 0.08, 0.09), smoothstep(0.0011 * sc, -0.0003 * sc, min(dHilt, dGuard)));
    col = mix(col, mix(vec3(0.78, 0.84, 0.92), vec3(1.20, 1.17, 1.12), max(frenzy, swing)), smoothstep(0.0010 * sc, -0.0003 * sc, dBlade));

    col += mix(vec3(0.95, 0.16, 0.20), vec3(1.15, 0.94, 0.72), frenzy * 0.45)
         * smoothstep(0.0022, 0.0006, length(q - (head + vec2(0.0058, -0.0018))))
         * (0.60 + 0.40 * frenzy);
}

vec3 acesToneMap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4), 0.0, 1.0);
}

void main() {
    vec2 uv = vUv;
    float aspect = max(uViewport.w, 0.4);
    float t = uViewport.z;
    float frenzy = clamp(uHeroAnim.z, 0.0, 1.0);
    float shockwave = clamp(uCamera.z, 0.0, 1.0);
    float lightning = clamp(uCamera.w, 0.0, 1.0);
    float impactFlash = clamp(uHeroAnim.w, 0.0, 1.0);

    vec2 p = vec2((uv.x - 0.5) * aspect, uv.y - 0.5) - uCamera.xy;
    if (shockwave > 0.02) {
        vec2 dH = p - uHero.xy;
        float dist = length(dH) + 1e-4;
        float wave = exp(-pow((dist - ((1.0 - shockwave) * 0.74 + 0.09)) * 28.0, 2.0)) * shockwave;
        p -= (dH / dist) * wave * 0.012;
    }

    vec3 col = (p.y >= HORIZON_Y)
        ? renderSky(p, t, lightning, frenzy, uAudio.x)
        : renderFloor(p, t, lightning, frenzy);

    float rainFar = rainStreak(p, t, 88.0, 7.5, 5.2, 0.30, 1.9);
    col += vec3(0.48, 0.54, 0.64) * rainFar * 0.18;
    col = mix(col, vec3(0.44, 0.05, 0.07), driftingPetal(p, t, 7.2, 0.32, 4.1) * 0.75);

    for (int i = 0; i < 16; ++i) {
        drawEnemy(p, uEnemies[i], uEnemyMeta[i], lightning, col);
    }

    drawHero(p, t, lightning, col);

    vec3 slashSum = vec3(0.0);
    float floorGlow = 0.0;
    for (int j = 0; j < 8; ++j) {
        slashSum += evalSlash(p, uSlashes[j], uSlashMeta[j], floorGlow);
    }
    col += slashSum + vec3(0.75, 0.08, 0.11) * clamp(floorGlow, 0.0, 1.0);

    vec3 sparkSum = vec3(0.0);
    for (int k = 0; k < 12; ++k) {
        sparkSum += evalSpark(p, uSparks[k]);
    }
    col += sparkSum;

    float rainNear = rainStreak(p, t, 54.0, 4.2, 7.8, 0.26, 7.4);
    col += mix(vec3(0.62, 0.68, 0.80), vec3(0.95, 0.98, 1.05), lightning) * rainNear * 0.34;
    col = mix(col, vec3(0.66, 0.07, 0.09), driftingPetal(p, t, 4.4, 0.58 + frenzy * 0.42, 11.7) * 0.86);

    if (uMouse.w > 0.5 && uCursorState.z > 0.05) {
        col += vec3(0.95, 0.92, 0.88) * smoothstep(0.015, 0.0, length(p - uCursorState.xy)) * uCursorState.z * 0.38;
    }

    col = mix(col, vec3(0.92, 0.90, 0.86), impactFlash * 0.14);
    col *= mix(0.60, 1.0, 1.0 - smoothstep(0.44, 0.99, length(vec2((uv.x - 0.5) * 1.12, (uv.y - 0.5) * 1.24))));
    col = acesToneMap(col * uTint.rgb);
    float grain = (hash21(uv * uViewport.xy + fract(t) * 100.0) - 0.5) / 255.0;
    fragColor = vec4(clamp(col + grain, 0.0, 1.0), 1.0);
}
