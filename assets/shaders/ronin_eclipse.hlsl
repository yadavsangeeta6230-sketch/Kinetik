// Kinetik Wall v2.0 interactive HLSL shader: ronin_eclipse.hlsl
// Crimson Solar Eclipse — Flagship Sibling of Ronin Storm.
// Built from scratch for silky 60 FPS @ 1080p on Intel UHD Graphics 730:
// - Towering Crimson Blood-Moon Eclipse w/ shimmering amber solar corona
// - Distant multi-tiered Japanese Pagoda & misty volcanic ridge silhouettes
// - Floating warm sky lanterns drifting gently across the valley mist
// - Dual-tone gold-amber & crimson calligraphic katana slash ribbons
// - 4 sculpted athletic silhouettes: Ronin Hero (windswept haori, twin scarf,
//   kasa hat, obi sash), Shinobi Runner (twin tanto), Oni Brute (kabuto horns,
//   studded kanabo), and Ashigaru Spearman (jingasa, tasseled yari)
// - Dynamic storm ember wind, rain-slick basalt reflections & NaN-free sqr() math.
// Contract: M7Uniforms (b0) + M7Arena (b1), fs_main entry (ps_5_0 FXC & ps_6_0 DXC SPIR-V).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // xy = canvas scale, z = quality (0.5/1.0/1.5)
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

cbuffer M7Arena : register(b1) {
    float4 hero;
    float4 hero_anim;
    float4 camera;
    float4 stats;
    float4 cursor_state;
    float4 enemies[16];
    float4 enemy_meta[16];
    float4 slashes[8];
    float4 slash_meta[8];
    float4 sparks[12];
};

struct Varyings {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

static const float HORIZON_Y = 0.135;

float sqr(float x) { return x * x; }

float hash21(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}

float hash11(float p) {
    p = frac(p * 0.1031);
    p *= p + 33.33;
    p *= p + p;
    return frac(p);
}

float noise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(
        lerp(hash21(i), hash21(i + float2(1.0, 0.0)), u.x),
        lerp(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), u.x),
        u.y
    );
}

float fbm2(float2 p) {
    float v = 0.58 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(1.7, 9.2);
    return v + 0.42 * noise(p);
}

float fbm3(float2 p) {
    float v = 0.52 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(1.7, 9.2);
    v += 0.30 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(4.3, 2.7);
    return v + 0.18 * noise(p);
}

float wrapAngle(float a) { return atan2(sin(a), cos(a)); }

float sdSegment(float2 p, float2 a, float2 b) {
    float2 pa = p - a;
    float2 ba = b - a;
    float h = saturate(dot(pa, ba) / max(dot(ba, ba), 1e-6));
    return length(pa - ba * h);
}

float sdTaperedSeg(float2 p, float2 a, float2 b, float ra, float rb) {
    float2 pa = p - a;
    float2 ba = b - a;
    float h = saturate(dot(pa, ba) / max(dot(ba, ba), 1e-6));
    return length(pa - ba * h) - lerp(ra, rb, h);
}

float sdBox(float2 p, float2 b) {
    float2 d = abs(p) - b;
    return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0);
}

float sdQuad3(float2 p, float2 a, float2 b, float2 c, float ra, float rc) {
    float2 p1 = 0.4444 * a + 0.4444 * b + 0.1111 * c;
    float2 p2 = 0.1111 * a + 0.4444 * b + 0.4444 * c;
    float r1 = lerp(ra, rc, 0.3333);
    float r2 = lerp(ra, rc, 0.6667);
    float d = sdTaperedSeg(p, a, p1, ra, r1);
    d = min(d, sdTaperedSeg(p, p1, p2, r1, r2));
    return min(d, sdTaperedSeg(p, p2, c, r2, rc));
}

float sdTriangle(float2 p, float2 a, float2 b, float2 c) {
    float2 e0 = b - a, e1 = c - b, e2 = a - c;
    float2 v0 = p - a, v1 = p - b, v2 = p - c;
    float2 pq0 = v0 - e0 * saturate(dot(v0, e0) / max(dot(e0, e0), 1e-6));
    float2 pq1 = v1 - e1 * saturate(dot(v1, e1) / max(dot(e1, e1), 1e-6));
    float2 pq2 = v2 - e2 * saturate(dot(v2, e2) / max(dot(e2, e2), 1e-6));
    float s = (e0.x * e2.y - e0.y * e2.x) >= 0.0 ? 1.0 : -1.0;
    float2 d = min(
        min(
            float2(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x)),
            float2(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x))
        ),
        float2(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x))
    );
    return -sqrt(max(d.x, 0.0)) * sign(d.y);
}

// Multi-tier Japanese pagoda silhouette perched on the right mountain flank.
float pagodaMask(float2 p, float2 base, float s) {
    float2 q = (p - base) / s;
    if (abs(q.x) > 0.65 || q.y < -0.02 || q.y > 1.75) return 0.0;
    float d = sdBox(q - float2(0.0, 0.55), float2(0.24, 0.56));
    [unroll]
    for (int i = 0; i < 4; ++i) {
        float fi = float(i);
        float ry = 0.28 + fi * 0.29;
        float rw = 0.56 - fi * 0.085;
        d = min(d, sdQuad3(q, float2(-rw, ry + 0.05), float2(0.0, ry - 0.04), float2(rw, ry + 0.05), 0.032, 0.032));
        d = min(d, sdBox(q - float2(0.0, ry + 0.08), float2(rw * 0.56, 0.045)));
    }
    d = min(d, sdTaperedSeg(q, float2(0.0, 1.24), float2(0.0, 1.66), 0.024, 0.006));
    return smoothstep(0.015, -0.005, d);
}

