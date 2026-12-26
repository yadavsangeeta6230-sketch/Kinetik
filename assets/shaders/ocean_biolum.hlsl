// Kinetik Wall v2.0 HLSL shader: ocean_biolum.hlsl
// Serene Moonlit Twilight Ocean — glassy swells, subtle caustic horizon sheen,
// and delicate cyan-teal bioluminescent currents.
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
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(1.9, 5.4);
    return v + 0.4 * noise(p);
}
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z * 0.5;
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    float horizon = 0.06;
    float3 col;
    if (p.y >= horizon) {
        float h = saturate((p.y - horizon) / 0.46);
        col = lerp(float3(0.055, 0.115, 0.158), float3(0.010, 0.022, 0.040), smoothstep(0.0, 0.85, h));
        float2 mp = p - float2(0.0, 0.24);
        float md = length(mp);
        col += float3(0.55, 0.78, 0.90) * exp(-md * 4.5) * 0.28;
        col = lerp(col, float3(0.92, 0.96, 1.0), smoothstep(0.078, 0.072, md));
    } else {
        float d = max(horizon - p.y, 0.008);
        float z = 0.18 / d;
        float2 wp = float2(p.x * z * 0.65, z * 0.45 - t * 0.85);
        float swell = fbm2(wp * 0.85);
        float caustic = pow(saturate(fbm2(wp * 1.9 + float2(t * 0.25, -t * 0.2))), 2.6);
        col = lerp(float3(0.012, 0.036, 0.062), float3(0.020, 0.088, 0.118), swell);
        float bio = caustic * smoothstep(0.01, 0.22, d);
        col += float3(0.08, 0.86, 0.92) * bio * (0.45 + audio.x * 0.35);
        float path = exp(-sqr(p.x * (3.2 + d * 1.4))) * exp(-d * 1.6) * (0.5 + 0.5 * swell);
        col += float3(0.72, 0.88, 0.96) * path * 0.48;
        col = lerp(col, float3(0.055, 0.115, 0.158), exp(-d * 14.0) * 0.72);
    }

    col *= lerp(0.68, 1.0, 1.0 - smoothstep(0.46, 1.1, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 40.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
