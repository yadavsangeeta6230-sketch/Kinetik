// Kinetik Wall interactive HLSL shader: kinetik_pulse.hlsl
// Obsidian cyber-horizon with audio-reactive cyan wave ribbons & mouse ripples.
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

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.001);
    float t = viewport.z;
    float bass = saturate(audio.x);
    float mid = saturate(audio.y);
    float energy = saturate(audio.w);

    float2 p = (uv - 0.5) * float2(aspect, 1.0);
    float2 mp = (mouse.xy - 0.5) * float2(aspect, 1.0);

    // Deep obsidian base with subtle radial cyan atmospheric glow.
    float3 col = lerp(float3(0.025, 0.036, 0.062), float3(0.051, 0.063, 0.090), uv.y);
    float horizon = exp(-abs(p.y + 0.04) * 5.2);
    col += float3(0.02, 0.14, 0.19) * horizon * (0.7 + bass * 0.8);

    // Flowing kinetic wave ribbons.
    for (int i = 0; i < 4; i++) {
        float fi = (float)i;
        float speed = 0.55 + fi * 0.18;
        float freq = 2.6 + fi * 0.75;
        float amp = 0.06 + fi * 0.015 + bass * 0.045;
        float waveY = sin(p.x * freq + t * speed + fi * 1.4) * amp
                    + cos(p.x * (freq * 0.5) - t * (speed * 0.6) + fi) * 0.035;
        float d = abs(p.y - (waveY - 0.12 + fi * 0.075));
        float glow = exp(-d * (42.0 - fi * 5.0)) * (0.55 + mid * 0.45);
        float3 ribbon = lerp(float3(0.06, 0.72, 0.83), float3(0.13, 0.83, 0.93), fi / 3.0);
        col += ribbon * glow * (0.65 - fi * 0.10);
    }

    // Subtle perspective grid below the horizon.
    if (p.y < -0.04) {
        float depth = 1.0 / max(-p.y - 0.02, 0.035);
        float2 g = float2(p.x * depth * 0.65, depth * 0.45 + t * 0.9);
        float gx = abs(frac(g.x) - 0.5);
        float gy = abs(frac(g.y) - 0.5);
        float lineX = smoothstep(0.035, 0.004, gx);
        float lineY = smoothstep(0.045, 0.006, gy);
        float grid = max(lineX, lineY) * smoothstep(0.04, 0.42, -p.y);
        col += float3(0.08, 0.58, 0.72) * grid * (0.16 + energy * 0.22);
    }

    // Interactive mouse ripple pulse.
    if (mouse.w > 0.5) {
        float dm = length(p - mp);
        float ripple = sin(dm * 28.0 - t * 6.5) * 0.5 + 0.5;
        float ring = exp(-dm * 4.5) * ripple * (0.28 + mouse.z * 0.35);
        col += float3(0.18, 0.88, 0.98) * ring;
    }

    // Sparse crisp dust particles.
    float2 cell = floor((p + float2(t * 0.04, -t * 0.02)) * 18.0);
    float rnd = hash21(cell);
    if (rnd > 0.975) {
        float2 local = frac((p + float2(t * 0.04, -t * 0.02)) * 18.0) - 0.5;
        float spark = exp(-dot(local, local) * 65.0) * (0.4 + 0.6 * sin(t * 2.5 + rnd * 40.0));
        col += float3(0.45, 0.92, 1.0) * spark * 0.55;
    }

    // Vignette + user tint multiplier.
    float vig = 1.0 - smoothstep(0.55, 1.35, length(p * float2(0.85, 1.05)));
    col *= (0.48 + 0.52 * vig) * tint.rgb;
    return float4(saturate(col), 1.0);
}
