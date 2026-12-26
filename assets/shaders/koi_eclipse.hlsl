// Kinetik Wall v2.0 HLSL shader: koi_eclipse.hlsl
// Zen Ink-Wash Midnight Pond — 3 gracefully swimming sculpted koi,
// floating lotus pads, drifting moon reflection, and concentric ripples.
cbuffer M7Uniforms : register(b0) {
    float4 viewport;
    float4 tint;
    float4 audio;
    float4 geometry;
    float4 mouse;
};
struct Varyings { float4 position : SV_Position; float2 uv : TEXCOORD0; };
float sqr(float x) { return x * x; }
float wrap_ang_local(float a) { return atan2(sin(a), cos(a)); }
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
float3 aces(float3 x) { return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4)); }

float koiBody(float2 p, float2 head, float heading, float t, float scale, float phase, out float spot) {
    float2 d = (p - head) / scale;
    float ca = cos(-heading), sa = sin(-heading);
    float2 q = float2(ca * d.x - sa * d.y, sa * d.x + ca * d.y);
    if (q.x > 0.08 || q.x < -0.34 || abs(q.y) > 0.12) { spot = 0.0; return 0.0; }
    float u = saturate(-q.x / 0.28);
    float sway = sin(t * 4.2 + phase - u * 4.8) * (0.014 + 0.042 * u * u);
    float wy = q.y - sway;
    float wProfile = sin(saturate(u * 0.92 + 0.08) * 3.14159) * 0.034 * lerp(1.0, 0.28, u);
    float body = smoothstep(wProfile + 0.004, wProfile - 0.004, abs(wy)) * step(-0.27, q.x) * step(q.x, 0.02);
    // Flowing fan tail fin
    float tailU = saturate((-q.x - 0.23) / 0.09);
    float tailW = lerp(0.008, 0.036, tailU);
    float tail = smoothstep(tailW + 0.004, tailW - 0.004, abs(wy)) * step(-0.32, q.x) * step(q.x, -0.22) * 0.62;
    // Pectoral side fins
    float fU = saturate((-q.x - 0.05) / 0.08);
    float fin = smoothstep(0.003, -0.002, abs(abs(wy) - lerp(0.022, 0.052, fU)) - 0.009 * (1.0 - fU)) * step(-0.13, q.x) * step(q.x, -0.04) * 0.55;
    spot = smoothstep(0.46, 0.62, noise(float2(u * 5.0 + phase, wy * 30.0)));
    return saturate(max(max(body, tail), fin));
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z;
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    // Calm ink-slate pond water with soft moon glow
    float depth = smoothstep(0.85, 0.0, length(p * float2(0.85, 1.0)));
    float3 col = lerp(float3(0.016, 0.024, 0.030), float3(0.032, 0.052, 0.062), depth);
    float moon = exp(-sqr(length(p - float2(-0.18, 0.14)) * 2.2));
    col += float3(0.32, 0.42, 0.46) * moon * 0.22;

    // Gentle expanding concentric water ripples
    [unroll]
    for (int i = 0; i < 4; ++i) {
        float fi = float(i);
        float rt = frac(t * 0.22 + fi * 0.25);
        float2 rc = float2(sin(fi * 3.1 + 1.0) * 0.42, cos(fi * 2.3) * 0.22);
        float d = length(p - rc);
        float rip = exp(-sqr((d - rt * 0.45) / 0.008)) * (1.0 - rt);
        col += float3(0.45, 0.56, 0.60) * rip * 0.22;
    }

    // Cursor water ripple when interactive
    if (mouse.w > 0.5) {
        float2 mp = float2((mouse.x - 0.5) * asp, 0.5 - mouse.y);
        float md = length(p - mp);
        float mrip = sin(md * 55.0 - t * 6.0) * exp(-md * 7.5);
        col += float3(0.50, 0.64, 0.68) * max(mrip, 0.0) * (0.14 + mouse.z * 0.25);
    }

    // 3 gracefully swimming koi in circular infinity orbits
    float spot;
    float a0 = t * 0.28;
    float2 k0 = float2(cos(a0) * 0.42, sin(a0 * 2.0) * 0.19);
    float m0 = koiBody(p, k0, atan2(cos(a0 * 2.0) * 0.38, -sin(a0) * 0.42), t, 1.05, 0.0, spot);
    col = lerp(col, lerp(float3(0.95, 0.90, 0.84), float3(0.94, 0.32, 0.10), spot), m0);

    float a1 = t * 0.22 + 2.4;
    float2 k1 = float2(sin(a1) * 0.50, cos(a1) * 0.23 - 0.04);
    float m1 = koiBody(p, k1, atan2(-sin(a1) * 0.23, cos(a1) * 0.50), t, 0.92, 2.1, spot);
    col = lerp(col, lerp(float3(0.98, 0.72, 0.24), float3(0.14, 0.12, 0.12), spot * 0.65), m1);

    float a2 = t * 0.19 + 4.5;
    float2 k2 = float2(cos(a2) * 0.28 - 0.12, sin(a2) * 0.26);
    float m2 = koiBody(p, k2, atan2(cos(a2) * 0.26, -sin(a2) * 0.28), t, 0.84, 4.3, spot);
    col = lerp(col, lerp(float3(0.94, 0.92, 0.90), float3(0.86, 0.16, 0.12), spot * 0.85), m2);

    // Subtle floating lily pads at pond edges
    float2 pads[3] = { float2(-0.62, -0.22), float2(0.64, 0.24), float2(0.56, -0.28) };
    float prads[3] = { 0.11, 0.095, 0.085 };
    [unroll]
    for (int j = 0; j < 3; ++j) {
        float2 ld = p - pads[j];
        float lr = length(ld);
        float la = atan2(ld.y, ld.x) - float(j) * 1.3;
        float notch = smoothstep(0.14, 0.22, abs(wrap_ang_local(la)));
        float padM = smoothstep(prads[j] + 0.004, prads[j] - 0.004, lr) * notch;
        col = lerp(col, float3(0.055, 0.125, 0.082) * lerp(0.75, 1.15, noise(ld * 35.0)), padM * 0.92);
    }

    col *= lerp(0.68, 1.0, 1.0 - smoothstep(0.45, 1.05, length((uv - 0.5) * float2(1.12, 1.22))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(t) * 60.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
