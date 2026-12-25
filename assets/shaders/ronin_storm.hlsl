// Kinetik Wall interactive HLSL shader: ronin_storm.hlsl
// Kurosawa Midnight Rain — Sculpted Sumi-Cinema Samurai Wallpaper.
// Designed for silky 60 FPS on integrated GPUs & 4K displays:
// - Single-pass analytical directional moonlight rim (no 3x finite-diff SDF!)
// - Tight 2/3-octave noise budgeting + early bounding-box exits everywhere
// - Crisp slate midnight sky, bone-ivory moon, wet basalt rooftop w/ stone parapet,
//   Shinto torii gate, warm lantern reflection, bamboo silhouette leaves, short silver
//   rain droplets, 4 sculpted athletic humanoid silhouettes (Ronin Hero w/ kasa,
//   haori & twin-tail scarf; Shinobi Runner w/ twin tanto; Heavy Armored Oni Brute
//   w/ kabuto & spiked kanabo; Yari Ashigaru Spearman w/ jingasa & tasseled spear),
//   twin-filament calligraphic crimson katana arcs, and crimson ground-pool reflections.
// Contract: M7Uniforms (b0) + M7Arena (b1), fs_main entry (ps_5_0 FXC & ps_6_0 DXC SPIR-V).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

cbuffer M7Arena : register(b1) {
    float4 hero;           // xy = arena pos, z = facing angle, w = dash pose (0..1)
    float4 hero_anim;      // x = swing phase, y = blade angle, z = frenzy (0..1), w = impact flash
    float4 camera;         // xy = shake offset, z = shockwave (0..1), w = lightning flash (0..1)
    float4 stats;          // x = kills, y = combo, z = cps energy, w = mouse speed
    float4 cursor_state;   // xy = cursor arena pos, z = tap impulse, w = aim angle
    float4 enemies[16];    // xy = pos, z = kind (0=dead,1=runner,2=brute,3=dying,4=spearman), w = phase/death_t
    float4 enemy_meta[16]; // xy = dir/slice, z = scale, w = flash/telegraph
    float4 slashes[8];     // xy = origin, z = angle, w = age (0..1; >=1 inactive)
    float4 slash_meta[8];  // x = half span, y = radius, z = intensity, w = style (0/1/2)
    float4 sparks[12];     // xy = origin, z = angle, w = age (0..1; >=1 inactive)
};

