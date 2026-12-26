// Kinetik Wall v2.0 HLSL shader: cyber_rain.hlsl
// Midnight Rain-on-Glass Bokeh — photographic warm amber & cool slate city lights
// refracted behind sliding raindrops (zero cheap neon wireframe!).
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

float3 bokehLights(float2 p, float t) {
    float3 col = float3(0.018, 0.022, 0.032);
    [unroll]
    for (int i = 0; i < 14; ++i) {
        float fi = float(i);
        float rx = hash21(float2(fi * 3.1, 7.2));
        float ry = hash21(float2(fi * 5.7, 2.9));
        float rad = lerp(0.045, 0.155, hash21(float2(fi, 11.4)));
        float2 pos = float2(lerp(-0.82, 0.82, rx) + sin(t * 0.15 + fi) * 0.02, lerp(-0.34, 0.30, ry));
        float d = length(p - pos);
        float disc = smoothstep(rad + 0.012, rad - 0.016, d);
        float rim = smoothstep(rad * 0.65, rad, d) * disc;
        float3 c = (i % 3 == 0) ? float3(1.0, 0.56, 0.18) : (i % 3 == 1) ? float3(0.26, 0.66, 0.92) : float3(0.96, 0.28, 0.24);
        col += c * (disc * 0.14 + rim * 0.10) * (0.78 + 0.22 * sin(t * 0.8 + fi * 2.1));
    }
    return col;
}

float2 rainDrop(float2 uv, float t, float scale) {
    float2 q = uv * float2(scale, scale * 0.42);
    float2 id = floor(q);
    float rnd = hash21(id);
    q.y += t * (0.35 + rnd * 0.45);
    id = floor(q);
    float2 f = frac(q) - 0.5;
    float x = (hash21(id + 4.3) - 0.5) * 0.55;
    float y = sin(t * 0.9 + rnd * 20.0) * 0.28;
    float d = length(float2(f.x - x, (f.y - y) * 1.45));
    float drop = smoothstep(0.16, 0.04, d);
    float trail = smoothstep(0.06, 0.0, abs(f.x - x)) * smoothstep(y, y + 0.42, f.y) * smoothstep(0.50, 0.15, f.y);
    return (f - float2(x, y)) * (drop * 0.12 + trail * 0.025);
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float asp = max(viewport.w, 0.5);
    float t = viewport.z;
    float2 p = float2((uv.x - 0.5) * asp, 0.5 - uv.y);

    float2 refr = rainDrop(uv, t, 14.0) + rainDrop(uv + float2(0.17, 0.31), t * 1.15, 22.0) * 0.65;
    float3 col = bokehLights(p + refr, t);
    // Subtle dark window condensation haze
    col = lerp(col, col * 1.25 + float3(0.02, 0.03, 0.04), saturate(length(refr) * 8.0));
    col += float3(0.45, 0.58, 0.72) * saturate(length(refr) * 1.8) * 0.18;

    col *= lerp(0.62, 1.0, 1.0 - smoothstep(0.44, 1.08, length((uv - 0.5) * float2(1.1, 1.2))));
    col = aces(col * tint.rgb);
    col += (hash21(uv * viewport.xy + frac(t) * 50.0) - 0.5) / 255.0;
    return float4(saturate(col), 1.0);
}
