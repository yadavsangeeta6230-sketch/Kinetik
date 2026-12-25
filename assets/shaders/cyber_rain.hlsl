// Kinetik Wall interactive HLSL shader: cyber_rain.hlsl
// Neon rain streaks & soft city bokeh behind rainy dark glass.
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

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.001);
    float t = viewport.z;
    float bass = saturate(audio.x);
    float2 p = float2((uv.x - 0.5) * aspect, uv.y);

    // Midnight rainy skyline gradient.
    float3 col = lerp(float3(0.03, 0.04, 0.09), float3(0.015, 0.02, 0.045), uv.y);

    // Distant blurred neon bokeh circles.
    for (int i = 0; i < 12; i++) {
        float fi = (float)i;
        float bx = (hash21(float2(fi, 1.7)) - 0.5) * aspect * 1.15;
        float by = 0.18 + hash21(float2(fi, 4.3)) * 0.52;
        float br = 0.06 + hash21(float2(fi, 8.9)) * 0.09;
        float d = length(p - float2(bx, by));
        float bokeh = smoothstep(br, br * 0.25, d) * (0.28 + 0.18 * sin(t * 0.9 + fi * 2.1));
        float3 bcol = (i % 3 == 0) ? float3(0.95, 0.26, 0.45)
                    : (i % 3 == 1) ? float3(0.14, 0.80, 0.94)
                                   : float3(0.98, 0.65, 0.16);
        col += bcol * bokeh * (0.35 + bass * 0.25);
    }

    // Slanted falling raindrop streaks (2 parallax layers).
    float wind = (mouse.w > 0.5) ? (mouse.x - 0.5) * 0.25 : 0.06;
    for (int l = 0; l < 2; l++) {
        float fl = (float)l;
        float cols = 28.0 + fl * 20.0;
        float2 q = float2(p.x + p.y * wind, p.y) * float2(cols, 3.2 + fl * 1.8);
        float id = floor(q.x);
        float rnd = hash21(float2(id, fl * 11.1 + 3.0));
        float speed = 1.4 + rnd * 1.8 + fl * 0.7;
        float fy = frac(q.y + t * speed + rnd * 6.0);
        float fx = frac(q.x) - 0.5;
        float streak = smoothstep(0.09, 0.01, abs(fx)) * smoothstep(0.0, 0.12, fy) * smoothstep(0.55, 0.12, fy);
        float3 rcol = lerp(float3(0.45, 0.85, 1.0), float3(1.0, 0.62, 0.78), rnd);
        col += rcol * streak * (0.22 - fl * 0.05) * (0.7 + rnd * 0.5);
    }

    // Wet bottom glass reflection band.
    float refl = smoothstep(0.24, 0.0, uv.y) * 0.22;
    col += float3(0.18, 0.36, 0.55) * refl;

    return float4(saturate(col * tint.rgb), 1.0);
}
