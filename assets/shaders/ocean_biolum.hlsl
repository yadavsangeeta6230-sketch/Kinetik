// Kinetik Wall interactive HLSL shader: ocean_biolum.hlsl
// Midnight ocean ripples glowing with bioluminescent cyan & teal waves.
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

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.001);
    float t = viewport.z;
    float bass = saturate(audio.x);
    float2 p = float2((uv.x - 0.5) * aspect, uv.y);

    float3 col = lerp(float3(0.008, 0.032, 0.056), float3(0.005, 0.015, 0.034), uv.y);

    // Layered smooth bioluminescent wave crests.
    for (int i = 0; i < 6; i++) {
        float fi = (float)i;
        float yBase = 0.12 + fi * 0.135;
        float w = noise(float2(p.x * (2.0 + fi * 0.4) + t * (0.18 + fi * 0.03), fi * 3.1));
        float wave = yBase + sin(p.x * (3.2 + fi * 0.7) + t * (0.7 + fi * 0.14) + w * 2.4) * (0.025 + bass * 0.015);
        float d = abs(uv.y - wave);
        float crest = exp(-d * 58.0) * (0.55 + 0.45 * w);
        float fill = smoothstep(wave + 0.02, wave - 0.18, uv.y) * 0.09;
        float3 glowCol = lerp(float3(0.04, 0.85, 0.78), float3(0.10, 0.52, 0.96), fi / 5.0);
        col += glowCol * (crest * (0.58 - fi * 0.05) + fill);
    }

    // Mouse bioluminescent wake.
    if (mouse.w > 0.5) {
        float2 mp = float2((mouse.x - 0.5) * aspect, mouse.y);
        float dm = length(p - mp);
        float ripple = sin(dm * 32.0 - t * 6.0) * 0.5 + 0.5;
        col += float3(0.16, 0.95, 0.92) * exp(-dm * 4.8) * (0.24 + ripple * 0.22 + mouse.z * 0.30);
    }

    return float4(saturate(col * tint.rgb), 1.0);
}