// Distant Shinto torii gate on left flank.
float toriiGate(float2 p, float2 base, float s) {
    float2 q = (p - base) / s;
    if (abs(q.x) > 1.45 || q.y < -0.04 || q.y > 1.28) return 0.0;
    float d = sdTaperedSeg(q, float2(-0.64, 0.0), float2(-0.58, 1.05), 0.068, 0.056);
    d = min(d, sdTaperedSeg(q, float2(0.64, 0.0), float2(0.58, 1.05), 0.068, 0.056));
    d = min(d, sdBox(q - float2(0.0, 0.78), float2(0.95, 0.042)));
    d = min(d, sdQuad3(q, float2(-1.26, 1.12), float2(0.0, 0.96), float2(1.26, 1.12), 0.042, 0.042));
    d = min(d, sdQuad3(q, float2(-1.34, 1.19), float2(0.0, 1.03), float2(1.34, 1.19), 0.028, 0.028));
    return smoothstep(0.015, -0.005, d);
}

float driftingLeaf(float2 p, float t, float scale, float speed, float seed) {
    float2 q = p * scale + float2(t * speed * 1.18, t * speed * 0.42);
    float2 cell = floor(q);
    float r = hash21(cell + seed);
    if (r < 0.87) return 0.0;
    float ph = r * 39.0 + t * (1.8 + r * 2.2);
    float2 lp = (frac(q) - 0.5) - float2(sin(ph * 0.9) * 0.24, cos(ph * 1.1) * 0.16);
    float ca = cos(ph * 1.25);
    float sa = sin(ph * 1.25);
    float2 rp = float2(ca * lp.x - sa * lp.y, sa * lp.x + ca * lp.y);
    return smoothstep(0.032, -0.014, abs(rp.x) * 1.85 + abs(rp.y) * 5.2 - 0.14);
}

float3 floatingLanterns(float2 p, float t) {
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int i = 0; i < 6; ++i) {
        float fi = float(i);
        float rnd = hash11(fi * 17.3 + 4.1);
        float lx = lerp(-0.78, 0.78, frac(rnd * 3.7 + fi * 0.17 + sin(t * 0.08 + fi) * 0.03));
        float ly = HORIZON_Y + 0.07 + frac(rnd * 5.1 + t * (0.014 + rnd * 0.012)) * 0.36;
        float2 d = p - float2(lx, ly);
        float dist = length(d);
        if (dist < 0.09) {
            float glow = exp(-dist * 34.0) * (0.28 + 0.12 * sin(t * 3.0 + fi * 2.4));
            float body = smoothstep(0.0045, 0.0012, sdBox(d, float2(0.005, 0.007)));
            sum += float3(1.0, 0.48, 0.14) * glow + float3(1.25, 0.86, 0.38) * body * 0.9;
        }
    }
    return sum;
}

float3 renderSky(float2 p, float t, float lightning, float frenzy, float bass) {
    float skyH = saturate((p.y - HORIZON_Y) / (0.54 - HORIZON_Y));
    float3 lowCol = lerp(float3(0.24, 0.072, 0.048), float3(0.32, 0.078, 0.056), frenzy * 0.45);
    float3 midCol = float3(0.095, 0.036, 0.042);
    float3 topCol = float3(0.022, 0.014, 0.024);
    float3 col = lerp(lowCol, midCol, smoothstep(0.0, 0.48, skyH));
    col = lerp(col, topCol, smoothstep(0.45, 1.0, skyH));

    // Towering Crimson Solar Eclipse
    float2 moonPos = float2(0.0, 0.27);
    float moonR = 0.210 + bass * 0.005;
    float2 mp = p - moonPos;
    float md = length(mp);
    float ang = atan2(mp.y, mp.x);
    float coronaRays = 0.78 + 0.22 * noise(float2(ang * 5.0 + t * 0.08, md * 12.0 - t * 0.25));
    col += float3(0.95, 0.26, 0.09) * exp(-max(md - moonR, 0.0) * 6.8) * 0.56 * coronaRays;
    col += float3(1.00, 0.64, 0.22) * exp(-sqr((md - moonR * 1.015) / 0.012)) * (0.95 + bass * 0.35);

    if (md < moonR + 0.004) {
        float eclipseCore = smoothstep(moonR + 0.003, moonR - 0.003, md);
        float2 innerOff = mp - float2(0.012, 0.006);
        float innerRim = exp(-max(moonR - length(innerOff), 0.0) * 28.0);
        float3 darkDisc = float3(0.022, 0.012, 0.016) + float3(0.85, 0.16, 0.07) * innerRim * 0.85;
        col = lerp(col, darkDisc, eclipseCore);
    }

    // Sweeping amber-lit storm clouds
    float cDens = smoothstep(0.46, 0.82, fbm3(float2(p.x * 1.85 + t * 0.022, p.y * 5.4 + 0.5)));
    float backLit = exp(-md * 3.2) * (1.0 - cDens * 0.65);
    float3 cloudCol = float3(0.036, 0.020, 0.028) + float3(0.82, 0.30, 0.12) * backLit * 0.58 + float3(1.0, 0.68, 0.36) * lightning * 0.35;
    col = lerp(col, cloudCol, cDens * 0.62 * smoothstep(HORIZON_Y - 0.02, 0.38, p.y));

    col += float3(0.95, 0.44, 0.18) * lightning * 0.28;

    // Distant volcanic mountain ridges framing the eclipse valley
    float valley = pow(abs(p.x) * 1.15, 1.8) * 0.062;
    float mFar = HORIZON_Y + 0.042 + valley + 0.056 * fbm2(float2(p.x * 1.8 + 1.4, 0.4));
    col = lerp(col, float3(0.088, 0.036, 0.034), smoothstep(mFar + 0.0025, mFar - 0.0025, p.y) * 0.90);
    float mMid = HORIZON_Y + 0.015 + valley * 0.44 + 0.036 * fbm2(float2(p.x * 2.7 + 4.1, 1.5));
    col = lerp(col, float3(0.038, 0.018, 0.022), smoothstep(mMid + 0.002, mMid - 0.002, p.y) * 0.96);

    // Torii gate on left ridge + multi-tier pagoda on right ridge
    float torii = toriiGate(p, float2(-0.54, HORIZON_Y - 0.002), 0.145);
    col = lerp(col, float3(0.018, 0.011, 0.014), torii * 0.97);
    float pag = pagodaMask(p, float2(0.56, HORIZON_Y + 0.008), 0.145);
    col = lerp(col, float3(0.018, 0.011, 0.014), pag * 0.97);

    // Floating warm sky lanterns drifting in the valley
    col += floatingLanterns(p, t);

    // Warm horizon mist
    float mist = exp(-max(p.y - HORIZON_Y, 0.0) * 12.5) * (0.48 + 0.52 * fbm2(float2(p.x * 2.2 + t * 0.035, p.y * 7.0)));
    col = lerp(col, float3(0.24, 0.088, 0.056), mist * 0.58);
    return col;
}