struct Varyings {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

static const float HORIZON_Y = 0.14;

// ---------------------------------------------------------------------------
// Ultra-Fast Hash & Budgeted Noise (2-octave & 3-octave)
// ---------------------------------------------------------------------------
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
    float a = hash21(i);
    float b = hash21(i + float2(1.0, 0.0));
    float c = hash21(i + float2(0.0, 1.0));
    float d = hash21(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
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

float sqr(float x) {
    return x * x;
}

float wrapAngle(float a) {
    return atan2(sin(a), cos(a));
}

// ---------------------------------------------------------------------------
// Fast 2D SDF Primitives (3-segment quadratic curves for speed + smoothness)
// ---------------------------------------------------------------------------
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
    // 3-step Bezier (25% cheaper than 4-step, visually indistinguishable on blades/scarves).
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

// ---------------------------------------------------------------------------
// Background Architecture (Guarded by Tight Early-Out Bounding Checks)
// ---------------------------------------------------------------------------
float bambooStalk(float2 p, float baseX, float lean, float thick) {
    float y = p.y - (HORIZON_Y - 0.02);
    if (y < 0.0 || y > 0.56) return 0.0;
    float u = y * 1.85;
    float cx = baseX + lean * u * u;
    if (abs(p.x - cx) > 0.095) return 0.0;
    float node = smoothstep(0.015, 0.0, abs(frac(u * 5.0) - 0.5)) * thick * 0.30;
    float d = abs(p.x - cx) - thick * lerp(1.0, 0.72, u) - node;
    float mask = smoothstep(0.0016, -0.0005, d);
    // Crisp sparse upper bamboo leaves
    float leafY = (HORIZON_Y + 0.16);
    if (p.y > leafY) {
        float dir = (baseX < 0.0) ? 1.0 : -1.0;
        float2 a = float2(baseX + lean * 0.42, leafY + 0.09);
        float2 b = float2(baseX + lean * 0.72, leafY + 0.21);
        mask = max(mask, smoothstep(0.0012, -0.0004, sdQuad3(p, a, a + float2(dir * 0.036, 0.020), a + float2(dir * 0.072, 0.016), 0.0038, 0.0005)));
        mask = max(mask, smoothstep(0.0012, -0.0004, sdQuad3(p, b, b + float2(dir * 0.030, -0.002), b + float2(dir * 0.060, -0.014), 0.0034, 0.0005)));
    }
    return mask;
}

float templeGate(float2 p, float2 base, float s) {
    float2 q = (p - base) / s;
    if (abs(q.x) > 1.48 || q.y < -0.04 || q.y > 1.30) return 0.0;
    float d = sdTaperedSeg(q, float2(-0.66, 0.0), float2(-0.60, 1.05), 0.068, 0.056);
    d = min(d, sdTaperedSeg(q, float2(0.66, 0.0), float2(0.60, 1.05), 0.068, 0.056));
    d = min(d, sdBox(q - float2(0.0, 0.78), float2(0.96, 0.040)));
    d = min(d, sdQuad3(q, float2(-1.26, 1.12), float2(0.0, 0.96), float2(1.26, 1.12), 0.042, 0.042));
    d = min(d, sdQuad3(q, float2(-1.34, 1.19), float2(0.0, 1.03), float2(1.34, 1.19), 0.028, 0.028));
    d = min(d, sdBox(q - float2(0.0, 0.89), float2(0.075, 0.10)));
    return smoothstep(0.015, -0.005, d);
}

// Low weathered Japanese shrine rail / stone parapet framing the back horizon.
float shrineRail(float2 p) {
    float y = p.y - HORIZON_Y;
    if (y < -0.004 || y > 0.040) return 0.0;
    // Leave clean opening in dead center so the samurai sits in front of the open valley moon.
    if (abs(p.x) < 0.24) return 0.0;
    float railTop = smoothstep(0.0025, 0.0, abs(y - 0.032));
    float railMid = smoothstep(0.0018, 0.0, abs(y - 0.016)) * 0.75;
    float post = smoothstep(0.0065, 0.0035, abs(frac(p.x * 4.5 + 0.5) - 0.5) / 4.5) * step(y, 0.037);
    return saturate(max(max(railTop, railMid), post));
}

float rainStreak(float2 p, float t, float cols, float rows, float speed, float density, float seed) {
    float2 q = float2(p.x + p.y * 0.22, p.y);
    float colF = q.x * cols + seed;
    float colId = floor(colF);
    float cRnd = hash11(colId * 23.17 + seed * 5.3);
    float xDist = abs(frac(colF) - 0.5 - (cRnd - 0.5) * 0.62) / cols;
    if (xDist > 0.0012) return 0.0;

    float yF = q.y * rows + t * speed * (0.85 + 0.35 * cRnd) + cRnd * 19.0;
    float rRnd = hash21(float2(colId, floor(yF)));
    if (rRnd < 1.0 - density) return 0.0;

    float rowV = frac(yF);
    float dropStart = 0.20 + 0.28 * hash11(rRnd * 41.7);
    float vNorm = (rowV - dropStart) / (0.14 + 0.18 * hash11(rRnd * 17.9));
    if (vNorm < 0.0 || vNorm > 1.0) return 0.0;
    return smoothstep(0.0, 0.22, vNorm) * smoothstep(1.0, 0.72, vNorm) * smoothstep(0.0011, 0.00025, xDist) * lerp(0.45, 1.0, 1.0 - vNorm);
}

float driftingPetal(float2 p, float t, float scale, float speed, float seed) {
    float2 q = p * scale + float2(t * speed * 1.15, t * speed * 0.34);
    float2 cell = floor(q);
    float r = hash21(cell + seed);
    if (r < 0.895) return 0.0;
    float ph = r * 37.0 + t * (2.2 + r * 2.0);
    float2 lp = (frac(q) - 0.5) - float2(sin(ph * 0.85) * 0.22, cos(ph * 1.1) * 0.16);
    float ca = cos(ph * 1.3);
    float sa = sin(ph * 1.3);
    float2 rp = float2(ca * lp.x - sa * lp.y, sa * lp.x + ca * lp.y);
    return smoothstep(0.03, -0.015, abs(rp.x) * 2.0 + abs(rp.y) * 5.8 - 0.13);
}

// ---------------------------------------------------------------------------
// Sky: Kurosawa Midnight Mist + Bone-Ivory Moon (Budgeted Noise)
// ---------------------------------------------------------------------------
float3 renderSky(float2 p, float t, float lightning, float frenzy, float bass) {
    float skyH = saturate((p.y - HORIZON_Y) / (0.52 - HORIZON_Y));
    float3 col = lerp(
        lerp(float3(0.115, 0.135, 0.168), float3(0.140, 0.122, 0.134), frenzy * 0.32),
        float3(0.044, 0.058, 0.082),
        smoothstep(0.0, 0.52, skyH)
    );
    col = lerp(col, float3(0.016, 0.022, 0.036), smoothstep(0.45, 1.0, skyH));

    // Massive bone-ivory Moon
    float2 moonPos = float2(0.0, 0.255);
    float moonR = 0.205 + bass * 0.004;
    float2 mp = p - moonPos;
    float md = length(mp);
    col += float3(0.58, 0.65, 0.76) * (exp(-md * 4.8) * 0.25 + exp(-md * 2.2) * 0.08);

    if (md < moonR + 0.008) {
        float moonMask = smoothstep(moonR + 0.0026, moonR - 0.0026, md);
        float2 muv = mp / moonR;
        float shade = smoothstep(0.28, 0.80, fbm3(muv * 2.6 + float2(1.2, -0.8)));
        float limb = sqrt(saturate(1.0 - dot(muv, muv) * 0.76));
        float3 moonCol = lerp(float3(0.48, 0.50, 0.55), float3(0.95, 0.92, 0.86), shade) * lerp(0.76, 1.05, limb);
        col = lerp(col, moonCol, moonMask);
    }

    // Single crisp 3-octave ink-wash cloud pass crossing front of moon
    float cloudDensity = smoothstep(0.47, 0.82, fbm3(float2(p.x * 1.9 + t * 0.016, p.y * 5.6 + 0.8)));
    float backLit = exp(-md * 3.8) * (1.0 - cloudDensity * 0.7);
    float3 cloudCol = float3(0.032, 0.042, 0.062) + float3(0.36, 0.40, 0.48) * backLit * 0.62 + float3(0.40, 0.48, 0.64) * lightning * 0.35;
    col = lerp(col, cloudCol, cloudDensity * 0.64 * smoothstep(HORIZON_Y - 0.02, 0.40, p.y));

    col += float3(0.28, 0.34, 0.46) * lightning * 0.38;

    // 2 misty mountain ridges framing the moon valley
    float valley = pow(abs(p.x) * 1.15, 1.8) * 0.055;
    float mFar = HORIZON_Y + 0.038 + valley + 0.056 * fbm2(float2(p.x * 1.7 + 0.9, 0.4));
    col = lerp(col, float3(0.054, 0.068, 0.092), smoothstep(mFar + 0.0025, mFar - 0.0025, p.y) * 0.88);
    float mMid = HORIZON_Y + 0.014 + valley * 0.45 + 0.034 * fbm2(float2(p.x * 2.6 + 3.8, 1.3));
    col = lerp(col, float3(0.028, 0.037, 0.052), smoothstep(mMid + 0.002, mMid - 0.002, p.y) * 0.95);

    // Distant Shinto torii gate (left flank)
    float torii = templeGate(p, float2(-0.52, HORIZON_Y - 0.002), 0.145);
    col = lerp(col, float3(0.015, 0.019, 0.029), torii * 0.96);

    // Outer bamboo groves (completely skipped in the middle 70% of the screen!)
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
        col = lerp(col, float3(0.013, 0.017, 0.026), b * 0.95);
    }

    // Subtle weathered wooden shrine parapet railing flanking the center valley
    float rail = shrineRail(p);
    col = lerp(col, float3(0.018, 0.022, 0.032), rail * 0.85);

    // One calm warm hanging paper lantern on a thin cord near the torii gate
    if (p.x > -0.62 && p.x < -0.24 && p.y < HORIZON_Y + 0.26) {
        float2 lanTop = float2(-0.43, HORIZON_Y + 0.115);
        float2 lanPos = lanTop + float2(sin(t * 1.5) * 0.005, -0.022);
        float cord = smoothstep(0.0014, 0.0004, sdSegment(p, lanTop, lanPos + float2(0.0, 0.011)));
        float lanMask = smoothstep(0.0018, -0.0008, sdBox(p - lanPos, float2(0.0085, 0.013)));
        col = lerp(col, float3(0.015, 0.016, 0.022), cord);
        col += float3(1.0, 0.50, 0.20) * exp(-length(p - lanPos) * 28.0) * 0.26;
        col = lerp(col, float3(0.95, 0.62, 0.32), lanMask);
    }

    // Soft rising mist band blending mountains smoothly into floor
    float mistBand = exp(-max(p.y - HORIZON_Y, 0.0) * 14.0) * (0.48 + 0.52 * fbm2(float2(p.x * 2.1 + t * 0.03, p.y * 7.5)));
    col = lerp(col, float3(0.098, 0.118, 0.152), mistBand * 0.56);
    return col;
}

// ---------------------------------------------------------------------------
// Floor: Rain-Soaked Basalt Courtyard (Fast, Crisp, Rich Depth)
// ---------------------------------------------------------------------------
float3 renderFloor(float2 p, float t, float lightning, float frenzy) {
    float depth = max(HORIZON_Y - p.y, 0.005);
    float z = 0.22 / depth;
    float2 fp = float2(p.x * z * 0.68, z * 0.48);

    float grain = fbm2(fp * 1.9);
    float3 stone = float3(0.046, 0.055, 0.072) * lerp(0.76, 1.24, grain);

    float rowId = floor(fp.y * 0.80);
    float rowShift = hash11(rowId * 7.3) * 0.62;
    float seam = smoothstep(0.474, 0.495, max(abs(frac(fp.x * 0.56 + rowShift) - 0.5), abs(frac(fp.y * 0.80) - 0.5)));
    stone *= (1.0 - seam * smoothstep(0.0, 0.14, depth) * 0.48);

    // Wet puddles reflecting pale moon streak & distant warm lantern
    float puddle = smoothstep(0.35, 0.70, fbm2(fp * 0.45 + float2(2.3, -1.6)));
    float shimmer = smoothstep(0.38, 0.90, noise(float2(fp.x * 2.6, fp.y * 5.8 + t * 0.15)));
    float moonRefl = exp(-sqr(p.x * 2.6)) * smoothstep(0.0, 0.15, depth) * exp(-depth * 1.45);
    stone += float3(0.56, 0.60, 0.70) * moonRefl * (0.18 + puddle * 0.34 * shimmer);

    if (p.x < -0.18 && depth < 0.36) {
        float lanReflX = exp(-sqr((p.x + 0.43) * 9.5)) * exp(-depth * 4.5);
        stone += float3(0.88, 0.44, 0.18) * lanReflX * puddle * 0.20 * shimmer;
    }

    // Raindrop ripple rings in puddles
    float2 ripUv = fp * 1.45;
    float ripSeed = hash21(floor(ripUv));
    if (ripSeed > 0.58 && puddle > 0.15) {
        float ripT = frac(t * 0.95 + ripSeed * 7.1);
        float ripRing = exp(-sqr((length(frac(ripUv) - 0.5) - ripT * 0.40) * 36.0)) * (1.0 - ripT);
        stone += float3(0.38, 0.44, 0.56) * ripRing * puddle * 0.36 * smoothstep(0.02, 0.16, depth);
    }

    // Horizon mist seam
    float mist = exp(-depth * 9.5);
    float3 fogCol = float3(0.098, 0.118, 0.152) + float3(0.24, 0.30, 0.42) * lightning * 0.42;
    stone = lerp(stone, fogCol, mist * 0.78);

    // Subtle cool sheen on storm flashes + very soft outer corner fade (never pitch black!)
    stone += float3(0.22, 0.27, 0.38) * lightning * (0.16 + puddle * 0.22);
    float outer = smoothstep(0.50, 1.12, abs(p.x) * 0.68 + max(-p.y - 0.24, 0.0));
    stone *= lerp(1.0, 0.68, outer);
    stone += float3(0.032, 0.006, 0.009) * frenzy * smoothstep(0.45, 0.0, length(p - hero.xy));
    return stone;
}

// ---------------------------------------------------------------------------
// Twin-Filament Calligraphic Katana Slash Ribbons + Wet Pool Bounce
// ---------------------------------------------------------------------------
float3 evalSlash(float2 p, float4 s, float4 sm, float t, inout float floorGlow) {
    float age = s.w;
    if (age >= 1.0) return float3(0.0, 0.0, 0.0);
    float2 q = p - s.xy;
    float r = length(q);
    float radius = sm.y * 1.15;
    float halfSpan = sm.x;

    // Tiny cheap wet-floor crimson bounce right beneath active slash arcs
    if (p.y < HORIZON_Y && sm.w < 1.5) {
        float poolD = length(float2(p.x - s.xy.x, (p.y - (s.xy.y - 0.11)) * 2.8));
        floorGlow += exp(-poolD * 4.8) * (1.0 - age) * sm.z * 0.22;
    }

    if (r > radius + 0.10 || r < max(radius - 0.15, 0.0)) return float3(0.0, 0.0, 0.0);
    float ang = atan2(q.y, q.x);
    float diff = wrapAngle(ang - s.z);
    if (abs(diff) > halfSpan) return float3(0.0, 0.0, 0.0);

    float prog = saturate(age);
    float fade = pow(1.0 - prog, 1.42);
    float normSpan = abs(diff) / max(halfSpan, 0.01);
    float taper = pow(saturate(1.0 - normSpan), 0.78);
    float sweepR = radius * lerp(0.93, 1.05, prog);
    float width = lerp(0.032, 0.004, prog) * (0.14 + 0.86 * taper);

    float brush = noise(float2(diff * 20.0, r * 44.0 - prog * 5.0));
    float distEdge = r - sweepR;
    // Solid razor outer crimson crescent + dry-brush inner wake
    float outerSolid = smoothstep(width * 0.34, -width * 0.04, distEdge)
                     * smoothstep(-width * 0.88, -width * 0.12, distEdge);
    float innerWhisp = smoothstep(-width * 0.28, -width * 0.68, distEdge)
                     * smoothstep(-width * 1.70, -width * 0.58, distEdge)
                     * smoothstep(0.35, 0.78, brush);
    float body = saturate(outerSolid + innerWhisp * 0.65) * taper;
    // Twin-filament razor speed lines (main outer blade edge + faint inner echo)
    float leading = exp(-sqr((distEdge - width * 0.20) / 0.0020)) * taper;
    float echoLine = exp(-sqr((distEdge + width * 1.15) / 0.0014)) * taper * 0.42;

    float3 trailCol = (sm.w > 1.5) ? float3(0.72, 0.80, 0.92) : (sm.w > 0.5) ? float3(0.96, 0.11, 0.14) : float3(0.84, 0.08, 0.12);
    float3 coreCol = float3(1.20, 1.16, 1.10);
    return (trailCol * body * 0.95 + coreCol * (leading * 1.18 + echoLine)) * (sm.z * fade * 0.88);
}

// ---------------------------------------------------------------------------
// Razor-Thin Steel Sparks
// ---------------------------------------------------------------------------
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
        float speed = 0.28 + 0.32 * hash11(fi * 29.7 + sp.y * 9.1);
        float2 dir = float2(cos(a), sin(a));
        float2 head = dir * (age * speed) + float2(0.0, -0.35 * age * age);
        float2 tail = dir * max(age * speed - 0.032 * fade, 0.0) + float2(0.0, -0.30 * age * age);
        float d = sdSegment(q, tail, head);
        sum += lerp(float3(0.95, 0.16, 0.12), float3(1.22, 1.00, 0.72), fade * 0.85) * (smoothstep(0.0016, 0.0003, d) * fade);
    }
    return sum;
}

