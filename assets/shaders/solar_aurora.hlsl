// Kinetik Wall v2.0 HLSL shader: solar_aurora.hlsl
// Nordic Twilight Peaks & Silky Volumetric Boreal Curtains.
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
float fbm2(float2 p) {
    float v = 0.6 * noise(p);
    p = float2(p.x * 1.7 - p.y * 1.1, p.x * 1.1 + p.y * 1.7) + float2(3.1, 7.2);
    return v + 0.4 * noise(p);
}
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }
float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z * 0.25;
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    float3 col = lerp(float3(0.024, 0.046, 0.072), float3(0.008, 0.014, 0.026), saturate(uv.y * 0.9 + 0.1));
    // Crisp high-sky stars
    float2 sg = uv * float2(130.0 * asp, 130.0);
    float sr = hash21(floor(sg));
    if (sr > 0.986 && p.y > -0.1) {
        col += float3(0.85, 0.92, 1.0) * exp(-sqr(length(frac(sg) - 0.5) * 14.0)) * (0.4 + 0.6 * sin(t * 5.0 + sr * 40.0));
    }

    // Silky vertical aurora curtains
    float3 aurora = float3(0.0, 0.0, 0.0);
    [unroll]
    for (int i = 0; i < 3; ++i) {
        float fi = float(i);
        float curve = sin(p.x * (1.8 + fi * 0.45) + t + fi * 1.7) * 0.11 + (fi - 1.0) * 0.08 + 0.16;
        float h = p.y - curve;
        float ribbon = smoothstep(-0.02, 0.04, h) * exp(-max(h, 0.0) * 7.2);
        float streaks = smoothstep(0.28, 0.85, fbm2(float2(p.x * 7.5 + t * 0.4 + fi * 3.0, p.y * 0.6 - t * 0.18)));
        float3 tintA = (i == 0) ? float3(0.10, 0.95, 0.62) : (i == 1) ? float3(0.18, 0.78, 0.92) : float3(0.95, 0.58, 0.22);
        aurora += tintA * ribbon * streaks * (0.65 + audio.x * 0.25);
    }
    col += aurora * smoothstep(-0.22, 0.05, p.y);

    // Layered Nordic mountain silhouettes + calm fjord reflection
    float ridge1 = -0.14 + 0.12 * fbm2(float2(p.x * 1.8 + 1.5, 0.2)) + pow(abs(p.x) * 0.8, 1.6) * 0.06;
    float ridge2 = -0.22 + 0.07 * fbm2(float2(p.x * 2.9 + 5.0, 1.1));
    col = lerp(col, float3(0.018, 0.030, 0.042), smoothstep(ridge1 + 0.003, ridge1 - 0.003, p.y));
    col = lerp(col, float3(0.010, 0.016, 0.024), smoothstep(ridge2 + 0.003, ridge2 - 0.003, p.y));
    if (p.y < -0.27) {
        float water = smoothstep(-0.27, -0.50, p.y);
        col = lerp(col, float3(0.014, 0.026, 0.038) + aurora * 0.28 * (0.6 + 0.4 * sin(p.y * 90.0 + t * 2.0)), water);
    }

    col *= lerp(0.70, 1.0, 1.0 - smoothstep(0.46, 1.08, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 40.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