float3 renderFloor(float2 p, float t, float lightning, float frenzy) {
    float depth = max(HORIZON_Y - p.y, 0.005);
    float z = 0.22 / depth;
    float2 fp = float2(p.x * z * 0.68, z * 0.48);

    float grain = fbm2(fp * 1.9);
    float3 stone = float3(0.054, 0.032, 0.030) * lerp(0.76, 1.24, grain);

    float rowId = floor(fp.y * 0.80);
    float rowShift = hash11(rowId * 7.3) * 0.62;
    float seam = smoothstep(0.474, 0.495, max(abs(frac(fp.x * 0.56 + rowShift) - 0.5), abs(frac(fp.y * 0.80) - 0.5)));
    stone *= (1.0 - seam * smoothstep(0.0, 0.14, depth) * 0.50);

    // Wet puddles reflecting crimson eclipse & amber lantern shimmer
    float puddle = smoothstep(0.34, 0.70, fbm2(fp * 0.44 + float2(2.3, -1.6)));
    float shimmer = smoothstep(0.36, 0.90, noise(float2(fp.x * 2.6, fp.y * 5.6 + t * 0.18)));
    float moonRefl = exp(-sqr(p.x * 2.4)) * smoothstep(0.0, 0.14, depth) * exp(-depth * 1.38);
    stone += float3(0.95, 0.34, 0.14) * moonRefl * (0.20 + puddle * 0.38 * shimmer);

    float2 ripUv = fp * 1.45;
    float ripSeed = hash21(floor(ripUv));
    if (ripSeed > 0.58 && puddle > 0.15) {
        float ripT = frac(t * 0.95 + ripSeed * 7.1);
        float ripRing = exp(-sqr((length(frac(ripUv) - 0.5) - ripT * 0.40) * 36.0)) * (1.0 - ripT);
        stone += float3(0.92, 0.48, 0.22) * ripRing * puddle * 0.34 * smoothstep(0.02, 0.16, depth);
    }

    float mist = exp(-depth * 9.0);
    float3 fogCol = float3(0.24, 0.088, 0.056) + float3(0.85, 0.38, 0.16) * lightning * 0.32;
    stone = lerp(stone, fogCol, mist * 0.80);
    stone += float3(0.75, 0.28, 0.12) * lightning * (0.14 + puddle * 0.20);
    float outer = smoothstep(0.50, 1.12, abs(p.x) * 0.68 + max(-p.y - 0.24, 0.0));
    stone *= lerp(1.0, 0.66, outer);
    stone += float3(0.055, 0.015, 0.008) * frenzy * smoothstep(0.46, 0.0, length(p - hero.xy));
    return stone;
}