// ---------------------------------------------------------------------------
// Single-Pass Sculpted Athletic Character Renderers (NO 3x Finite-Diff SDF!)
// ---------------------------------------------------------------------------
void drawEnemy(float2 p, float4 e, float4 meta, float t, float lightning, inout float3 col) {
    float kind = e.z;
    if (kind < 0.5) return;
    bool isBrute = (kind > 1.5 && kind < 2.5);
    bool isDying = (kind > 2.5 && kind < 3.5);
    bool isSpear = (kind > 3.5);
    float sc = max(meta.z, 0.6) * (isBrute ? 1.50 : isSpear ? 1.44 : 1.40);
    float2 rel = p - e.xy;
    float bound = isDying ? 0.25 * sc : isSpear ? 0.24 * sc : 0.19 * sc;
    if (abs(rel.x) > bound || abs(rel.y) > bound) return;

    float faceX = (meta.x >= 0.0) ? 1.0 : -1.0;
    float phase = e.w;
    float deathT = isDying ? saturate(e.w) : 0.0;
    float alpha = isDying ? (1.0 - smoothstep(0.35, 1.0, deathT)) : 1.0;
    if (alpha <= 0.005) return;

    // Grounded contact shadow ellipse under living enemies
    if (!isDying) {
        float shadowW = isBrute ? 0.0020 : 0.0013;
        float2 sp = float2(rel.x, (rel.y + 0.058 * sc) * 4.2);
        col *= (1.0 - exp(-dot(sp, sp) / (shadowW * sc * sc)) * 0.60);
    }

    float2 sliceDir = normalize(meta.xy + float2(1e-4, 0.0));
    float2 sliceNorm = float2(-sliceDir.y, sliceDir.x);
    float side = dot(rel, sliceNorm);
    float2 q = rel;
    float cutLine = 0.0;
    float inkSpray = 0.0;
    if (isDying) {
        float sep = (0.011 + deathT * 0.062) * sc;
        q -= sliceNorm * ((side >= 0.0) ? sep : -sep);
        q.y += ((side >= 0.0) ? -deathT * 0.024 : deathT * 0.028) * sc;
        cutLine = smoothstep(0.0024 * sc, 0.0004 * sc, abs(side))
                * (1.0 - smoothstep(0.18, 0.72, deathT))
                * smoothstep(0.072 * sc, 0.012 * sc, abs(dot(rel, sliceDir)));
        float sprayCoord = dot(rel, sliceDir) - deathT * 0.105 * sc;
        inkSpray = smoothstep(0.026 * sc, 0.0, abs(side))
                 * smoothstep(0.0, 0.10 * sc, dot(rel, sliceDir))
                 * exp(-abs(sprayCoord) * 16.0 / sc)
                 * step(0.40, noise(rel * 58.0 / sc))
                 * (1.0 - deathT);
    }

    q = float2(q.x * faceX, q.y) / sc;
    float stride = (!isDying) ? sin(phase) : 0.45;
    float bob = (!isDying) ? abs(cos(phase)) * (isBrute ? 0.003 : 0.0045) : 0.0;

    // Distinct athletic skeletal proportions per archetype
    float lean = isBrute ? 0.012 : isSpear ? 0.014 : 0.032;
    float hipY = (isBrute ? -0.008 : -0.011) + bob;
    float waistY = (isBrute ? 0.012 : 0.009) + bob;
    float chestY = (isBrute ? 0.039 : isSpear ? 0.032 : 0.029) + bob;
    float headR = isBrute ? 0.0125 : 0.0095;

    float2 pelvis = float2(0.0, hipY);
    float2 waist = float2(lean * 0.45, waistY);
    float2 chest = float2(lean, chestY);
    float2 head = float2(lean + (isBrute ? 0.003 : 0.005), chestY + (isBrute ? 0.019 : 0.015));

    float strideX = isBrute ? 0.026 : isSpear ? 0.029 : 0.036;
    float liftA = (!isDying) ? max(cos(phase), 0.0) * 0.006 : 0.0;
    float liftB = (!isDying) ? max(-cos(phase), 0.0) * 0.006 : 0.0;
    float2 fA = float2(strideX * stride, -0.058 + liftA);
    float2 fB = float2(-strideX * stride, -0.058 + liftB);
    float2 kA = lerp(pelvis, fA, 0.48) + float2(isBrute ? 0.010 : 0.014, 0.008 * max(stride, 0.0));
    float2 kB = lerp(pelvis, fB, 0.48) + float2(isBrute ? 0.009 : 0.012, 0.008 * max(-stride, 0.0));

    // Broad sculpted shoulder sockets + articulated two-segment arms
    float2 shF = chest + float2(isBrute ? 0.016 : 0.011, -0.001);
    float2 shB = chest + float2(isBrute ? -0.016 : -0.010, -0.002);
    float2 elF, handF, elB, handB;
    if (isSpear) {
        // Two-handed leveled yari thrust stance
        float poke = sin(phase * 1.35) * 0.006;
        handF = chest + float2(0.031 + poke, -0.010);
        elF = lerp(shF, handF, 0.48) + float2(-0.004, -0.008);
        handB = chest + float2(-0.002 + poke, -0.016);
        elB = lerp(shB, handB, 0.50) + float2(-0.007, -0.007);
    } else if (isBrute) {
        // Heavy forward kanabo windup
        float heave = sin(phase) * 0.006;
        handF = chest + float2(0.032, -0.008 + heave);
        elF = lerp(shF, handF, 0.48) + float2(0.003, -0.011);
        handB = chest + float2(-0.019, -0.018 - heave * 0.5);
        elB = lerp(shB, handB, 0.46) + float2(-0.008, -0.008);
    } else {
        // Shinobi agile twin-dagger crouch
        handF = chest + float2(0.029, -0.008 - 0.005 * stride);
        elF = lerp(shF, handF, 0.46) + float2(-0.005, -0.009);
        handB = chest + float2(-0.027, -0.010 + 0.006 * stride);
        elB = lerp(shB, handB, 0.46) + float2(-0.007, -0.009);
    }

    float legThigh = isBrute ? 0.0105 : isSpear ? 0.0072 : 0.0064;
    float legKnee  = isBrute ? 0.0076 : 0.0050;
    float legAnkle = isBrute ? 0.0062 : 0.0038;
    float armUp    = isBrute ? 0.0086 : 0.0052;
    float armFore  = isBrute ? 0.0074 : 0.0042;
    float armWrist = isBrute ? 0.0056 : 0.0032;

    // Sculpted V-taper athletic torso (broad chest/lats -> cinched waist -> hips)
    float dTorso = sdTaperedSeg(q, waist, chest, isBrute ? 0.0145 : isSpear ? 0.0092 : 0.0078, isBrute ? 0.0230 : isSpear ? 0.0138 : 0.0118);
    dTorso = min(dTorso, sdTaperedSeg(q, pelvis, waist, isBrute ? 0.0155 : isSpear ? 0.0098 : 0.0082, isBrute ? 0.0140 : 0.0084));
    dTorso = min(dTorso, sdTaperedSeg(q, shB, shF, armUp * 0.85, armUp * 0.85));

    float dHead = length(q - head) - headR;
    float d = min(dHead, dTorso);
    // Athletic thighs + sculpted calves + feet
    d = min(d, sdTaperedSeg(q, pelvis + float2(0.004, 0.0), kA, legThigh, legKnee));
    d = min(d, sdTaperedSeg(q, kA, fA, legKnee, legAnkle));
    d = min(d, sdTaperedSeg(q, fA, fA + float2(0.009, 0.0), legAnkle * 0.9, 0.0022));
    d = min(d, sdTaperedSeg(q, pelvis + float2(-0.004, 0.0), kB, legThigh, legKnee));
    d = min(d, sdTaperedSeg(q, kB, fB, legKnee, legAnkle));
    d = min(d, sdTaperedSeg(q, fB, fB + float2(0.009, 0.0), legAnkle * 0.9, 0.0022));
    // Sculpted biceps + armored forearms
    d = min(d, sdTaperedSeg(q, shF, elF, armUp, armFore));
    d = min(d, sdTaperedSeg(q, elF, handF, armFore, armWrist));
    d = min(d, sdTaperedSeg(q, shB, elB, armUp * 0.94, armFore * 0.92));
    d = min(d, sdTaperedSeg(q, elB, handB, armFore * 0.92, armWrist * 0.9));

    float dWeapon = 1e4;
    float dTassel = 1e4;
    float dAccentBand = 1e4;
    float3 accentCol = float3(0.75, 0.14, 0.14);

    if (isBrute) {
        // Sweeping samurai kabuto horns (kuwagata) + layered sode pauldrons + kusazuri tassets
        d = min(d, sdQuad3(q, head + float2(-0.006, 0.010), head + float2(-0.025, 0.025), head + float2(-0.017, 0.044), 0.0038, 0.0007));
        d = min(d, sdQuad3(q, head + float2(0.006, 0.010), head + float2(0.026, 0.023), head + float2(0.019, 0.042), 0.0038, 0.0007));
        d = min(d, sdTriangle(q, head + float2(-0.018, -0.001), head + float2(0.016, -0.002), head + float2(0.0, 0.016)) - 0.0015);
        d = min(d, sdTriangle(q, shB + float2(-0.014, -0.012), shB + float2(0.006, -0.008), shB + float2(0.002, 0.010)) - 0.0025);
        d = min(d, sdTriangle(q, shF + float2(-0.005, -0.008), shF + float2(0.016, -0.012), shF + float2(0.0, 0.010)) - 0.0025);
        d = min(d, sdTriangle(q, pelvis + float2(-0.024, -0.024), pelvis + float2(0.018, -0.020), pelvis + float2(0.0, 0.009)) - 0.0018);
        // Heavy studded iron kanabo war club
        float2 kEnd = handF + float2(0.068, 0.036);
        dWeapon = sdTaperedSeg(q, handF - float2(0.014, 0.007), kEnd, 0.0028, 0.0076);
        // Iron studs glint silhouette along club tip
        dWeapon = min(dWeapon, length(q - lerp(handF, kEnd, 0.72) - float2(-0.004, 0.008)) - 0.0022);
        dWeapon = min(dWeapon, length(q - lerp(handF, kEnd, 0.88) - float2(0.004, -0.008)) - 0.0022);
        accentCol = float3(0.92, 0.36, 0.14);
    } else if (isSpear) {
        // Ashigaru conical jingasa war helmet + shoulder guard + hip armor skirt
        float jW = 0.033;
        float jBase = head.y + 0.003;
        float jApex = head.y + 0.018;
        float dxJ = abs(q.x - (head.x + 0.001));
        float jProf = jBase + (jApex - jBase) * pow(saturate(1.0 - dxJ / jW), 1.25);
        float dJing = 1e4;
        if (dxJ <= jW + 0.003 && q.y >= jBase - 0.003 && q.y <= jApex + 0.003) {
            dJing = max(q.y - jProf, (jBase - 0.001) - q.y);
        }
        d = min(d, dJing);
        d = min(d, sdTriangle(q, pelvis + float2(-0.019, -0.019), pelvis + float2(0.014, -0.016), pelvis + float2(0.0, 0.007)) - 0.001);
        d = min(d, sdTriangle(q, shB + float2(-0.009, -0.008), shB + float2(0.006, -0.006), shB + float2(0.0, 0.008)) - 0.0012);
        // Subtle brass/amber jingasa emblem band
        dAccentBand = sdSegment(q, float2(head.x - 0.014, jBase + 0.003), float2(head.x + 0.015, jBase + 0.003)) - 0.0012;
        // Long two-handed yari spear + gleaming leaf spearhead + crimson tassel
        float2 spDir = normalize(float2(0.985, 0.17));
        float2 spTail = handB - spDir * 0.044;
        float2 spCollar = handF + spDir * 0.088;
        float2 spTip = spCollar + spDir * 0.028;
        float2 spNorm = float2(-spDir.y, spDir.x);
        dWeapon = sdTaperedSeg(q, spTail, spCollar, 0.0016, 0.0018);
        dWeapon = min(dWeapon, sdTriangle(q, spCollar - spNorm * 0.0042, spCollar + spNorm * 0.0042, spTip));
        // Waving crimson tassel hanging beneath spear collar
        float tasWave = sin(t * 7.5 + phase) * 0.005;
        dTassel = sdQuad3(q, spCollar - spDir * 0.004, spCollar + float2(-0.008, -0.014 + tasWave * 0.4), spCollar + float2(-0.016, -0.028 + tasWave), 0.0028, 0.0010);
        accentCol = float3(0.84, 0.11, 0.14);
    } else {
        // Shinobi Runner: hood wrap, forked fluttering hachimaki tails & twin curved tanto
        float2 b0 = head + float2(-0.008, 0.003);
        float w1 = sin(phase * 1.4 + t * 5.0) * 0.005;
        float w2 = sin(phase * 1.4 + t * 5.0 - 1.4) * 0.008;
        dTassel = min(
            sdQuad3(q, b0, b0 + float2(-0.022, 0.001 + w1), b0 + float2(-0.044, -0.004 + w2), 0.0022, 0.0005),
            sdQuad3(q, b0 + float2(0.0, -0.002), b0 + float2(-0.018, -0.007 + w1 * 0.7), b0 + float2(-0.036, -0.015 + w2 * 0.8), 0.0018, 0.0004)
        );
        // Subtle hooded shoulder mantle silhouette
        d = min(d, sdTriangle(q, chest + float2(-0.008, 0.003), chest + float2(-0.024, -0.016), chest + float2(0.004, -0.012)));
        // Twin curved tanto daggers (forward + reverse grip)
        float2 tipF = handF + float2(0.034, 0.010);
        float2 tipB = handB + float2(-0.026, -0.014);
        dWeapon = sdQuad3(q, handF, lerp(handF, tipF, 0.52) + float2(-0.002, 0.004), tipF, 0.0016, 0.0003);
        dWeapon = min(dWeapon, sdQuad3(q, handB, lerp(handB, tipB, 0.50) + float2(0.002, 0.003), tipB, 0.0014, 0.0003));
        accentCol = float3(0.76, 0.09, 0.14);
    }

    float bodyMask = smoothstep(0.0011, -0.0005, d) * alpha;
    // Ultra-fast single-pass top-edge moonlight rim (zero extra SDF evaluations!)
    float headRim = smoothstep(0.0018, 0.0, abs(dHead)) * smoothstep(0.001, 0.008, q.y - head.y) * alpha;
    float shoulderRim = smoothstep(0.0016, 0.0, abs(dTorso)) * smoothstep(0.012, 0.029, q.y - pelvis.y) * alpha;
    float weaponMask = smoothstep(0.0010, -0.0003, dWeapon) * alpha;
    float tasselMask = smoothstep(0.0011, -0.0003, dTassel) * alpha;
    float bandMask = smoothstep(0.0010, -0.0003, dAccentBand) * alpha;
    float eye = smoothstep(0.0022, 0.0006, length(q - (head + float2(0.0052, 0.0012)))) * alpha;

    float telegraph = saturate(meta.w);
    float3 rimCol = lerp(float3(0.70, 0.76, 0.86), float3(1.04, 1.04, 1.12), lightning * 0.65);
    col = lerp(col, accentCol * (0.90 + 0.25 * lightning), tasselMask);
    col = lerp(col, float3(0.008, 0.010, 0.016), bodyMask);
    col = lerp(col, float3(0.76, 0.56, 0.26), bandMask * 0.85);
    col += rimCol * saturate(headRim + shoulderRim * 0.72) * 0.85;
    col = lerp(col, lerp(float3(0.56, 0.62, 0.72), float3(1.16, 0.90, 0.62), telegraph * 0.88), weaponMask);
    float3 eyeCol = isBrute ? float3(1.22, 0.44, 0.14) : isSpear ? float3(1.12, 0.78, 0.28) : float3(0.98, 0.18, 0.22);
    col += eyeCol * eye;
    col += float3(1.24, 1.08, 0.98) * cutLine * 1.18;
    col = lerp(col, float3(0.64, 0.05, 0.08), inkSpray * 0.88);
}

