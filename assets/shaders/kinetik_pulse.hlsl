// Kinetik Wall v2.0 HLSL shader: kinetik_pulse.hlsl
// Signature Solar Sunset Obsidian & Liquid Amber Silk Ribbons.
// Ultra-minimal architectural ribbons reacting smoothly to cursor & audio.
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
    float t = viewport.z * 0.42;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.06 : float2(0.0, 0.0);
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y) - par;

    float3 col = lerp(float3(0.030, 0.022, 0.018), float3(0.012, 0.010, 0.010), saturate(uv.y * 1.1));
    float bass = audio.x * 0.10;

    // 5 silky flowing obsidian-to-amber liquid glass ribbons
    [unroll]
    for (int i = 0; i < 5; ++i) {
        float fi = float(i);
        float phase = fi * 1.15;
        float wave = sin(p.x * (1.8 + fi * 0.25) + t + phase) * (0.11 + bass * 0.4)
                   + cos(p.x * 0.9 - t * 0.65 + phase) * 0.065;
        float y = p.y - (wave + (fi - 2.0) * 0.055);
        float core = exp(-sqr(y / 0.011));
        float glow = exp(-abs(y) / 0.085);
        float3 ribCol = lerp(float3(0.95, 0.52, 0.08), float3(1.18, 0.80, 0.34), fi / 4.0);
        col += ribCol * (core * 0.42 + glow * 0.11) * (0.72 + 0.28 * sin(p.x * 2.0 - t + fi));
    }

    // Subtle warm radial studio key light
    col += float3(0.95, 0.56, 0.16) * exp(-sqr(length(p - float2(0.0, 0.05)) * 1.6)) * (0.09 + bass * 0.25);

    col *= lerp(0.72, 1.0, 1.0 - smoothstep(0.48, 1.12, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(viewport.z) * 40.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