float3 evalSlash(float2 p, float4 s, float4 sm, inout float floorGlow) {
    float age = s.w;
    if (age >= 1.0) return float3(0.0, 0.0, 0.0);
    float2 q = p - s.xy;
    float r = length(q);
    float radius = sm.y * 1.18;
    float halfSpan = sm.x;

    if (p.y < HORIZON_Y) {
        float poolD = length(float2(p.x - s.xy.x, (p.y - (s.xy.y - 0.11)) * 2.8));
        floorGlow += exp(-poolD * 4.5) * (1.0 - age) * sm.z * 0.26;
    }

    if (r > radius + 0.10 || r < max(radius - 0.15, 0.0)) return float3(0.0, 0.0, 0.0);
    float diff = wrapAngle(atan2(q.y, q.x) - s.z);
    if (abs(diff) > halfSpan) return float3(0.0, 0.0, 0.0);

    float prog = saturate(age);
    float fade = pow(max(1.0 - prog, 0.0), 1.38);
    float taper = pow(saturate(1.0 - abs(diff) / max(halfSpan, 0.01)), 0.76);
    float sweepR = radius * lerp(0.93, 1.06, prog);
    float width = lerp(0.034, 0.004, prog) * (0.14 + 0.86 * taper);
    float brush = noise(float2(diff * 20.0, r * 44.0 - prog * 5.0));
    float distEdge = r - sweepR;
    float outerSolid = smoothstep(width * 0.34, -width * 0.04, distEdge) * smoothstep(-width * 0.88, -width * 0.12, distEdge);
    float innerWhisp = smoothstep(-width * 0.28, -width * 0.68, distEdge) * smoothstep(-width * 1.72, -width * 0.58, distEdge) * smoothstep(0.34, 0.78, brush);
    float body = saturate(outerSolid + innerWhisp * 0.68) * taper;
    float leading = exp(-sqr((distEdge - width * 0.20) / 0.0020)) * taper;
    float echoLine = exp(-sqr((distEdge + width * 1.15) / 0.0014)) * taper * 0.48;

    float3 trailCol = (sm.w > 1.5) ? float3(1.0, 0.76, 0.34) : (sm.w > 0.5) ? float3(1.00, 0.30, 0.08) : float3(0.92, 0.12, 0.10);
    float3 coreCol = float3(1.30, 1.08, 0.74);
    return (trailCol * body + coreCol * (leading * 1.22 + echoLine)) * (sm.z * fade * 0.90);
}

float3 evalSpark(float2 p, float4 sp) {
    float age = sp.w;
    if (age >= 1.0) return float3(0.0, 0.0, 0.0);
    float2 q = p - sp.xy;
    if (dot(q, q) > 0.08) return float3(0.0, 0.0, 0.0);
    float fade = 1.0 - age;
    float3 sum = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int i = 0; i < 6; ++i) {
        float fi = float(i);
        float a = sp.z + (fi - 2.5) * 0.38 + (hash11(fi * 17.1 + sp.x * 11.3) - 0.5) * 0.35;
        float speed = 0.29 + 0.33 * hash11(fi * 29.7 + sp.y * 9.1);
        float2 dir = float2(cos(a), sin(a));
        float2 head = dir * (age * speed) + float2(0.0, -0.35 * age * age);
        float2 tail = dir * max(age * speed - 0.036 * fade, 0.0) + float2(0.0, -0.30 * age * age);
        float d = sdSegment(q, tail, head);
        sum += lerp(float3(1.0, 0.32, 0.08), float3(1.28, 1.04, 0.58), fade * 0.85) * (smoothstep(0.0017, 0.0003, d) * fade);
    }
    return sum;
}

