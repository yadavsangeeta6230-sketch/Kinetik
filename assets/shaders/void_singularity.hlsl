// Kinetik Wall v2.0 HLSL shader: void_singularity.hlsl
// Minimal Gargantua Relativistic Black Hole — warm amber accretion disk,
// clean Einstein photon ring, Doppler glow, and subtle lensed starfield.
cbuffer M7Uniforms : register(b0) {
    float4 viewport;
    float4 tint;
    float4 audio;
    float4 geometry;
    float4 mouse;
};
struct Varyings { float4 position : SV_Position; float2 uv : TEXCOORD0; };
float sqr(float x) { return x * x; }
float hash21(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash21(i), hash21(i + float2(1, 0)), u.x), lerp(hash21(i + float2(0, 1)), hash21(i + float2(1, 1)), u.x), u.y);
}
float fbm(float2 p) {
    float v = 0.55 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(2.3, 4.1);
    v += 0.30 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(7.1, 1.9);
    return v + 0.15 * noise(p);
}
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }
float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z * 0.35;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.04 : float2(0.0, 0.0);
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y) - par;

    // Gentle tilt for cinematic perspective
    float ca = cos(0.16), sa = sin(0.16);
    float2 q = float2(ca * p.x - sa * p.y, sa * p.x + ca * p.y);
    float r = length(q);
    float holeR = 0.165 + audio.x * 0.008;

    // Subtle deep-space background with gravitational star lensing
    float2 lensUv = q * (1.0 - 0.032 / max(r * r, 0.035));
    float3 col = float3(0.010, 0.009, 0.012);
    float2 scell = floor(lensUv * 95.0);
    float srnd = hash21(scell);
    if (srnd > 0.985) {
        float sd = length(frac(lensUv * 95.0) - 0.5);
        col += float3(0.95, 0.90, 0.82) * exp(-sqr(sd * 14.0)) * (0.45 + 0.55 * sin(t * 2.2 + srnd * 60.0));
    }

    // Relativistic bent upper/lower Einstein ring
    float ringD = abs(r - holeR * 1.12);
    float ang = atan2(q.y, q.x);
    float swirl = fbm(float2(r * 14.0 - t * 0.4, ang * 2.5 + t * 0.65));
    float ring = exp(-sqr(ringD / (0.048 + swirl * 0.015)));
    float photon = exp(-sqr((r - holeR * 1.02) / 0.0075));

    // Horizontal accretion disk (Doppler brighter on left)
    float2 dp = float2(q.x, q.y * 5.6);
    float dr = length(dp);
    float diskBand = exp(-sqr((dr - 0.34) / 0.145)) * smoothstep(holeR * 0.88, holeR * 1.08, dr);
    float diskNoise = fbm(float2(dr * 9.0 - t * 0.7, atan2(dp.y, dp.x) * 2.0 + t * 1.4));
    float doppler = lerp(0.55, 1.48, smoothstep(0.45, -0.45, q.x));

    float3 warm = float3(1.18, 0.58, 0.14);
    float3 hot = float3(1.38, 1.06, 0.68);
    float diskFront = step(q.y, 0.0) + step(holeR * 0.98, r);
    col += lerp(warm, hot, saturate(diskNoise * 1.25)) * diskBand * diskNoise * doppler * 1.15 * saturate(diskFront);
    col += lerp(warm, hot, 0.55) * ring * (0.42 + swirl * 0.55) * lerp(0.65, 1.25, smoothstep(-0.3, 0.3, -q.x));
    col += float3(1.35, 0.96, 0.52) * photon * (0.85 + audio.x * 0.35);

    // Pure obsidian event horizon core
    float core = smoothstep(holeR + 0.004, holeR - 0.004, r);
    col = lerp(col, float3(0.002, 0.002, 0.003), core);

    col *= lerp(0.68, 1.0, 1.0 - smoothstep(0.46, 1.05, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 50.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
