// Kinetik Wall v2.0 HLSL shader: amber_ember.hlsl
// Warm Cinematic Hearth — soft atmospheric sunbeams, drifting golden embers,
// and creamy depth-of-field bokeh on rich obsidian charcoal.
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

float emberLayer(float2 p, float t, float scale, float speed, float soft) {
    float2 q = p * scale + float2(sin(t * 0.4) * 0.35, -t * speed);
    float2 cell = floor(q);
    float r = hash21(cell + scale);
    if (r < 0.84) return 0.0;
    float2 f = frac(q) - 0.5 - float2(sin(t * 1.4 + r * 30.0) * 0.22, cos(t * 1.1 + r * 19.0) * 0.16);
    float d = length(f);
    return exp(-sqr(d / soft)) * (0.45 + 0.55 * sin(t * 2.8 + r * 50.0));
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.04 : float2(0.0, 0.0);
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y) - par;

    float3 col = lerp(float3(0.075, 0.032, 0.012), float3(0.014, 0.010, 0.008), saturate(uv.y * 0.95));
    // Soft bottom hearth glow
    col += float3(0.95, 0.42, 0.10) * exp(-sqr((uv.y - 1.05) * 2.2)) * (0.24 + audio.x * 0.14);
    // Diagonal volumetric dusk beam
    float beam = exp(-sqr((p.x + p.y * 0.65 - 0.12) * 2.1)) * smoothstep(-0.6, 0.5, p.y);
    col += float3(0.92, 0.54, 0.18) * beam * 0.10;

    float eFar = emberLayer(p, t, 14.0, 0.42, 0.065);
    float eMid = emberLayer(p, t, 8.5, 0.62, 0.095);
    float eBokeh = emberLayer(p, t, 4.2, 0.28, 0.22);
    col += float3(1.10, 0.56, 0.14) * eFar * 0.55;
    col += float3(1.22, 0.78, 0.26) * eMid * 0.72;
    col += float3(0.95, 0.46, 0.12) * eBokeh * 0.22;

    col *= lerp(0.68, 1.0, 1.0 - smoothstep(0.45, 1.08, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(t) * 40.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