void drawEnemy(float2 p, float4 e, float4 meta, float t, float lightning, inout float3 col) {
    float kind = e.z;
    if (kind < 0.5) return;
    bool isBrute = (kind > 1.5 && kind < 2.5);
    bool isDying = (kind > 2.5 && kind < 3.5);
    bool isSpear = (kind > 3.5);
    float sc = max(meta.z, 0.6) * (isBrute ? 1.52 : isSpear ? 1.46 : 1.42);
    float2 rel = p - e.xy;
    float bound = isDying ? 0.25 * sc : isSpear ? 0.24 * sc : 0.19 * sc;
    if (abs(rel.x) > bound || abs(rel.y) > bound) return;

    float faceX = (meta.x >= 0.0) ? 1.0 : -1.0;
    float phase = e.w;
    float deathT = isDying ? saturate(e.w) : 0.0;
    float alpha = isDying ? (1.0 - smoothstep(0.35, 1.0, deathT)) : 1.0;
    if (alpha <= 0.005) return;

    if (!isDying) {
        float shadowW = isBrute ? 0.0020 : 0.0013;
        float2 sp = float2(rel.x, (rel.y + 0.058 * sc) * 4.2);
        col *= (1.0 - exp(-dot(sp, sp) / (shadowW * sc * sc)) * 0.62);
    }

    float2 sliceDir = normalize(meta.xy + float2(1e-4, 0.0));
    float2 sliceNorm = float2(-sliceDir.y, sliceDir.x);
    float side = dot(rel, sliceNorm);
    float2 q = rel;
    float cutLine = 0.0;
    float inkSpray = 0.0;
    if (isDying) {
        float sep = (0.011 + deathT * 0.064) * sc;
        q -= sliceNorm * ((side >= 0.0) ? sep : -sep);
        q.y += ((side >= 0.0) ? -deathT * 0.024 : deathT * 0.028) * sc;
        cutLine = smoothstep(0.0024 * sc, 0.0004 * sc, abs(side)) * (1.0 - smoothstep(0.18, 0.72, deathT)) * smoothstep(0.072 * sc, 0.012 * sc, abs(dot(rel, sliceDir)));
        float sprayCoord = dot(rel, sliceDir) - deathT * 0.105 * sc;
        inkSpray = smoothstep(0.026 * sc, 0.0, abs(side)) * smoothstep(0.0, 0.10 * sc, dot(rel, sliceDir)) * exp(-abs(sprayCoord) * 16.0 / sc) * step(0.40, noise(rel * 58.0 / sc)) * (1.0 - deathT);
    }

    q = float2(q.x * faceX, q.y) / sc;
    float stride = (!isDying) ? sin(phase) : 0.45;
    float bob = (!isDying) ? abs(cos(phase)) * (isBrute ? 0.003 : 0.0045) : 0.0;
    float lean = isBrute ? 0.012 : isSpear ? 0.014 : 0.032;
    float hipY = (isBrute ? -0.008 : -0.011) + bob;
    float waistY = (isBrute ? 0.012 : 0.009) + bob;
    float chestY = (isBrute ? 0.039 : isSpear ? 0.032 : 0.029) + bob;
    float2 pelvis = float2(0.0, hipY);
    float2 waist = float2(lean * 0.45, waistY);
    float2 chest = float2(lean, chestY);
    float2 head = float2(lean + (isBrute ? 0.003 : 0.005), chestY + (isBrute ? 0.019 : 0.015));
    float strideX = isBrute ? 0.026 : isSpear ? 0.029 : 0.036;
    float2 fA = float2(strideX * stride, -0.058 + ((!isDying) ? max(cos(phase), 0.0) * 0.006 : 0.0));
    float2 fB = float2(-strideX * stride, -0.058 + ((!isDying) ? max(-cos(phase), 0.0) * 0.006 : 0.0));
    float2 kA = lerp(pelvis, fA, 0.48) + float2(isBrute ? 0.010 : 0.014, 0.008 * max(stride, 0.0));
    float2 kB = lerp(pelvis, fB, 0.48) + float2(isBrute ? 0.009 : 0.012, 0.008 * max(-stride, 0.0));
    float2 shF = chest + float2(isBrute ? 0.016 : 0.011, -0.001);
    float2 shB = chest + float2(isBrute ? -0.016 : -0.010, -0.002);

    float2 elF, handF, elB, handB;
    if (isSpear) {
        float poke = sin(phase * 1.35) * 0.006;
        handF = chest + float2(0.031 + poke, -0.010);
        elF = lerp(shF, handF, 0.48) + float2(-0.004, -0.008);
        handB = chest + float2(-0.002 + poke, -0.016);
        elB = lerp(shB, handB, 0.50) + float2(-0.007, -0.007);
    } else if (isBrute) {
        float heave = sin(phase) * 0.006;
        handF = chest + float2(0.032, -0.008 + heave);
        elF = lerp(shF, handF, 0.48) + float2(0.003, -0.011);
        handB = chest + float2(-0.019, -0.018 - heave * 0.5);
        elB = lerp(shB, handB, 0.46) + float2(-0.008, -0.008);
    } else {
        handF = chest + float2(0.029, -0.008 - 0.005 * stride);
        elF = lerp(shF, handF, 0.46) + float2(-0.005, -0.009);
        handB = chest + float2(-0.027, -0.010 + 0.006 * stride);
        elB = lerp(shB, handB, 0.46) + float2(-0.007, -0.009);
    }

    float legThigh = isBrute ? 0.0105 : isSpear ? 0.0072 : 0.0064;
    float legKnee = isBrute ? 0.0076 : 0.0050;
    float legAnkle = isBrute ? 0.0062 : 0.0038;
    float armUp = isBrute ? 0.0086 : 0.0052;
    float armFore = isBrute ? 0.0074 : 0.0042;
    float armWrist = isBrute ? 0.0056 : 0.0032;

    float dTorso = sdTaperedSeg(q, waist, chest, isBrute ? 0.0145 : isSpear ? 0.0092 : 0.0078, isBrute ? 0.0230 : isSpear ? 0.0138 : 0.0118);
    dTorso = min(dTorso, sdTaperedSeg(q, pelvis, waist, isBrute ? 0.0155 : isSpear ? 0.0098 : 0.0082, isBrute ? 0.0140 : 0.0084));
    dTorso = min(dTorso, sdTaperedSeg(q, shB, shF, armUp * 0.85, armUp * 0.85));
    float dHead = length(q - head) - (isBrute ? 0.0125 : 0.0095);
    float d = min(dHead, dTorso);
    d = min(d, sdTaperedSeg(q, pelvis + float2(0.004, 0.0), kA, legThigh, legKnee));
    d = min(d, sdTaperedSeg(q, kA, fA, legKnee, legAnkle));
    d = min(d, sdTaperedSeg(q, pelvis + float2(-0.004, 0.0), kB, legThigh, legKnee));
    d = min(d, sdTaperedSeg(q, kB, fB, legKnee, legAnkle));
    d = min(d, sdTaperedSeg(q, shF, elF, armUp, armFore));
    d = min(d, sdTaperedSeg(q, elF, handF, armFore, armWrist));
    d = min(d, sdTaperedSeg(q, shB, elB, armUp * 0.94, armFore * 0.92));
    d = min(d, sdTaperedSeg(q, elB, handB, armFore * 0.92, armWrist * 0.9));

    float dWeapon = 1e4;
    float dTassel = 1e4;
    float3 accentCol = float3(0.95, 0.56, 0.14);

    if (isBrute) {
        d = min(d, sdQuad3(q, head + float2(-0.006, 0.010), head + float2(-0.025, 0.025), head + float2(-0.017, 0.044), 0.0038, 0.0007));
        d = min(d, sdQuad3(q, head + float2(0.006, 0.010), head + float2(0.026, 0.023), head + float2(0.019, 0.042), 0.0038, 0.0007));
        d = min(d, sdTriangle(q, shB + float2(-0.014, -0.012), shB + float2(0.006, -0.008), shB + float2(0.002, 0.010)) - 0.0025);
        d = min(d, sdTriangle(q, shF + float2(-0.005, -0.008), shF + float2(0.016, -0.012), shF + float2(0.0, 0.010)) - 0.0025);
        d = min(d, sdTriangle(q, pelvis + float2(-0.024, -0.024), pelvis + float2(0.018, -0.020), pelvis + float2(0.0, 0.009)) - 0.0018);
        float2 kEnd = handF + float2(0.068, 0.036);
        dWeapon = sdTaperedSeg(q, handF - float2(0.014, 0.007), kEnd, 0.0028, 0.0076);
        accentCol = float3(1.0, 0.44, 0.14);
    } else if (isSpear) {
        float jW = 0.033, jBase = head.y + 0.003, jApex = head.y + 0.018;
        float dxJ = abs(q.x - (head.x + 0.001));
        if (dxJ <= jW + 0.003 && q.y >= jBase - 0.003 && q.y <= jApex + 0.003) {
            float jProf = jBase + (jApex - jBase) * pow(saturate(1.0 - dxJ / jW), 1.25);
            d = min(d, max(q.y - jProf, (jBase - 0.001) - q.y));
        }
        float2 spDir = normalize(float2(0.985, 0.17));
        float2 spCollar = handF + spDir * 0.088;
        float2 spNorm = float2(-spDir.y, spDir.x);
        dWeapon = min(sdTaperedSeg(q, handB - spDir * 0.044, spCollar, 0.0016, 0.0018), sdTriangle(q, spCollar - spNorm * 0.0042, spCollar + spNorm * 0.0042, spCollar + spDir * 0.028));
        float tasWave = sin(t * 7.5 + phase) * 0.005;
        dTassel = sdQuad3(q, spCollar - spDir * 0.004, spCollar + float2(-0.008, -0.014 + tasWave * 0.4), spCollar + float2(-0.016, -0.028 + tasWave), 0.0028, 0.0010);
    } else {
        float2 b0 = head + float2(-0.008, 0.003);
        float w1 = sin(phase * 1.4 + t * 5.0) * 0.005;
        dTassel = sdQuad3(q, b0, b0 + float2(-0.022, 0.001 + w1), b0 + float2(-0.044, -0.004 + w1 * 1.4), 0.0022, 0.0005);
        dWeapon = min(
            sdQuad3(q, handF, handF + float2(0.016, 0.009), handF + float2(0.034, 0.010), 0.0016, 0.0003),
            sdQuad3(q, handB, handB + float2(-0.012, -0.004), handB + float2(-0.026, -0.014), 0.0014, 0.0003)
        );
    }

    float bodyMask = smoothstep(0.0011, -0.0005, d) * alpha;
    float headRim = smoothstep(0.0018, 0.0, abs(dHead)) * smoothstep(0.001, 0.008, q.y - head.y) * alpha;
    float shoulderRim = smoothstep(0.0016, 0.0, abs(dTorso)) * smoothstep(0.012, 0.029, q.y - pelvis.y) * alpha;
    float3 rimCol = lerp(float3(0.95, 0.46, 0.18), float3(1.22, 0.90, 0.56), lightning * 0.6);
    col = lerp(col, accentCol, smoothstep(0.0011, -0.0003, dTassel) * alpha);
    col = lerp(col, float3(0.010, 0.008, 0.011), bodyMask);
    col += rimCol * saturate(headRim + shoulderRim * 0.72) * 0.88;
    col = lerp(col, lerp(float3(0.76, 0.56, 0.36), float3(1.26, 0.94, 0.52), saturate(meta.w)), smoothstep(0.0010, -0.0003, dWeapon) * alpha);
    col += (isBrute ? float3(1.25, 0.52, 0.12) : float3(1.18, 0.76, 0.20)) * smoothstep(0.0022, 0.0006, length(q - (head + float2(0.0052, 0.0012)))) * alpha;
    col += float3(1.30, 1.06, 0.72) * cutLine * 1.22;
    col = lerp(col, float3(0.84, 0.14, 0.06), inkSpray * 0.88);
}

