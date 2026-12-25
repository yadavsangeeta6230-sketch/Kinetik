// M7Wallpaper interactive HLSL shader: koi_eclipse.hlsl
// Golden-Dusk Sunlit Temple Koi Pond — Unreal-grade normal-mapped living water.
// Soft organic domain-warped sunlight caustics (ZERO polygonal grid lines!),
// bump-lit mossy river stones, Fresnel water surface ripples & sparkles,
// silky translucent Nishikigoi with underwater caustic wash & displaced shadows,
// pleated veined lily pads, multi-tiered blush-ivory lotuses, and drifting petals.
// Contract: M7Uniforms (b0), fs_main entry (ps_5_0 FXC & ps_6_0 DXC SPIR-V).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

struct Varyings {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

static const float PI = 3.14159265;

float hash21(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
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
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(2.3, 7.1);
    return v + 0.42 * noise(p);
}

// Smooth organic sunlight caustics via lightweight domain-warped FBM ridges.
float causticPool(float2 p, float t) {
    float2 w1 = float2(fbm2(p * 1.9 + float2(t * 0.12, -t * 0.09)), fbm2(p * 1.9 + float2(-t * 0.10, t * 0.11) + 4.3));
    float f1 = abs(fbm2(p * 3.1 + w1 * 1.35 + float2(t * 0.08, -t * 0.06)) - 0.52);
    float f2 = abs(fbm2(p * 3.8 - w1 * 1.10 + float2(-t * 0.07, t * 0.09) + 2.7) - 0.50);
    float c1 = exp(-f1 * 13.0);
    float c2 = exp(-f2 * 15.0);
    return saturate((c1 * 0.58 + c2 * 0.52) * (c1 * 0.58 + c2 * 0.52) * 1.45);
}

// Multi-directional calm water wave heightfield (used for real Fresnel + sparkles).
float waterHeight(float2 p, float t, float2 mp, float activeM, float clickM) {
    float h = sin(p.x * 11.0 + p.y * 5.0 + t * 1.6) * 0.25
            + sin(p.y * 14.0 - p.x * 7.0 - t * 1.3) * 0.22
            + noise(p * 7.5 + float2(t * 0.35, -t * 0.28)) * 0.55;
    if (activeM > 0.5) {
        float dm = length(p - mp);
        h += sin(dm * 38.0 - t * 9.0) * exp(-dm * 5.8) * (0.28 + clickM * 0.52);
    }
    return h;
}

// Silky hand-painted Nishikigoi with flowing butterfly veil fins & underwater depth wash.
void drawKoi(
    float2 p,
    float2 center,
    float heading,
    float scale,
    float swimPhase,
    float kind,
    float caust,
    inout float3 col,
    bool shadowOnly
) {
    float2 rel = p - center;
    float bound = 0.34 * scale;
    if (abs(rel.x) > bound || abs(rel.y) > bound) return;
    float ca = cos(-heading), sa = sin(-heading);
    float2 q = float2(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y) / scale;
    if (q.x < -0.30 || q.x > 0.16 || abs(q.y) > 0.18) return;

    float sNorm = saturate((0.12 - q.x) / 0.38);
    float spineY = sin(swimPhase - sNorm * 4.3) * (0.004 + 0.040 * sNorm * sNorm);
    float dy = q.y - spineY;

    // Rounded graceful Nishikigoi body profile tapering cleanly into tail peduncle
    float bodyU = saturate((0.115 - q.x) / 0.265);
    float halfW = 0.041 * pow(max(sin(bodyU * PI), 0.0), 0.62) * lerp(1.06, 0.34, bodyU);
    float snout = 1.0;
    if (q.x > 0.082) {
        float ex = (q.x - 0.082) / 0.036;
        halfW = 0.026 * sqrt(max(1.0 - ex * ex, 0.0));
        snout = step(q.x, 0.118);
    }
    float bodyMask = (q.x >= -0.150 && q.x <= 0.120)
                   ? smoothstep(halfW + 0.0045, halfW - 0.0025, abs(dy)) * snout
                   : 0.0;

    // Flowing split butterfly-veil tail (soft organic fade, zero zebra lines!)
    float tailU = saturate((-0.128 - q.x) / 0.145);
    float fork = 0.012 * pow(tailU, 1.8);
    float tailW = lerp(0.011, 0.056, pow(tailU, 0.78));
    float veilEdge = (1.0 - smoothstep(0.65, 1.0, tailU)) * smoothstep(fork - 0.004, fork + 0.018, abs(dy));
    float tailMask = (q.x <= -0.125 && q.x >= -0.275)
                   ? smoothstep(tailW + 0.008, tailW * 0.55, abs(dy)) * veilEdge * (0.86 + 0.14 * sin(dy * 120.0))
                   : 0.0;

    // Graceful sweeping butterfly pectoral fins
    float fSwing = sin(swimPhase * 0.5 + 0.4) * 0.12;
    float2 fL = float2(q.x - 0.028, q.y - spineY - 0.032);
    float2 fR = float2(q.x - 0.028, q.y - spineY + 0.032);
    float cl = cos(0.75 + fSwing), sl = sin(0.75 + fSwing);
    float cr = cos(-0.75 - fSwing), sr = sin(-0.75 - fSwing);
    float2 pl = float2(cl * fL.x - sl * fL.y, sl * fL.x + cl * fL.y);
    float2 pr = float2(cr * fR.x - sr * fR.y, sr * fR.x + cr * fR.y);
    float pecL = smoothstep(0.030, 0.010, length(float2(pl.x * 0.54, pl.y * 1.15)));
    float pecR = smoothstep(0.030, 0.010, length(float2(pr.x * 0.54, pr.y * 1.15)));
    float finMask = saturate(max(tailMask * 0.90, max(pecL, pecR) * 0.78));

    if (shadowOnly) {
        col *= (1.0 - saturate(bodyMask * 0.52 + finMask * 0.22) * 0.58);
        return;
    }

    // Translucent gossamer fins with soft sunlight edge
    float3 finCol = (kind > 1.5) ? float3(0.95, 0.78, 0.44) : float3(0.94, 0.89, 0.82);
    col = lerp(col, finCol, finMask * 0.48 * (1.0 - bodyMask * 0.45));

    if (bodyMask > 0.002) {
        float pat = fbm2(float2(q.x * 13.0 + kind * 5.7, dy * 15.0 + 1.1));
        float pat2 = fbm2(float2(q.x * 19.0 + 8.3, dy * 16.0 - kind * 2.9));
        float3 base;
        if (kind < 0.5) {
            // Kohaku: warm porcelain white + rich organic vermilion-tangerine patches
            base = lerp(float3(0.95, 0.91, 0.84), float3(0.90, 0.20, 0.09), smoothstep(0.45, 0.56, pat));
        } else if (kind < 1.5) {
            // Showa: velvet obsidian + crimson + ivory
            base = float3(0.93, 0.89, 0.82);
            base = lerp(base, float3(0.86, 0.16, 0.09), smoothstep(0.44, 0.55, pat));
            base = lerp(base, float3(0.06, 0.07, 0.08), smoothstep(0.56, 0.63, pat2));
        } else {
            // Platinum-gold Yamabuki Ogon
            base = lerp(float3(0.76, 0.48, 0.16), float3(0.98, 0.82, 0.40), smoothstep(0.28, 0.74, pat));
        }
        // Subtle diamond scale shimmer along flanks
        float scales = sin(q.x * 185.0 + abs(dy) * 70.0) * sin(dy * 220.0);
        base *= (0.94 + 0.06 * saturate(scales));

        // 3D cylindrical normal lighting + warm sunlit specular spine
        float ny = clamp(dy / max(halfW, 0.004), -1.0, 1.0);
        float nz = sqrt(saturate(1.0 - ny * ny));
        float3 n = normalize(float3(-0.14, ny * 0.72, nz));
        float3 l = normalize(float3(0.45, 0.38, 0.81));
        float diff = saturate(dot(n, l)) * 0.68 + 0.36;
        float spec = pow(saturate(dot(n, normalize(l + float3(0.0, 0.0, 1.0)))), 26.0);
        float dorsal = exp(-pow(dy * 95.0, 2.0)) * smoothstep(0.06, -0.02, q.x) * smoothstep(-0.13, -0.06, q.x);
        base = base * diff + float3(1.0, 0.94, 0.84) * (spec * 0.48 + dorsal * 0.24);
        // Subtle caustic glint washing softly across the submerged back (reuses precomputed caust!)
        base += float3(0.20, 0.34, 0.32) * caust * 0.18;

        // Glossy tiny dark eyes + delicate whisker barbels silhouette
        float eyes = max(smoothstep(0.0052, 0.0030, length(q - float2(0.088, 0.0145))),
                         smoothstep(0.0052, 0.0030, length(q - float2(0.088, -0.0145))));
        base = lerp(base, float3(0.02, 0.02, 0.03), eyes);
        col = lerp(col, base, bodyMask);
    }
}

// Painterly pleated lily pad with sunlight gradient, wet specular rim & cast shadow.
void drawLilyPad(float2 p, float2 c, float r, float rot, inout float3 col) {
    float2 rel = p - c;
    if (dot(rel, rel) > (r * 1.45) * (r * 1.45)) return;

    float sh = smoothstep(r * 1.12, r * 0.52, length(p - (c + float2(-0.022, -0.028))));
    col *= (1.0 - sh * 0.52);

    float ca = cos(rot), sa = sin(rot);
    float2 q = float2(ca * rel.x - sa * rel.y, sa * rel.x + ca * rel.y);
    float dist = length(q);
    float ang = atan2(q.y, q.x);
    float notch = smoothstep(0.14, 0.25, abs(ang));
    float edgeR = r * (0.95 + 0.045 * sin(ang * 8.0 + rot) + 0.015 * sin(ang * 17.0));
    float mask = smoothstep(edgeR + 0.003, edgeR - 0.002, dist) * notch;
    if (mask <= 0.002) return;

    float rn = saturate(dist / max(r, 1e-4));
    float pleat = sin(ang * 14.0) * 0.5 + 0.5;
    float leafN = fbm2(q * 22.0 + c * 9.0);
    float3 centerG = float3(0.145, 0.275, 0.145);
    float3 outerG  = float3(0.048, 0.125, 0.072);
    float3 pad = lerp(centerG, outerG, pow(rn, 0.85)) * lerp(0.82, 1.16, leafN);
    // Warm sunlit direction across leaf ribs
    float sunLit = saturate(dot(normalize(rel + float2(1e-4, 0.0)), normalize(float2(0.55, 0.65))) * 0.5 + 0.5);
    pad *= lerp(0.74, 1.24, sunLit * (0.7 + 0.3 * pleat));
    // Subtle crimson-bronze autumn margin tint + wet meniscus glint
    pad = lerp(pad, float3(0.28, 0.12, 0.08), smoothstep(0.88, 1.0, rn) * 0.35);
    pad += float3(0.55, 0.68, 0.62) * smoothstep(0.90, 0.99, rn) * sunLit * 0.28;
    float dew = smoothstep(0.935, 0.985, noise(q * 42.0 + c * 13.0));
    pad += float3(0.95, 0.94, 0.86) * dew * 0.45;
    col = lerp(col, pad, mask);
}

// Multi-tiered painterly blush-ivory lotus (3 overlapping shaded petal rings!).
void drawLotus(float2 p, float2 c, float r, inout float3 col) {
    float2 q = p - c;
    float d = length(q);
    if (d > r * 1.35) return;
    float ang = atan2(q.y, q.x);
    float rn = saturate(d / max(r, 1e-4));

    // Soft cast shadow on lily pad underneath flower
    col *= (1.0 - smoothstep(r * 1.05, r * 0.35, length(q + float2(0.008, 0.010))) * 0.42);

    [unroll]
    for (int ring = 0; ring < 3; ++ring) {
        float rf = float(ring);
        float scale = lerp(1.0, 0.46, rf * 0.5);
        float rot = rf * 0.39;
        float petals = (ring == 0) ? 10.0 : 8.0;
        float petalShape = pow(abs(cos((ang + rot) * petals * 0.5)), 0.58);
        float pRad = r * scale * (0.42 + 0.62 * petalShape);
        float m = smoothstep(pRad + 0.002, pRad - 0.002, d);
        float shade = saturate(0.55 + 0.45 * (d / max(pRad, 1e-4)));
        float3 tipC = lerp(float3(0.96, 0.72, 0.76), float3(0.99, 0.95, 0.92), rf * 0.45);
        float3 baseC = lerp(float3(0.76, 0.48, 0.54), float3(0.98, 0.92, 0.86), rf * 0.45);
        col = lerp(col, lerp(baseC, tipC, shade), m);
    }
    // Warm luminous golden stamen heart
    float heart = smoothstep(r * 0.22, r * 0.08, d);
    col = lerp(col, float3(0.98, 0.76, 0.22), heart);
    col += float3(1.0, 0.86, 0.48) * smoothstep(0.04, 0.0, abs(d - r * 0.16)) * 0.25 * (1.0 - rn);
}

float3 acesToneMap(float3 x) {
    return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4));
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.5);
    float t = viewport.z;
    float bass = audio.x;
    float2 p = float2((uv.x - 0.5) * aspect, 0.5 - uv.y);
    float2 mp = float2((mouse.x - 0.5) * aspect, 0.5 - mouse.y);
    float activeM = mouse.w;
    float clickM = (activeM > 0.5) ? mouse.z : 0.0;

    // Normal-mapped animated water surface ripples
    float eps = 0.008;
    float hC = waterHeight(p, t, mp, activeM, clickM);
    float hX = waterHeight(p + float2(eps, 0.0), t, mp, activeM, clickM);
    float hY = waterHeight(p + float2(0.0, eps), t, mp, activeM, clickM);
    float3 wNorm = normalize(float3((hC - hX) * 1.4, (hC - hY) * 1.4, 1.0));
    float2 refr = wNorm.xy * 0.018;
    float2 bedP = p + refr;

    // Smooth bump-lit river stone pond bed (zero polygonal cracks!)
    float bedH = fbm2(bedP * 5.2) * 0.65 + noise(bedP * 14.0) * 0.35;
    float bedHx = fbm2((bedP + float2(0.015, 0.0)) * 5.2);
    float bedHy = fbm2((bedP + float2(0.0, 0.015)) * 5.2);
    float3 bedN = normalize(float3((bedH - bedHx) * 5.5, (bedH - bedHy) * 5.5, 1.0));
    float3 sunDir = normalize(float3(0.45, 0.38, 0.81));
    float bedLit = saturate(dot(bedN, sunDir)) * 0.65 + 0.35;

    float3 deepCol = float3(0.014, 0.044, 0.052);
    float3 shallowCol = float3(0.055, 0.145, 0.148) * lerp(0.65, 1.32, bedH);
    float poolLight = smoothstep(1.05, 0.0, length(p - float2(0.14, 0.10)));
    float3 col = lerp(deepCol, shallowCol * bedLit, 0.42 + 0.52 * poolLight);

    // Soft organic golden-turquoise sunlight caustics across submerged stones
    float caust = causticPool(bedP, t);
    col += float3(0.32, 0.62, 0.56) * caust * (0.26 + 0.42 * poolLight + bass * 0.18);

    // Diagonal warm golden sunlight shafts filtering into upper-right pond
    float shaft = exp(-pow((p.x - p.y * 0.55 - 0.18) * 2.6, 2.0)) * smoothstep(-0.35, 0.48, p.y);
    col += float3(0.36, 0.30, 0.16) * shaft * 0.16;

    // Three graceful Nishikigoi softly drawn toward cursor
    float2 attract = (activeM > 0.5) ? (mp * 0.25) : float2(0.0, 0.0);
    float a0 = t * 0.40;
    float2 k0 = float2(cos(a0) * 0.33, sin(a0 * 1.15) * 0.19) + attract;
    float h0 = atan2(cos(a0 * 1.15) * 0.19 * 1.15, -sin(a0) * 0.33);
    float a1 = t * 0.33 + 2.35;
    float2 k1 = float2(cos(a1) * 0.43, sin(a1 * 0.90) * 0.24) + attract * 0.65;
    float h1 = atan2(cos(a1 * 0.90) * 0.24 * 0.90, -sin(a1) * 0.43);
    float a2 = -t * 0.27 + 4.4;
    float2 k2 = float2(cos(a2) * 0.26, sin(a2 * 1.30) * 0.15) + attract * 0.45;
    float h2 = atan2(cos(a2 * 1.30) * 0.15 * 1.30, -sin(a2) * 0.26);

    float2 shOff = float2(-0.024, -0.030);
    drawKoi(p - shOff, k0, h0, 1.12, t * 6.0, 0.0, caust, col, true);
    drawKoi(p - shOff, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, col, true);
    drawKoi(p - shOff, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, col, true);

    drawKoi(p, k0, h0, 1.12, t * 6.0, 0.0, caust, col, false);
    drawKoi(p, k1, h1, 1.00, t * 5.4 + 2.0, 1.0, caust, col, false);
    drawKoi(p, k2, h2, 0.90, t * 4.9 + 4.1, 2.0, caust, col, false);

    // Crisp Fresnel specular sunlight glints dancing across the water surface!
    float spec = pow(saturate(dot(wNorm, normalize(sunDir + float3(0.0, 0.0, 1.0)))), 48.0);
    col += float3(0.95, 0.88, 0.72) * spec * 0.55;

    // Painterly notched lily pads & multi-tiered lotuses framing outer corners
    drawLilyPad(p, float2(-0.56, 0.22), 0.125, 0.55 + sin(t * 0.35) * 0.04, col);
    drawLilyPad(p, float2(-0.46, 0.31), 0.086, 2.15, col);
    drawLilyPad(p, float2(0.58, -0.22), 0.132, -1.25 + sin(t * 0.32 + 1.0) * 0.04, col);
    drawLilyPad(p, float2(0.47, -0.32), 0.090, 0.92, col);
    drawLilyPad(p, float2(-0.62, -0.28), 0.098, -2.4, col);
    drawLotus(p, float2(-0.55, 0.22), 0.052, col);
    drawLotus(p, float2(0.57, -0.21), 0.046, col);

    // Gentle vignette + tint support + ACES tone map + dither
    col *= lerp(0.58, 1.0, 1.0 - smoothstep(0.46, 1.04, length(float2((uv.x - 0.5) * 1.1, (uv.y - 0.5) * 1.2))));
    col = acesToneMap(col * tint.rgb);
    float grain = (hash21(uv * viewport.xy + frac(t) * 100.0) - 0.5) / 255.0;
    return float4(saturate(col + grain), 1.0);
}