void drawHero(float2 p, float t, float lightning, inout float3 col) {
    float sc = 1.66;
    float2 rel = p - hero.xy;
    float facing = hero.z;
    float dash = saturate(hero.w);
    float swing = saturate(hero_anim.x);
    float bladeAng = hero_anim.y;
    float frenzy = saturate(hero_anim.z);

    float2 sp = float2(rel.x, (rel.y + 0.064 * sc) * 3.8);
    col *= (1.0 - exp(-dot(sp, sp) / (0.0025 * sc * sc)) * 0.68);
    if (abs(rel.x) > 0.39 || abs(rel.y) > 0.39) return;

    float faceX = (cos(facing) >= 0.0) ? 1.0 : -1.0;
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

    // Sculpted athletic shoulders
    float2 shF = chest + float2(0.013, 0.000);
    float2 shB = chest + float2(-0.013, -0.001);

    // Attached flowing double-tail vermilion scarf + waist obi sash ribbon
    float2 collar = chest + float2(0.0, 0.004);
    float dCollar = sdSegment(q, collar + float2(-0.013, 0.001), collar + float2(0.013, -0.001)) - 0.0045;
    float sLen = lerp(0.082, 0.145, frenzy * 0.6 + dash * 0.4);
    float wSpd = lerp(5.6, 14.0, frenzy);
    float dScarf = min(
        dCollar,
        min(sdQuad3(q, collar + float2(-0.005, 0.001), collar + float2(-sLen * 0.45, -0.002 + sin(t * wSpd) * 0.011), collar + float2(-sLen, -0.012 + sin(t * wSpd - 1.8) * 0.020), 0.0048, 0.0010),
            sdQuad3(q, collar + float2(-0.006, -0.002), collar + float2(-sLen * 0.36, -0.011 + sin(t * wSpd - 0.7) * 0.009), collar + float2(-sLen * 0.78, -0.024 + sin(t * wSpd - 2.3) * 0.015), 0.0036, 0.0008))
    );
    float dObi = sdSegment(q, waist + float2(-0.010, 0.0), waist + float2(0.010, -0.001)) - 0.0038;
    float dObiTail = sdQuad3(q, waist + float2(-0.008, -0.001), waist + float2(-0.024 - dash * 0.010, -0.010 + sin(t * wSpd - 0.4) * 0.005), waist + float2(-0.042 - dash * 0.018, -0.022 + sin(t * wSpd - 1.5) * 0.008), 0.0026, 0.0008);
    float3 scarfCol = float3(0.84, 0.07, 0.10) * (0.94 + 0.28 * lightning);
    col = lerp(col, scarfCol, smoothstep(0.0012, -0.0004, min(dScarf, dObiTail)));

    // Katana in world space
    float2 bDir = float2(cos(bladeAng), sin(bladeAng));
    float2 bNorm = float2(-bDir.y, bDir.x);
    float2 gripW = hero.xy + float2(faceX * (chest.x + 0.023), chest.y - 0.011) * sc;
    float2 pommelW = gripW - bDir * (0.033 * sc);
    float2 tipW = gripW + bDir * ((0.132 + frenzy * 0.014) * sc);
    float2 midW = lerp(gripW, tipW, 0.56) + bNorm * (0.0085 * sc);
    float dBlade = sdQuad3(p, gripW, midW, tipW, 0.0022 * sc, 0.0004 * sc);
    float dHilt = sdSegment(p, pommelW, gripW) - 0.0022 * sc;
    float dGuard = sdSegment(p, gripW - bNorm * 0.0090 * sc, gripW + bNorm * 0.0090 * sc) - 0.0016 * sc;

    float2 handF = float2((gripW.x - hero.x) * faceX, gripW.y - hero.y) / sc;
    float2 elbowF = lerp(shF, handF, 0.52) + float2(0.004, -0.011);
    float2 handB = chest + float2(-0.020 - dash * 0.008, -0.016 + 0.004 * swing);
    float2 elbowB = lerp(shB, handB, 0.50) + float2(-0.007, -0.008);

    // Sculpted athletic Ronin torso, pleated hakama, armored kote & flowing haori mantle
    float dTorso = sdTaperedSeg(q, waist, chest, 0.0086, 0.0142);
    dTorso = min(dTorso, sdTaperedSeg(q, pelvis, waist, 0.0102, 0.0086));
    dTorso = min(dTorso, sdTaperedSeg(q, shB, shF, 0.0052, 0.0052));
    // Layered sode shoulder guard plates
    dTorso = min(dTorso, sdTriangle(q, shB + float2(-0.010, -0.009), shB + float2(0.006, -0.006), shB + float2(0.0, 0.009)) - 0.0012);
    dTorso = min(dTorso, sdTriangle(q, shF + float2(-0.005, -0.006), shF + float2(0.011, -0.009), shF + float2(0.0, 0.009)) - 0.0010);

    float d = min(length(q - head) - 0.0112, dTorso);
    // Fuller pleated hakama skirts fluttering with dash
    float hemWave = sin(t * 6.4) * 0.003;
    d = min(d, sdTriangle(q, pelvis + float2(-0.036 - dash * 0.014, -0.028 + hemWave), pelvis + float2(0.016, -0.020), pelvis + float2(0.004, 0.011)) - 0.0016);
    d = min(d, sdTriangle(q, pelvis + float2(-0.012, -0.023), pelvis + float2(0.028 + dash * 0.008, -0.029 - hemWave * 0.7), pelvis + float2(0.006, 0.008)) - 0.0010);
    // Dramatic windswept haori coat tails behind shoulders
    float cloakWave = sin(t * 7.2) * 0.005;
    d = min(d, sdTriangle(q, chest + float2(-0.005, 0.002), chest + float2(-0.044 - dash * 0.018, -0.032 + cloakWave), chest + float2(-0.012, -0.040)));
    // Athletic legs + shin suneate greaves
    d = min(d, sdTaperedSeg(q, pelvis + float2(0.005, 0.0), kF, 0.0076, 0.0054));
    d = min(d, sdTaperedSeg(q, kF, fF, 0.0054, 0.0040));
    d = min(d, sdTaperedSeg(q, fF, fF + float2(0.011, 0.0), 0.0038, 0.0022));
    d = min(d, sdTaperedSeg(q, pelvis + float2(-0.005, 0.0), kB, 0.0076, 0.0054));
    d = min(d, sdTaperedSeg(q, kB, fB, 0.0054, 0.0040));
    d = min(d, sdTaperedSeg(q, fB, fB + float2(0.010, 0.0), 0.0038, 0.0022));
    // Sculpted arms w/ armored kote forearm bracers
    d = min(d, sdTaperedSeg(q, shF, elbowF, 0.0058, 0.0046));
    d = min(d, sdTaperedSeg(q, elbowF, handF, 0.0048, 0.0036));
    d = min(d, sdTaperedSeg(q, shB, elbowB, 0.0054, 0.0042));
    d = min(d, sdTaperedSeg(q, elbowB, handB, 0.0044, 0.0034));

    // Sleek authentic low-profile Ronin Kasa hat
    float hatW = 0.056;
    float hatBaseY = head.y + 0.0025;
    float hatApexY = head.y + 0.025;
    float dxH = abs(q.x - (head.x + 0.001));
    float hatProfile = hatBaseY + (hatApexY - hatBaseY) * pow(saturate(1.0 - dxH / hatW), 1.32);
    float dHat = 1e4;
    if (dxH <= hatW + 0.004 && q.y >= hatBaseY - 0.004 && q.y <= hatApexY + 0.004) {
        dHat = max(q.y - hatProfile, (hatBaseY - 0.0005) - q.y);
    }
    dHat = min(dHat, sdQuad3(q, float2(head.x - hatW, hatBaseY), float2(head.x + 0.001, hatApexY + 0.0018), float2(head.x + hatW, hatBaseY), 0.0013, 0.0013));

    float bodyMask = smoothstep(0.0011, -0.0004, min(d, dHat));
    // Ultra-fast single-pass analytical moonlight rim ONLY on kasa hat crown & upper shoulders!
    float hatRim = smoothstep(0.0019, 0.0, abs(q.y - hatProfile)) * step(dxH, hatW * 0.96);
    float shoulderRim = smoothstep(0.0016, 0.0, abs(dTorso)) * smoothstep(0.016, 0.033, q.y - pelvis.y) * step(q.y, hatBaseY);
    float3 rimCol = lerp(float3(0.86, 0.90, 0.96), float3(1.14, 1.10, 1.06), lightning * 0.65);

    col = lerp(col, float3(0.007, 0.009, 0.014), bodyMask);
    col = lerp(col, scarfCol * 1.08, smoothstep(0.0010, -0.0003, min(dCollar, dObi)));
    col += rimCol * saturate(hatRim * 1.08 + shoulderRim * 0.62);

    // Polished razor steel katana w/ ornate warm brass tsuba guard
    col = lerp(col, float3(0.11, 0.08, 0.08), smoothstep(0.0011 * sc, -0.0003 * sc, dHilt));
    col = lerp(col, float3(0.76, 0.56, 0.24), smoothstep(0.0011 * sc, -0.0003 * sc, dGuard));
    col = lerp(col, lerp(float3(0.82, 0.88, 0.96), float3(1.24, 1.20, 1.14), max(frenzy, swing)), smoothstep(0.0010 * sc, -0.0003 * sc, dBlade));

    // Crisp eye slit glint under kasa shadow
    col += lerp(float3(0.98, 0.16, 0.20), float3(1.18, 0.96, 0.72), frenzy * 0.45)
         * smoothstep(0.0022, 0.0006, length(q - (head + float2(0.0060, -0.0018))))
         * (0.64 + 0.36 * frenzy);
}