void drawHero(float2 p, float t, float lightning, inout float3 col) {
    float sc = 1.68;
    float2 rel = p - hero.xy;
    float dash = saturate(hero.w);
    float swing = saturate(hero_anim.x);
    float frenzy = saturate(hero_anim.z);
    float2 sp = float2(rel.x, (rel.y + 0.064 * sc) * 3.8);
    col *= (1.0 - exp(-dot(sp, sp) / (0.0025 * sc * sc)) * 0.68);
    if (abs(rel.x) > 0.39 || abs(rel.y) > 0.39) return;

    float faceX = (cos(hero.z) >= 0.0) ? 1.0 : -1.0;
    float2 q = float2(rel.x * faceX, rel.y) / sc;
    float breath = sin(t * 2.8) * 0.0022;
    float lean = lerp(0.012, 0.048, dash);
    float crouch = lerp(0.004, 0.014, dash);
    float2 pelvis = float2(-0.005 * dash, -0.012 - crouch + breath);
    float2 waist = float2(lean * 0.36, 0.008 - crouch + breath);
    float2 chest = float2(lean, 0.032 - crouch + breath);
    float2 head = float2(lean + 0.005, 0.051 - crouch + breath);
    float2 fF = float2(lerp(0.030, 0.056, dash), -0.064);
    float2 fB = float2(lerp(-0.030, -0.060, dash), -0.064);
    float2 kF = lerp(pelvis, fF, 0.48) + float2(0.017, 0.007);
    float2 kB = lerp(pelvis, fB, 0.48) + float2(-0.007, 0.008);
    float2 shF = chest + float2(0.013, 0.000);
    float2 shB = chest + float2(-0.013, -0.001);

    // Flowing golden-amber double scarf + obi ribbon
    float2 collar = chest + float2(0.0, 0.004);
    float sLen = lerp(0.088, 0.155, frenzy * 0.6 + dash * 0.4);
    float wSpd = lerp(5.6, 14.0, frenzy);
    float dCollar = sdSegment(q, collar + float2(-0.013, 0.001), collar + float2(0.013, -0.001)) - 0.0045;
    float dScarf = min(
        dCollar,
        min(sdQuad3(q, collar + float2(-0.005, 0.001), collar + float2(-sLen * 0.45, -0.002 + sin(t * wSpd) * 0.011), collar + float2(-sLen, -0.012 + sin(t * wSpd - 1.8) * 0.020), 0.0048, 0.0010),
            sdQuad3(q, collar + float2(-0.006, -0.002), collar + float2(-sLen * 0.36, -0.011 + sin(t * wSpd - 0.7) * 0.009), collar + float2(-sLen * 0.78, -0.024 + sin(t * wSpd - 2.3) * 0.015), 0.0036, 0.0008))
    );
    float dObi = sdSegment(q, waist + float2(-0.010, 0.0), waist + float2(0.010, -0.001)) - 0.0038;
    float3 scarfCol = float3(0.96, 0.56, 0.10) * (0.94 + 0.28 * lightning);
    col = lerp(col, scarfCol, smoothstep(0.0012, -0.0004, dScarf));

    // Katana in world space
    float2 bDir = float2(cos(hero_anim.y), sin(hero_anim.y));
    float2 bNorm = float2(-bDir.y, bDir.x);
    float2 gripW = hero.xy + float2(faceX * (chest.x + 0.023), chest.y - 0.011) * sc;
    float2 tipW = gripW + bDir * ((0.136 + frenzy * 0.014) * sc);
    float dBlade = sdQuad3(p, gripW, lerp(gripW, tipW, 0.56) + bNorm * (0.0085 * sc), tipW, 0.0022 * sc, 0.0004 * sc);
    float dHilt = sdSegment(p, gripW - bDir * (0.033 * sc), gripW) - 0.0022 * sc;
    float dGuard = sdSegment(p, gripW - bNorm * 0.0090 * sc, gripW + bNorm * 0.0090 * sc) - 0.0016 * sc;

    float2 handF = float2((gripW.x - hero.x) * faceX, gripW.y - hero.y) / sc;
    float2 elbowF = lerp(shF, handF, 0.52) + float2(0.004, -0.011);
    float2 handB = chest + float2(-0.020 - dash * 0.008, -0.016 + 0.004 * swing);
    float2 elbowB = lerp(shB, handB, 0.50) + float2(-0.007, -0.008);

    float dTorso = sdTaperedSeg(q, waist, chest, 0.0086, 0.0142);
    dTorso = min(dTorso, sdTaperedSeg(q, pelvis, waist, 0.0102, 0.0086));
    dTorso = min(dTorso, sdTaperedSeg(q, shB, shF, 0.0052, 0.0052));
    dTorso = min(dTorso, sdTriangle(q, shB + float2(-0.010, -0.009), shB + float2(0.006, -0.006), shB + float2(0.0, 0.009)) - 0.0012);
    float d = min(length(q - head) - 0.0112, dTorso);
    float hemWave = sin(t * 6.4) * 0.003;
    d = min(d, sdTriangle(q, pelvis + float2(-0.036 - dash * 0.014, -0.028 + hemWave), pelvis + float2(0.016, -0.020), pelvis + float2(0.004, 0.011)) - 0.0016);
    d = min(d, sdTriangle(q, chest + float2(-0.005, 0.002), chest + float2(-0.048 - dash * 0.018, -0.034 + sin(t * 7.2) * 0.005), chest + float2(-0.012, -0.042)));
    d = min(d, sdTaperedSeg(q, pelvis + float2(0.005, 0.0), kF, 0.0076, 0.0054));
    d = min(d, sdTaperedSeg(q, kF, fF, 0.0054, 0.0040));
    d = min(d, sdTaperedSeg(q, pelvis + float2(-0.005, 0.0), kB, 0.0076, 0.0054));
    d = min(d, sdTaperedSeg(q, kB, fB, 0.0054, 0.0040));
    d = min(d, sdTaperedSeg(q, shF, elbowF, 0.0058, 0.0046));
    d = min(d, sdTaperedSeg(q, elbowF, handF, 0.0048, 0.0036));
    d = min(d, sdTaperedSeg(q, shB, elbowB, 0.0054, 0.0042));
    d = min(d, sdTaperedSeg(q, elbowB, handB, 0.0044, 0.0034));

    float hatW = 0.058, hatBaseY = head.y + 0.0025, hatApexY = head.y + 0.026;
    float dxH = abs(q.x - (head.x + 0.001));
    float hatProfile = hatBaseY + (hatApexY - hatBaseY) * pow(saturate(1.0 - dxH / hatW), 1.32);
    float dHat = (dxH <= hatW + 0.004 && q.y >= hatBaseY - 0.004 && q.y <= hatApexY + 0.004)
        ? max(q.y - hatProfile, (hatBaseY - 0.0005) - q.y)
        : 1e4;
    dHat = min(dHat, sdQuad3(q, float2(head.x - hatW, hatBaseY), float2(head.x + 0.001, hatApexY + 0.0018), float2(head.x + hatW, hatBaseY), 0.0013, 0.0013));

    float bodyMask = smoothstep(0.0011, -0.0004, min(d, dHat));
    float hatRim = smoothstep(0.0019, 0.0, abs(q.y - hatProfile)) * step(dxH, hatW * 0.96);
    float shoulderRim = smoothstep(0.0016, 0.0, abs(dTorso)) * smoothstep(0.016, 0.033, q.y - pelvis.y) * step(q.y, hatBaseY);
    col = lerp(col, float3(0.009, 0.007, 0.010), bodyMask);
    col = lerp(col, scarfCol * 1.12, smoothstep(0.0010, -0.0003, min(dCollar, dObi)));
    col += float3(1.12, 0.72, 0.30) * saturate(hatRim * 1.12 + shoulderRim * 0.65);
    col = lerp(col, float3(0.12, 0.07, 0.05), smoothstep(0.0011 * sc, -0.0003 * sc, dHilt));
    col = lerp(col, float3(0.95, 0.70, 0.24), smoothstep(0.0011 * sc, -0.0003 * sc, dGuard));
    col = lerp(col, lerp(float3(1.0, 0.88, 0.68), float3(1.32, 1.14, 0.84), max(frenzy, swing)), smoothstep(0.0010 * sc, -0.0003 * sc, dBlade));
    col += float3(1.24, 0.78, 0.22) * smoothstep(0.0022, 0.0006, length(q - (head + float2(0.0060, -0.0018))));
}

