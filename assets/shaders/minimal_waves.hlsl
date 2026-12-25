// Kinetik Wall interactive HLSL shader: minimal_waves.hlsl
// Ultra-clean silky layered gradient waves (ultra-low GPU usage).
// Contract: M7Uniforms (b0), fs_main entry (ps_5_0 FXC & ps_6_0 DXC SPIR-V).

cbuffer M7Uniforms : register(b0) {
    float4 viewport;
    float4 tint;
    float4 audio;
    float4 geometry;
    float4 mouse;
};

struct Varyings {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float t = viewport.z * 0.32;
    float bass = saturate(audio.x);
    float tilt = (mouse.w > 0.5) ? (mouse.x - 0.5) * 0.14 : 0.0;

    float3 bg = lerp(float3(0.045, 0.038, 0.042), float3(0.085, 0.052, 0.042), uv.y);
    float3 col = bg;

    float3 palette[4] = {
        float3(0.18, 0.10, 0.12),
        float3(0.36, 0.16, 0.10),
        float3(0.72, 0.32, 0.10),
        float3(0.95, 0.62, 0.16)
    };

    for (int i = 0; i < 4; i++) {
        float fi = (float)i;
        float h = 0.72 - fi * 0.155
                + sin(uv.x * (2.6 + fi * 0.45) + t * (1.0 + fi * 0.25) + fi * 1.3 + tilt * 3.0) * (0.045 + bass * 0.02)
                + cos(uv.x * 1.5 - t * 0.7 + fi) * 0.025;
        float mask = smoothstep(h + 0.008, h - 0.008, uv.y);
        float rim = exp(-abs(uv.y - h) * 85.0) * 0.18;
        col = lerp(col, palette[i] * (0.65 + 0.35 * uv.y), mask) + palette[i] * rim;
    }

    return float4(saturate(col * tint.rgb), 1.0);
}
