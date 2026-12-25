// Kinetik Wall interactive HLSL shader: solar_aurora.hlsl
// Flowing northern-lights curtains over a calm twilight ridge.
// Contract: M7Uniforms (b0), fs_main entry (ps_5_0 FXC & ps_6_0 DXC SPIR-V).

cbuffer M7Uniforms : register(b0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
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

float fbm(float2 p) {
    float v = 0.55 * noise(p);
    p = float2(p.x * 1.7 - p.y * 1.1, p.x * 1.1 + p.y * 1.7) + float2(3.1, 1.7);
    v += 0.30 * noise(p);
    p = float2(p.x * 1.8 - p.y * 1.0, p.x * 1.0 + p.y * 1.8) + float2(5.2, 4.3);
    return v + 0.15 * noise(p);
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.001);
    float t = viewport.z;
    float bass = saturate(audio.x);
    float high = saturate(audio.z);
    float2 p = float2((uv.x - 0.5) * aspect, uv.y);

    // Night sky gradient.
    float3 col = lerp(float3(0.02, 0.03, 0.06), float3(0.01, 0.02, 0.035), uv.y);

    // Faint starfield.
    float2 starCell = floor(p * 65.0);
    float sr = hash21(starCell);
    if (sr > 0.992) {
        float2 sl = frac(p * 65.0) - 0.5;
        float twinkle = 0.55 + 0.45 * sin(t * 2.2 + sr * 90.0);
        col += float3(0.82, 0.90, 1.0) * exp(-dot(sl, sl) * 90.0) * twinkle * smoothstep(0.2, 0.6, uv.y);
    }

    // Mouse gently bends the aurora curtains.
    float bend = (mouse.w > 0.5) ? (mouse.x - 0.5) * 0.45 : 0.0;

    // Layered aurora curtains.
    for (int i = 0; i < 3; i++) {
        float fi = (float)i;
        float x = p.x * (1.2 + fi * 0.35) + bend + t * (0.06 + fi * 0.025);
        float ribbon = fbm(float2(x, fi * 2.7 + t * 0.08));
        float centerY = 0.36 + fi * 0.11 + (ribbon - 0.5) * 0.30;
        float dy = uv.y - centerY;
        float curtain = exp(-abs(dy) * (6.5 + fi * 1.5)) * smoothstep(-0.08, 0.08, dy);
        float rays = 0.65 + 0.35 * sin(p.x * (16.0 + fi * 6.0) + t * 0.8 + ribbon * 8.0);
        float3 emerald = float3(0.06, 0.82, 0.62);
        float3 violet = float3(0.48, 0.32, 0.94);
        float3 cyan = float3(0.14, 0.84, 0.96);
        float3 hue = lerp(emerald, lerp(cyan, violet, saturate(dy * 3.5)), saturate(fi * 0.4 + high * 0.35));
        col += hue * curtain * rays * (0.38 + bass * 0.32);
    }

    // Calm silhouette mountain ridge at the bottom.
    float ridge = 0.13 + fbm(float2(p.x * 1.8 + 4.2, 0.0)) * 0.11;
    if (uv.y < ridge) {
        col = lerp(float3(0.012, 0.018, 0.030), float3(0.024, 0.036, 0.052), uv.y / max(ridge, 0.001));
    }

    return float4(saturate(col * tint.rgb), 1.0);
}