float3 acesToneMap(float3 x) {
    return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4));
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.5);
    float t = viewport.z;
    float frenzy = saturate(hero_anim.z);
    float shockwave = saturate(camera.z);
    float lightning = saturate(camera.w);
    float impactFlash = saturate(hero_anim.w);

    float2 p = float2((uv.x - 0.5) * aspect, 0.5 - uv.y) - camera.xy;
    if (shockwave > 0.02) {
        float2 dH = p - hero.xy;
        float dist = length(dH) + 1e-4;
        float wave = exp(-sqr((dist - ((1.0 - shockwave) * 0.74 + 0.09)) * 28.0)) * shockwave;
        p -= (dH / dist) * wave * 0.014;
    }

    float3 col = (p.y >= HORIZON_Y)
        ? renderSky(p, t, lightning, frenzy, audio.x)
        : renderFloor(p, t, lightning, frenzy);

    col = lerp(col, float3(0.95, 0.52, 0.12), driftingLeaf(p, t, 6.8, 0.34, 4.1) * 0.80);

    [loop]
    for (int i = 0; i < 16; ++i) {
        drawEnemy(p, enemies[i], enemy_meta[i], t, lightning, col);
    }

    drawHero(p, t, lightning, col);

    float3 slashSum = float3(0.0, 0.0, 0.0);
    float floorGlow = 0.0;
    [loop]
    for (int j = 0; j < 8; ++j) {
        slashSum += evalSlash(p, slashes[j], slash_meta[j], floorGlow);
    }
    col += slashSum + float3(0.95, 0.34, 0.10) * saturate(floorGlow);

    float3 sparkSum = float3(0.0, 0.0, 0.0);
    [loop]
    for (int k = 0; k < 12; ++k) {
        sparkSum += evalSpark(p, sparks[k]);
    }
    col += sparkSum;

    col = lerp(col, float3(0.96, 0.24, 0.09), driftingLeaf(p, t, 4.2, 0.60 + frenzy * 0.42, 11.7) * 0.88);
    if (mouse.w > 0.5 && cursor_state.z > 0.05) {
        col += float3(1.0, 0.80, 0.40) * smoothstep(0.016, 0.0, length(p - cursor_state.xy)) * cursor_state.z * 0.42;
    }

    col = lerp(col, float3(1.0, 0.82, 0.62), impactFlash * 0.14);
    col *= lerp(0.58, 1.0, 1.0 - smoothstep(0.44, 0.99, length(float2((uv.x - 0.5) * 1.12, (uv.y - 0.5) * 1.24))));
    col = acesToneMap(col * tint.rgb);
    float grain = (hash21(uv * viewport.xy + frac(t) * 100.0) - 0.5) / 255.0;
    return float4(saturate(col + grain), 1.0);
}
