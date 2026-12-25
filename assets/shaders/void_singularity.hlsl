// M7Wallpaper interactive HLSL shader: void_singularity.hlsl
// Interstellar Gargantua Black Hole — True Volumetric Gravitational Lensing.
// Continuous volumetric thick accretion disk (ZERO hard plane-crossing seams!),
// real relativistic Doppler beaming, razor Einstein photon ring, rich lensed
// Milky Way nebula + crisp 3D starfield, mouse-orbit camera, audio surge, click pulse.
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

static const float RS = 1.05;       // Event horizon radius
static const float DISK_IN = 1.65;  // Inner stable circular orbit
static const float DISK_OUT = 7.80; // Wide sweeping outer disk

float hash21(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}

float hash31(float3 p) {
    p = frac(p * 0.1031);
    p += dot(p, p.yzx + 33.33);
    return frac((p.x + p.y) * p.z);
}

float noise2(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    return lerp(
        lerp(hash21(i), hash21(i + float2(1.0, 0.0)), u.x),
        lerp(hash21(i + float2(0.0, 1.0)), hash21(i + float2(1.0, 1.0)), u.x),
        u.y
    );
}

float fbm3(float2 p) {
    float v = 0.52 * noise2(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(1.7, 9.2);
    v += 0.30 * noise2(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(5.1, 2.3);
    return v + 0.18 * noise2(p);
}

// Rich lensed deep-space backdrop: sweeping Milky Way dust band + crisp 3D starfield.
float3 sampleSpace(float3 rd) {
    float3 d = normalize(rd);
    float3 col = float3(0.008, 0.010, 0.018);

    // Sweeping diagonal galactic band (warm dusty core + cool slate outer wings)
    float u = atan2(d.z, d.x);
    float bandCoord = d.y + d.x * 0.28 - 0.04;
    float band = exp(-bandCoord * bandCoord * 14.0);
    float n1 = fbm3(float2(u * 2.2, bandCoord * 6.5) + float2(1.4, -0.8));
    float n2 = fbm3(float2(u * 4.8 + n1 * 1.4, bandCoord * 11.0) + float2(3.7, 2.1));
    float dustRift = smoothstep(0.32, 0.72, n2);
    col += float3(0.055, 0.072, 0.115) * band * n1 * 1.15;
    col += float3(0.115, 0.088, 0.068) * exp(-bandCoord * bandCoord * 42.0) * dustRift * 0.90;
    // Soft dark dust lane carving contrast through the center of the galaxy
    col *= lerp(1.0, 0.42, exp(-bandCoord * bandCoord * 68.0) * smoothstep(0.50, 0.78, n1));

    // Subtle cool distant nebula clouds
    float neb = fbm3(float2(u * 1.4 + 2.3, d.y * 4.2));
    col += float3(0.032, 0.046, 0.078) * smoothstep(0.52, 0.85, neb) * 0.8;

    // Dense fine starfield (3D cubic grid avoids pole stretching!)
    float3 g1 = floor(d * 135.0);
    float3 f1 = frac(d * 135.0) - 0.5;
    float r1 = hash31(g1);
    if (r1 > 0.972) {
        float3 off = float3(hash31(g1 + 7.1), hash31(g1 + 13.7), hash31(g1 + 21.3)) - 0.5;
        float sd = length(f1 - off * 0.52);
        float b = smoothstep(0.17, 0.0, sd) * pow(max((r1 - 0.972) / 0.028, 0.0), 1.6);
        float3 sc = lerp(float3(0.75, 0.86, 1.0), float3(1.0, 0.88, 0.72), hash31(g1 + 29.3));
        col += sc * b * 1.35;
    }

    // Medium bright stars with soft warm/blue halo
    float3 g2 = floor(d * 62.0 + 4.3);
    float3 f2 = frac(d * 62.0 + 4.3) - 0.5;
    float r2 = hash31(g2);
    if (r2 > 0.986) {
        float3 off = float3(hash31(g2 + 3.3), hash31(g2 + 19.1), hash31(g2 + 31.7)) - 0.5;
        float sd = length(f2 - off * 0.45);
        float core = exp(-sd * 22.0);
        float halo = exp(-sd * 5.8) * 0.25;
        float3 sc = lerp(float3(0.72, 0.84, 1.0), float3(1.0, 0.82, 0.62), hash31(g2 + 11.7));
        col += sc * (core * 1.35 + halo) * lerp(0.55, 1.15, (r2 - 0.986) / 0.014);
    }
    return col;
}

// Continuous volumetric accretion plasma sample (eliminates ALL hard seam cuts!).
float4 sampleDiskVolume(float3 pos, float3 vel, float t, float bass) {
    float r = length(pos.xz);
    if (r < DISK_IN - 0.25 || r > DISK_OUT + 0.4) return float4(0.0, 0.0, 0.0, 0.0);

    // Flared vertical thickness profile (razor-thin inside, softly puffy outside)
    float rn = saturate((r - DISK_IN) / (DISK_OUT - DISK_IN));
    float halfH = lerp(0.10, 0.52, pow(max(rn, 0.0), 0.72));
    float hNorm = abs(pos.y) / max(halfH, 0.05);
    if (hNorm > 2.2) return float4(0.0, 0.0, 0.0, 0.0);
    float vert = exp(-hNorm * hNorm * 1.9);

    // Keplerian differential orbital swirl (inner plasma screams faster!)
    float ang = atan2(pos.z, pos.x);
    float omega = 1.9 / max(pow(max(r, 0.1), 1.12), 0.45);
    float swirl = ang + t * (0.26 + bass * 0.09) * omega;

    // Multi-scale turbulent gas ribbons (seamless polar domain via cos/sin!)
    float2 spiral = float2(r * 2.2 + sin(swirl) * 0.65, r * 1.4 + cos(swirl) * 0.65);
    float f1 = fbm3(spiral + float2(swirl * 0.45, -t * 0.05));
    float streaks = sin(r * 10.5 - swirl * 2.0 + f1 * 5.2) * 0.5 + 0.5;
    float bands = sin(r * 21.0 + f1 * 4.0) * 0.5 + 0.5;
    float density = saturate(f1 * 0.56 + streaks * 0.30 + bands * 0.14);

    // Smooth radial envelope with glowing hot inner ISCO ring
    float env = smoothstep(-0.02, 0.10, rn) * pow(max(1.0 - rn, 0.0), 1.55);
    float innerRim = exp(-rn * 8.5) * smoothstep(-0.01, 0.035, rn);
    float d = vert * (density * env * 1.45 + innerRim * 1.10);

    // Authentic relativistic Doppler beaming (left side blazes white-gold, right cools to amber-rust!)
    float3 tangent = normalize(float3(-pos.z, 0.0, pos.x) + float3(1e-4, 0.0, 0.0));
    float doppler = dot(tangent, -vel);
    float beam = lerp(0.36, 1.85, saturate(doppler * 0.56 + 0.48));

    // Blackbody plasma color ramp (incandescent ivory -> fiery amber -> smoky crimson)
    float temp = saturate(innerRim * 0.90 + (1.0 - rn) * 0.55 + doppler * 0.24 + (density - 0.5) * 0.22);
    float3 cCool = float3(0.42, 0.09, 0.02);
    float3 cMid  = float3(1.18, 0.52, 0.14);
    float3 cHot  = float3(1.55, 1.38, 1.12);
    float3 rgb = lerp(cCool, cMid, smoothstep(0.0, 0.48, temp));
    rgb = lerp(rgb, cHot, smoothstep(0.46, 1.0, temp));
    // Extra subtle soft gold-white glow on vertical inner rim
    rgb += float3(1.25, 0.92, 0.58) * innerRim * 0.35;

    return float4(rgb * beam * d, d);
}

float3 acesToneMap(float3 x) {
    return saturate((x * (2.51 * x + 0.03)) / max(x * (2.43 * x + 0.59) + 0.14, 1e-4));
}

float4 fs_main(Varyings input) : SV_Target {
    float2 uv = input.uv;
    float aspect = max(viewport.w, 0.5);
    float t = viewport.z;
    float bass = audio.x;
    float clickPulse = (mouse.w > 0.5) ? saturate(mouse.z) : 0.0;

    // Cinematic wide IMAX frame with gentle roll & smooth mouse 3D orbit
    float2 sp = float2((uv.x - 0.5) * aspect, 0.5 - uv.y) * 2.15;
    float yaw = (mouse.w > 0.5) ? (mouse.x - 0.5) * 1.1 : sin(t * 0.07) * 0.24;
    float pitch = 0.155 + ((mouse.w > 0.5) ? (0.5 - mouse.y) * 0.42 : sin(t * 0.05) * 0.03);
    float roll = -0.115;
    float cr = cos(roll), sr = sin(roll);
    sp = float2(cr * sp.x - sr * sp.y, sr * sp.x + cr * sp.y);

    float distCam = 16.5 - clickPulse * 1.1;
    float cy = cos(yaw), sy = sin(yaw);
    float cp = cos(pitch), spitch = sin(pitch);
    float3 ro = float3(sy * cp, spitch, cy * cp) * distCam;
    float3 fwd = normalize(-ro);
    float3 right = normalize(cross(float3(0.0, 1.0, 0.0), fwd));
    float3 up = cross(fwd, right);
    float3 rd = normalize(fwd * 2.05 + right * sp.x + up * sp.y);

    // Smooth continuous volumetric ray-bend integration (ZERO plane-slice notches!)
    float3 pos = ro;
    float3 vel = rd;
    float3 plasma = float3(0.0, 0.0, 0.0);
    float trans = 1.0;
    bool hitHorizon = false;
    float minR = 1e4;
    float bend = 1.85 + clickPulse * 0.20;

    [loop]
    for (int i = 0; i < 48; ++i) {
        float r2 = dot(pos, pos);
        float r = sqrt(max(r2, 1e-4));
        minR = min(minR, r);
        if (r < RS) {
            hitHorizon = true;
            break;
        }
        if (r > 23.0 && i > 10) break;

        // Shrink step smoothly near equatorial disk & photon sphere for silky integration
        float diskDist = abs(pos.y) + max(DISK_IN - r, 0.0) + max(r - DISK_OUT, 0.0);
        float stepSize = min(
            clamp((r - RS * 0.85) * 0.20, 0.06, 0.90),
            clamp(diskDist * 0.42 + 0.085, 0.085, 0.72)
        );
        float3 accel = -pos * (bend / max(r2 * r, 0.25));
        vel = normalize(vel + accel * stepSize);
        float3 nextPos = pos + vel * stepSize;

        // Integrate volumetric plasma emission & smooth optical depth
        float4 vol = sampleDiskVolume(0.5 * (pos + nextPos), vel, t, bass);
        if (vol.a > 0.001) {
            float absorb = exp(-vol.a * stepSize * 1.45);
            plasma += vol.rgb * trans * stepSize * 1.55;
            trans *= absorb;
            if (trans < 0.015) break;
        }
        pos = nextPos;
    }

    // Soft glowing Einstein photon ring & subtle fiery atmospheric corona outside shadow
    float3 ring = float3(0.0, 0.0, 0.0);
    if (!hitHorizon) {
        float pr = exp(-pow((minR - RS * 1.18) * 14.0, 2.0));
        float corona = exp(-max(minR - RS * 1.12, 0.0) * 1.65) * 0.28;
        ring = float3(1.55, 1.18, 0.78) * pr * 0.88 + float3(0.95, 0.44, 0.16) * corona;
    }

    float3 bg = hitHorizon ? float3(0.0, 0.0, 0.0) : sampleSpace(vel);
    float3 col = bg * trans + plasma + ring;

    // Gentle fiery scatter glow right around the outer disk silhouette (no neon wash!)
    float centerD = length(sp);
    col += float3(0.55, 0.22, 0.07) * exp(-centerD * 1.45) * 0.12 * trans;

    // Film contrast, tint support, ACES tone map, and subtle anti-banding dither
    col = acesToneMap(col * tint.rgb * 1.08);
    float grain = (hash21(uv * viewport.xy + frac(t) * 100.0) - 0.5) / 255.0;
    return float4(saturate(col + grain), 1.0);
}
