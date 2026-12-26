// Kinetik Wall v2.0 HLSL shader: minimal_waves.hlsl
// Architectural Layered Satin Contour Waves — ultra-clean macOS Pro aesthetic
// with warm amber rim highlights and silky cursor parallax.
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
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z * 0.28;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.05 : float2(0.0, 0.0);
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    float3 col = lerp(float3(0.036, 0.028, 0.024), float3(0.015, 0.013, 0.012), saturate(uv.y * 1.1));
    [unroll]
    for (int i = 0; i < 6; ++i) {
        float fi = float(i);
        float px = p.x - par.x * (0.4 + fi * 0.18);
        float yBase = 0.22 - fi * 0.125;
        float h = yBase + sin(px * (1.25 + fi * 0.14) + t * (0.8 + fi * 0.12) + fi * 1.1) * 0.075
                        + cos(px * 0.65 - t * 0.45 + fi * 2.1) * 0.035
                        + audio.x * 0.012;
        float mask = smoothstep(h + 0.003, h - 0.003, p.y);
        float rim = exp(-sqr((p.y - h) / 0.008));
        float3 layerCol = lerp(float3(0.088, 0.062, 0.044), float3(0.020, 0.017, 0.016), fi / 5.0);
        float3 rimTint = lerp(float3(0.95, 0.60, 0.22), float3(0.32, 0.24, 0.18), fi / 5.0);
        col = lerp(col, layerCol, mask);
        col += rimTint * rim * (0.42 - fi * 0.05);
    }

    col *= lerp(0.76, 1.0, 1.0 - smoothstep(0.50, 1.15, length((uv - 0.5) * float2(1.05, 1.15))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 30.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
