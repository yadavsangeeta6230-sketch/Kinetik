// Kinetik Wall interactive HLSL shader: starfield_warp.hlsl
// Deep-space parallax starfield with soft nebula cloud & mouse steering.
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

float starLayer(float2 uv, float scale) {
    float2 gv = frac(uv * scale) - 0.5;
    float2 id = floor(uv * scale);
    float rnd = hash21(id);
    if (rnd < 0.86) return 0.0;
    float2 off = (float2(hash21(id + 3.1), hash21(id + 9.2)) - 0.5) * 0.65;
    float d = length(gv - off);
    float size = 0.025 + (rnd - 0.86) * 0.16;
    return smoothstep(size, size * 0.12, d) + exp(-d * 24.0) * 0.28;
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.001);
    float t = viewport.z;
    float energy = saturate(audio.w);
    float2 center = (mouse.w > 0.5) ? float2(mouse.x, mouse.y) : float2(0.5, 0.5);
    float2 p = (uv - center) * float2(aspect, 1.0);

    // Subtle indigo-rose cosmic nebula glow.
    float3 col = float3(0.015, 0.016, 0.032);
    float n1 = exp(-length(p - float2(-0.35, 0.12)) * 2.1);
    float n2 = exp(-length(p - float2(0.32, -0.18)) * 2.4);
    col += float3(0.14, 0.06, 0.24) * n1 * 0.65;
    col += float3(0.04, 0.16, 0.26) * n2 * 0.65;

    // 4 zooming star layers for deep warp parallax.
    for (int i = 0; i < 4; i++) {
        float fi = (float)i;
        float depth = frac(t * (0.08 + energy * 0.06) + fi * 0.25);
        float scale = lerp(16.0, 1.6, depth);
        float fade = smoothstep(0.0, 0.2, depth) * smoothstep(1.0, 0.72, depth);
        float s = starLayer(p * scale + fi * 13.7, 1.0);
        float3 scol = lerp(float3(0.75, 0.88, 1.0), float3(1.0, 0.84, 0.62), frac(fi * 0.37));
        col += scol * s * fade * (0.65 + depth * 0.55);
    }

    return float4(saturate(col * tint.rgb), 1.0);
}