float3 acesToneMap(float3 x) {
    return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4));
}

// ---------------------------------------------------------------------------
// Entry Point
// ---------------------------------------------------------------------------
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
        p -= (dH / dist) * wave * 0.012;
    }

    float3 col = (p.y >= HORIZON_Y)
        ? renderSky(p, t, lightning, frenzy, audio.x)
        : renderFloor(p, t, lightning, frenzy);

    float rainFar = rainStreak(p, t, 88.0, 7.5, 5.2, 0.30, 1.9);
    col += float3(0.48, 0.54, 0.64) * rainFar * 0.18;
    col = lerp(col, float3(0.44, 0.05, 0.07), driftingPetal(p, t, 7.2, 0.32, 4.1) * 0.75);

    [loop]
    for (int i = 0; i < 16; ++i) {
        drawEnemy(p, enemies[i], enemy_meta[i], t, lightning, col);
    }

    drawHero(p, t, lightning, col);

    float3 slashSum = float3(0.0, 0.0, 0.0);
    float floorGlow = 0.0;
    [loop]
    for (int j = 0; j < 8; ++j) {
        slashSum += evalSlash(p, slashes[j], slash_meta[j], t, floorGlow);
    }
    col += slashSum + float3(0.75, 0.08, 0.11) * saturate(floorGlow);

    float3 sparkSum = float3(0.0, 0.0, 0.0);
    [loop]
    for (int k = 0; k < 12; ++k) {
        sparkSum += evalSpark(p, sparks[k]);
    }
    col += sparkSum;

    float rainNear = rainStreak(p, t, 54.0, 4.2, 7.8, 0.26, 7.4);
    col += lerp(float3(0.62, 0.68, 0.80), float3(0.95, 0.98, 1.05), lightning) * rainNear * 0.34;
    col = lerp(col, float3(0.66, 0.07, 0.09), driftingPetal(p, t, 4.4, 0.58 + frenzy * 0.42, 11.7) * 0.86);

    if (mouse.w > 0.5 && cursor_state.z > 0.05) {
        col += float3(0.95, 0.92, 0.88) * smoothstep(0.015, 0.0, length(p - cursor_state.xy)) * cursor_state.z * 0.38;
    }

    col = lerp(col, float3(0.92, 0.90, 0.86), impactFlash * 0.14);
    col *= lerp(0.60, 1.0, 1.0 - smoothstep(0.44, 0.99, length(float2((uv.x - 0.5) * 1.12, (uv.y - 0.5) * 1.24))));
    col = acesToneMap(col * tint.rgb);
    float grain = (hash21(uv * viewport.xy + frac(t) * 100.0) - 0.5) / 255.0;
    return float4(saturate(col + grain), 1.0);
}
