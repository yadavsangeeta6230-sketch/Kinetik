// Kinetik Wall v2.0 HLSL shader: starfield_warp.hlsl
// Minimal Deep-Space Nebula — subtle parallax star clusters, soft cosmic dust,
// and warm amber-ivory galactic core.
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
float fbm3(float2 p) {
    float v = 0.55 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(2.1, 6.3);
    v += 0.30 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(5.7, 1.4);
    return v + 0.15 * noise(p);
}
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }

float starLayer(float2 p, float scale, float density, float t, float seed) {
    float2 q = p * scale;
    float2 id = floor(q);
    float r = hash21(id + seed);
    if (r < density) return 0.0;
    float2 f = frac(q) - 0.5 - (float2(hash21(id + 3.1), hash21(id + 7.7)) - 0.5) * 0.55;
    float tw = 0.65 + 0.35 * sin(t * (1.2 + r * 2.5) + r * 50.0);
    return exp(-sqr(length(f) * 12.0)) * tw;
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z * 0.18;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.05 : float2(0.0, 0.0);
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    float dust1 = fbm3(p * 1.8 + float2(t * 0.25, -t * 0.12) - par);
    float dust2 = fbm3(p * 2.9 - float2(t * 0.18, t * 0.08) + float2(4.2, -1.7) - par * 1.2);
    float3 col = float3(0.008, 0.009, 0.015);
    float band = exp(-sqr((p.y - p.x * 0.38) * 2.8));
    col += float3(0.14, 0.18, 0.32) * dust1 * (0.28 + band * 0.45);
    col += float3(0.46, 0.26, 0.14) * dust2 * band * 0.32;
    col += float3(0.95, 0.72, 0.42) * exp(-sqr(length(p - par * 0.8) * 3.1)) * 0.12;

    float sFar = starLayer(p + float2(t * 0.04, 0.0) - par * 0.4, 95.0, 0.968, t * 4.0, 1.0);
    float sMid = starLayer(p + float2(t * 0.09, 0.0) - par * 0.8, 52.0, 0.976, t * 4.0, 5.0);
    float sNear = starLayer(p + float2(t * 0.16, 0.0) - par * 1.2, 26.0, 0.985, t * 4.0, 9.0);
    col += float3(0.84, 0.90, 1.0) * (sFar * 0.55 + sMid * 0.85);
    col += float3(1.0, 0.88, 0.72) * sNear * (1.1 + audio.x * 0.25);

    col *= lerp(0.70, 1.0, 1.0 - smoothstep(0.48, 1.12, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 40.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
