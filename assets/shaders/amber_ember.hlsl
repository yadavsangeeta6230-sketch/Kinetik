// Kinetik Wall interactive HLSL shader: amber_ember.hlsl
// Warm Solar Sunset floating golden embers & volumetric amber haze.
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

    // Rich warm obsidian -> deep burnt amber -> sunset ember horizon.
    float3 top = float3(0.04, 0.025, 0.025);
    float3 mid = float3(0.11, 0.055, 0.028);
    float3 bot = float3(0.28, 0.11, 0.035);
    float3 col = lerp(bot, mid, smoothstep(0.0, 0.52, uv.y));
    col = lerp(col, top, smoothstep(0.45, 1.0, uv.y));

    // Soft volumetric haze drifting gently across the lower canvas.
    float haze = noise(float2(p.x * 2.2 + t * 0.08, p.y * 3.0 - t * 0.05));
    float haze2 = noise(float2(p.x * 3.6 - t * 0.06, p.y * 4.5 - t * 0.08));
    col += float3(0.42, 0.18, 0.04) * (haze * 0.55 + haze2 * 0.45) * smoothstep(0.85, 0.0, uv.y) * (0.38 + bass * 0.28);

    // Mouse warm lantern glow.
    if (mouse.w > 0.5) {
        float2 mp = float2((mouse.x - 0.5) * aspect, mouse.y);
        float dm = length(p - mp);
        col += float3(0.85, 0.46, 0.12) * exp(-dm * 5.2) * (0.28 + mouse.z * 0.35);
    }

    // 3 depth layers of rising golden embers.
    for (int layer = 0; layer < 3; layer++) {
        float fl = (float)layer;
        float scale = 9.0 + fl * 7.0;
        float speed = 0.09 + fl * 0.05;
        float2 q = p * scale;
        q.y -= t * speed * scale;
        q.x += sin(t * (0.6 + fl * 0.2) + q.y * 0.22 + fl) * 0.35;
        float2 cell = floor(q);
        float2 f = frac(q) - 0.5;
        float rnd = hash21(cell + fl * 17.3);
        if (rnd > 0.72) {
            float2 off = (float2(hash21(cell + 2.1), hash21(cell + 5.7)) - 0.5) * 0.55;
            float d = length(f - off);
            float pulse = 0.55 + 0.45 * sin(t * 2.8 + rnd * 45.0);
            float glow = exp(-d * (13.0 - fl * 1.5)) * pulse * (1.0 - uv.y * 0.45);
            float core = smoothstep(0.085, 0.015, d) * pulse;
            float3 emberCol = lerp(float3(1.0, 0.36, 0.10), float3(1.0, 0.86, 0.42), rnd);
            col += emberCol * (glow * 0.52 + core * (0.75 + bass * 0.35));
        }
    }

    float vig = 1.0 - smoothstep(0.45, 1.35, length((uv - 0.5) * float2(1.15, 1.1)));
    col *= (0.55 + 0.45 * vig) * tint.rgb;
    return float4(saturate(col), 1.0);
}
