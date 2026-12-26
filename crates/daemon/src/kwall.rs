use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use kinetikwall_shared::{Kind, Wallpaper, validate_safe_id};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct KwallManifest {
    pub title: String,
    pub shader: String,
    pub photo: Option<String>,
    pub aux: Option<String>,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub has_moods: bool,
}

pub fn native_packs_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(kinetikwall_shared::config_dir()?);
    let dir = base.join("KinetikWall").join("native-packs");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn read_manifest(manifest_path: &Path) -> Result<(KwallManifest, PathBuf)> {
    let dir = manifest_path
        .parent()
        .context("Manifest has no parent directory")?
        .to_path_buf();
    let text = fs::read_to_string(manifest_path).context("Read kwall.json manifest")?;
    let manifest: KwallManifest = serde_json::from_str(&text).context("Parse kwall.json")?;
    for name in [Some(&manifest.shader), manifest.photo.as_ref(), manifest.aux.as_ref()]
        .into_iter()
        .flatten()
    {
        if name.contains(['/', '\\']) || name.contains("..") || name.contains('\0') {
            bail!("Unsafe filename in kwall.json: {name}");
        }
    }
    Ok((manifest, dir))
}

/// Pure-Rust base64 decoder (zero external crates).
fn decode_base64(input: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for b in bytes {
        if b == b'=' {
            break;
        }
        let v = val(b).context("Invalid base64 character in data.js")?;
        buf = (buf << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn extract_data_uri(source: &str, key: &str) -> Option<(String, String)> {
    let mut pos = 0;
    while let Some(found) = source[pos..].find(key) {
        let start_idx = pos + found;
        let idx = start_idx + key.len();
        let prev_char = source[..start_idx].chars().next_back();
        let prev_ok = prev_char.is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_');
        if prev_ok {
            let mut rest = source[idx..].trim_start();
            // Support both unquoted JS keys (`photo: "data:..."`) and quoted JSON keys (`"photo": "data:..."`).
            if matches!(prev_char, Some('"' | '\''))
                && let Some(q) = prev_char
            {
                rest = rest.strip_prefix(q)?.trim_start();
            }
            if let Some(after_colon) = rest.strip_prefix(':') {
                let after_colon = after_colon.trim_start();
                if let Some(&quote @ (b'"' | b'\'')) = after_colon.as_bytes().first() {
                    let inner = &after_colon[1..];
                    if let Some(end) = inner.find(quote as char) {
                        let uri = &inner[..end];
                        if let Some(stripped) = uri.strip_prefix("data:")
                            && let Some((mime, b64)) = stripped.split_once(";base64,")
                        {
                            return Some((mime.to_string(), b64.to_string()));
                        }
                    }
                }
            }
        }
        pos = idx;
    }
    None
}

/// Converts a local `data.js` texture-shader folder (or imports an existing native
/// `.kwall` folder) into a pure-native GPU wallpaper pack under
/// `%LOCALAPPDATA%\KinetikWall\native-packs\<id>\`. Zero browser engine ever runs!
pub fn import_kwall_folder(folder: &Path, id: &str, thumb_dir: &Path) -> Result<Wallpaper> {
    anyhow::ensure!(validate_safe_id(id), "Invalid wallpaper id");
    if !folder.is_dir() {
        bail!("Selected path is not a folder.");
    }
    let dest = native_packs_dir()?.join(id);
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::create_dir_all(&dest)?;

    // Case 1: already a native .kwall folder with kwall.json
    let existing_manifest = folder.join("kwall.json");
    if existing_manifest.is_file() {
        let (manifest, _) = read_manifest(&existing_manifest)?;
        fs::copy(&existing_manifest, dest.join("kwall.json"))?;
        fs::copy(folder.join(&manifest.shader), dest.join(&manifest.shader))?;
        if let Some(photo) = &manifest.photo {
            fs::copy(folder.join(photo), dest.join(photo))?;
        }
        if let Some(aux) = &manifest.aux {
            fs::copy(folder.join(aux), dest.join(aux))?;
        }
        let thumb = copy_preview(folder, id, thumb_dir).or_else(|| {
            manifest
                .photo
                .as_ref()
                .and_then(|p| fs::read(dest.join(p)).ok())
                .and_then(|b| generate_fallback_thumb(&b, id, thumb_dir))
        });
        return Ok(Wallpaper {
            id: id.to_string(),
            title: manifest.title,
            kind: Kind::Kwall,
            path: Some(dest.join("kwall.json")),
            url: None,
            favorite: false,
            width: manifest.width.max(1),
            height: manifest.height.max(1),
            fps: Some(60.0),
            thumbnail: thumb,
        });
    }

    // Case 2: texture-shader pack with data.js (photo + aux base64 textures)
    let data_js = folder.join("data.js");
    if !data_js.is_file() {
        let _ = fs::remove_dir_all(&dest);
        bail!("Folder must contain either kwall.json (native pack) or data.js (texture pack).");
    }
    let text = fs::read_to_string(&data_js).context("Read data.js")?;
    let (photo_mime, photo_b64) =
        extract_data_uri(&text, "photo").context("data.js is missing embedded photo texture")?;
    let (aux_mime, aux_b64) =
        extract_data_uri(&text, "aux").context("data.js is missing embedded aux mask texture")?;

    let photo_ext = if photo_mime.contains("png") {
        "png"
    } else {
        "jpg"
    };
    let aux_ext = if aux_mime.contains("jpeg") || aux_mime.contains("jpg") {
        "jpg"
    } else {
        "png"
    };
    let photo_name = format!("photo.{photo_ext}");
    let aux_name = format!("aux.{aux_ext}");
    let photo_bytes = decode_base64(&photo_b64)?;
    let aux_bytes = decode_base64(&aux_b64)?;
    fs::write(dest.join(&photo_name), &photo_bytes)?;
    fs::write(dest.join(&aux_name), &aux_bytes)?;

    let (w, h) = image::load_from_memory(&photo_bytes)
        .map(|img| (img.width(), img.height()))
        .unwrap_or((2576, 1449));

    let title = folder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Native Interactive Pack")
        .replace(['-', '_'], " ");

    fs::write(dest.join("shader.hlsl"), NATIVE_TEXTURE_FX_HLSL)?;
    // Copy precompiled SPIR-V when shipped alongside the app so native packs work
    // on DX12, Vulkan, and GL even when DXC is not installed on the user's PC.
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let bundled_spv = dir.join("shaders").join("kwall_fx.spv");
        if bundled_spv.is_file() {
            let _ = fs::copy(&bundled_spv, dest.join("shader.spv"));
        }
    }
    let manifest = KwallManifest {
        title: title.clone(),
        shader: "shader.hlsl".into(),
        photo: Some(photo_name),
        aux: Some(aux_name),
        width: w,
        height: h,
        has_moods: true,
    };
    let manifest_path = dest.join("kwall.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    let thumb = copy_preview(folder, id, thumb_dir).or_else(|| generate_fallback_thumb(&photo_bytes, id, thumb_dir));

    Ok(Wallpaper {
        id: id.to_string(),
        title,
        kind: Kind::Kwall,
        path: Some(manifest_path),
        url: None,
        favorite: false,
        width: w,
        height: h,
        fps: Some(60.0),
        thumbnail: thumb,
    })
}

fn copy_preview(folder: &Path, id: &str, thumb_dir: &Path) -> Option<PathBuf> {
    let _ = fs::create_dir_all(thumb_dir);
    for name in [
        "preview.png",
        "preview.jpg",
        "preview.jpeg",
        "thumbnail.png",
        "thumb.png",
    ] {
        let src = folder.join(name);
        if src.is_file() {
            let ext = src
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let dst = thumb_dir.join(format!("{id}.{ext}"));
            if fs::copy(&src, &dst).is_ok() {
                return Some(dst);
            }
        }
    }
    None
}

fn generate_fallback_thumb(photo_bytes: &[u8], id: &str, thumb_dir: &Path) -> Option<PathBuf> {
    let _ = fs::create_dir_all(thumb_dir);
    let img = image::load_from_memory(photo_bytes).ok()?;
    let thumb = img.resize(640, 360, image::imageops::FilterType::Triangle);
    let dst = thumb_dir.join(format!("{id}.png"));
    thumb.save_with_format(&dst, image::ImageFormat::Png).ok()?;
    Some(dst)
}

/// Pure-native HLSL port of the 4-channel texture-rigged magic shader contract.
/// Supports parallax, breathing, smoke flow (aux.g), energy streaks (aux.r),
/// burning eyes, metal gleam (aux.b), hood-rim energy (aux.a), arcane sigil,
/// rising sparks, click-to-cast burst/ring, bloom, bokeh, mood hue presets,
/// audio-bass pulse, and live visual grading — ZERO browser engine required!
pub const NATIVE_TEXTURE_FX_HLSL: &str = r#"
cbuffer M7Uniforms : register(b0, space0) {
    float4 viewport; // xy = pixels, z = seconds, w = aspect
    float4 tint;
    float4 audio;    // normalized bass / low-mid / high-mid / overall
    float4 geometry; // canvas scale for Fill/Fit/Stretch
    float4 mouse;    // xy = pointer uv, z = left button, w = pointer here
};

cbuffer KinetikKwall : register(b1, space0) {
    float4 mood_light; // xyz = mood light rgb, w = mood hue shift (rad)
    float4 grading;    // x = brightness, y = contrast, z = saturation, w = vignette
    float4 extra;      // x = img_w, y = img_h, z = hue_shift_deg, w = click_pulse
    float4 effects;    // x = blur_px (0..20), y = quality (0.5/1.0/1.5), z = unused, w = unused
};

Texture2D<float4> tPhoto : register(t0, space1);
Texture2D<float4> tAux   : register(t1, space1);
SamplerState sLinear     : register(s0, space2);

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

float fbm3(float2 p) {
    float v = 0.55 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(1.7, 9.2);
    v += 0.30 * noise(p);
    p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + float2(4.3, 2.7);
    return v + 0.15 * noise(p);
}

float sqr(float x) {
    return x * x;
}

float3 rotateHue(float3 col, float angle) {
    float c = cos(angle);
    float s = sin(angle);
    float3 k = float3(0.57735, 0.57735, 0.57735);
    return col * c + cross(k, col) * s + k * dot(k, col) * (1.0 - c);
}

float3 samplePhoto(float2 uv) {
    return tPhoto.Sample(sLinear, saturate(uv)).rgb;
}

float4 sampleAux(float2 uv) {
    return tAux.Sample(sLinear, saturate(uv));
}

float4 fs_main(Varyings input) : SV_Target {
    float t = viewport.z;
    float asp = max(viewport.w, 0.001);
    float2 img = max(extra.xy, float2(2576.0, 1449.0));
    float imgAsp = img.x / img.y;
    float3 light = mood_light.rgb;
    float surge = saturate(extra.w);
    float bass = saturate(audio.x);

    // Cover-fit image UV with gentle breathing zoom & mouse parallax.
    float2 uv = input.uv;
    float2 coverScale = float2(min(asp / imgAsp, 1.0), min(imgAsp / asp, 1.0));
    float zoom = 1.045 + sin(t * 0.07) * 0.005 + sin(t * 1.3) * 0.0025;
    float2 par = (mouse.w > 0.5) ? (mouse.xy - 0.5) * 0.016 : float2(0.0, 0.0);
    float2 iuv = (uv - 0.5) * coverScale / zoom + 0.5 + par;

    float2 p = iuv * img;
    float4 A = sampleAux(iuv);

    // Flowing smoke warp (aux.g).
    float sm = A.g;
    float2 disp = float2(
        fbm3(p * 0.008 + float2(0.0, t * 0.35)) - 0.5,
        fbm3(p * 0.009 + float2(4.0, t * 0.45)) - 0.62
    ) * float2(16.0, 22.0) * sm * (1.0 + surge * 1.5);
    float2 quv = iuv - disp / img;
    float2 q = quv * img;

    float3 col = samplePhoto(quv);
    if (effects.x > 0.15) {
        float2 bOff = (effects.x * 1.4) / img;
        float3 bSum = col * 2.0;
        bSum += samplePhoto(quv + float2(bOff.x, 0.0));
        bSum += samplePhoto(quv - float2(bOff.x, 0.0));
        bSum += samplePhoto(quv + float2(0.0, bOff.y));
        bSum += samplePhoto(quv - float2(0.0, bOff.y));
        bSum += samplePhoto(quv + bOff * 0.72);
        bSum += samplePhoto(quv - bOff * 0.72);
        bSum += samplePhoto(quv + float2(bOff.x, -bOff.y) * 0.72);
        bSum += samplePhoto(quv + float2(-bOff.x, bOff.y) * 0.72);
        col = bSum * 0.1;
    }
    float4 B = sampleAux(quv);

    // Diagonal pulsing energy streaks (aux.r).
    float2 sd = normalize(float2(1.0, 0.86));
    float al = dot(q, sd);
    float ac = dot(q, float2(-sd.y, sd.x));
    float lane = floor(ac / 9.0);
    float pul = pow(0.5 + 0.5 * sin(al * 0.010 - t * (3.0 + hash21(float2(lane, 7.0)) * 3.0) + hash21(float2(lane, 1.0)) * 6.2832), 10.0);
    col += light * B.r * (pul * 1.6 + 0.18 + 0.10 * sin(t * 1.3)) * (1.0 + surge * 2.2 + mouse.z * 0.8);

    // Burning eyes.
    float eg = 0.0;
    float ec = 0.0;
    for (int i = 0; i < 2; i++) {
        float2 eye = (i == 0) ? float2(1163.0, 408.0) : float2(1377.0, 465.0);
        float2 ev = (q - eye) * float2(1.0, 1.6);
        float dd = dot(ev, ev);
        ec += exp(-dd / 110.0);
        eg += exp(-dd / 2600.0);
        eg += exp(-sqr(ev.y / 4.0)) * exp(-abs(ev.x) / (45.0 + surge * 70.0)) * (0.3 + surge * 0.8);
    }
    float ep = 0.72 + 0.28 * sin(t * 1.4) + 0.14 * sin(t * 5.1);
    col += lerp(light, float3(1.0, 1.0, 1.0), 0.6) * (ec * 0.6 + eg * 0.45) * ep * (1.0 + surge * 1.5 + mouse.z * 0.7);

    // Sweeping specular gleam across metal mask (aux.b).
    float sweepPos = fmod(t * 140.0, 2600.0) - 200.0;
    float sw = exp(-sqr((q.x * 0.8 + q.y * 0.6 - sweepPos) / 70.0));
    col += lerp(float3(1.0, 1.0, 1.0), light, 0.3) * B.b * sw * 0.45;

    // Energy crawling down hood rim (aux.a).
    float rp = pow(0.5 + 0.5 * sin(q.y * 0.018 - t * 2.6), 6.0);
    col += light * B.a * (0.35 + rp * 1.4 + surge * 1.8);

    // Arcane sigil + rising sparks at hands (tracks mouse parallax).
    float2 sp = float2(uv.x * asp, uv.y);
    float2 hs = float2(((1300.0 / img.x) - 0.5 - par.x) * zoom / coverScale.x + 0.5, ((1240.0 / img.y) - 0.5 - par.y) * zoom / coverScale.y + 0.5);
    hs.x *= asp;
    float2 sv = sp - hs;
    float sr = length(sv);
    float sa = atan2(sv.y, sv.x);
    float sig = exp(-sqr((sr - 0.115) / 0.0020))
              + exp(-sqr((sr - 0.135) / 0.0014)) * 0.8
              + smoothstep(0.004, 0.0, abs(sr - 0.125)) * step(0.6, frac(sa * 30.0 / 6.2832 + t * 0.15));
    col += light * sig * (0.14 + mouse.z * 0.9 + surge * 1.6);

    // Click shockwave burst.
    if (surge > 0.01) {
        float ringR = (1.0 - surge) * 0.55;
        float ring = exp(-sqr((sr - ringR) / 0.025)) * surge;
        col += light * ring * 1.1;
    }

    // Soft rising embers/sparks.
    float2 euv = sp * 16.0 + float2(sin(t * 0.5) * 0.4, t * 1.6);
    float2 eid = floor(euv);
    float rnd = hash21(eid);
    if (rnd > 0.90) {
        float2 ef = frac(euv) - 0.5;
        float spark = exp(-dot(ef, ef) * 55.0) * (0.4 + 0.6 * sin(t * 3.0 + rnd * 50.0));
        col += lerp(light, float3(1.0, 0.88, 0.45), 0.5) * spark * (0.55 + surge * 0.9);
    }

    // Lightweight 6-tap bloom.
    float3 bloom = float3(0.0, 0.0, 0.0);
    for (int bi = 0; bi < 6; bi++) {
        float ang = (float)bi * 1.0472 + t * 0.05;
        float2 off = float2(cos(ang), sin(ang)) * (26.0 / img);
        bloom += max(samplePhoto(quv + off) - 0.45, 0.0);
    }
    col += bloom / 6.0 * (0.45 + surge * 0.4);

    // Subtle S-curve + mood hue + audio bass pulse.
    float3 cc = saturate(col);
    col = lerp(col, cc * cc * (3.0 - 2.0 * cc), 0.18);
    col = rotateHue(col, mood_light.w + extra.z * 0.01745329);
    col *= (1.0 + bass * 0.12);

    // Live visual grading (brightness, contrast, saturation, vignette, tint).
    float luma = dot(col, float3(0.299, 0.587, 0.114));
    col = lerp(float3(luma, luma, luma), col, grading.z);
    col = (col - 0.5) * grading.y + 0.5;
    col *= grading.x * tint.rgb;
    float vig = 1.0 - smoothstep(0.45, 1.32, length((uv - 0.5) * float2(1.15, 1.1)));
    col *= lerp(1.0, vig, saturate(grading.w));

    return float4(saturate(col), 1.0);
}
"#;
