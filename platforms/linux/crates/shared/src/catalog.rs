use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{APP_VERSION, config_dir};

const FIRESTORE_HOST: &str = "firestore.googleapis.com";
const PROJECT_ID: &str = "gen-lang-client-0098076593";
const DATABASE_ID: &str = "ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366";
const CACHE_TTL_SECS: u64 = 15 * 60;
const MAX_QUERY_BYTES: u64 = 2 * 1024 * 1024;
const MAX_THUMB_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ITEM_BYTES: u64 = 262_144_000;

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
pub struct CatalogItem {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub platform: String,
    pub resolution: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub download_url: String,
    pub thumb_url: String,
    pub featured: bool,
}

pub fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn is_valid_id(id: &str) -> bool {
    (3..=48).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn split_https_host_path(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return None;
    }
    Some((authority, path))
}

fn is_vercel_blob_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    let Some(sub) = lower.strip_suffix(".public.blob.vercel-storage.com") else {
        return false;
    };
    !sub.is_empty() && sub.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn is_valid_download_url(url: &str) -> bool {
    if url.contains("..") || url.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }
    let Some((host, path)) = split_https_host_path(url) else {
        return false;
    };
    is_vercel_blob_host(host) && path.len() > 1
}

pub fn is_valid_thumb_url(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    if url.contains("..") || url.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }
    let Some((host, path)) = split_https_host_path(url) else {
        return false;
    };
    is_vercel_blob_host(host) && path.len() > 1
}

fn is_trusted_redirect_host(url: &str) -> bool {
    let Some((host, _)) = split_https_host_path(url) else {
        return false;
    };
    is_vercel_blob_host(host)
}

fn safe_extension(item: &CatalogItem) -> &'static str {
    let path = item.download_url.split(['?', '#']).next().unwrap_or("");
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if item.kind == "shader" {
        match ext.as_str() {
            "wgsl" => "wgsl",
            "glsl" => "glsl",
            "frag" => "frag",
            _ => "wgsl",
        }
    } else {
        match ext.as_str() {
            "mp4" => "mp4",
            "webm" => "webm",
            "mkv" => "mkv",
            _ => "mp4",
        }
    }
}

fn cache_base_dir() -> Result<PathBuf> {
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME")
        && !cache.is_empty()
    {
        return Ok(PathBuf::from(cache).join("m7wall"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Ok(PathBuf::from(home).join(".cache").join("m7wall"));
    }
    config_dir()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(30))
        .redirects(0)
        .build()
}

fn get_following_trusted_redirects(url: &str, initial_is_thumb: bool) -> Result<ureq::Response> {
    let agent = http_agent();
    let mut current = url.to_owned();
    for hop in 0..=5 {
        let allowed = if hop == 0 {
            if initial_is_thumb {
                is_valid_thumb_url(&current)
            } else {
                is_valid_download_url(&current)
            }
        } else {
            is_trusted_redirect_host(&current)
        };
        if !allowed {
            bail!("Blocked untrusted catalog URL");
        }
        let resp = agent
            .get(&current)
            .set("User-Agent", &format!("M7Wallpaper-Linux/{APP_VERSION}"))
            .call();
        match resp {
            Ok(r) if (300..400).contains(&r.status()) => {
                let next = r
                    .header("Location")
                    .context("Catalog redirect missing Location header")?;
                current = next.to_owned();
            }
            Ok(r) => return Ok(r),
            Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => {
                let next = r
                    .header("Location")
                    .context("Catalog redirect missing Location header")?;
                current = next.to_owned();
            }
            Err(err) => return Err(anyhow::anyhow!("Catalog HTTP error: {err}")),
        }
    }
    bail!("Too many redirects")
}

fn fs_str<'a>(fields: &'a serde_json::Map<String, Value>, key: &str) -> &'a str {
    fields
        .get(key)
        .and_then(|v| v.get("stringValue"))
        .and_then(Value::as_str)
        .unwrap_or("")
}

fn fs_bool(fields: &serde_json::Map<String, Value>, key: &str) -> bool {
    fields
        .get(key)
        .and_then(|v| v.get("booleanValue"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn fs_u64(fields: &serde_json::Map<String, Value>, key: &str) -> u64 {
    fields
        .get(key)
        .and_then(|v| v.get("integerValue"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn parse_run_query_response(raw: &str) -> Result<Vec<CatalogItem>> {
    let rows: Vec<Value> = serde_json::from_str(raw).context("Invalid catalog JSON")?;
    let mut items = Vec::new();
    for row in rows {
        let Some(doc) = row.get("document") else {
            continue;
        };
        let name = doc.get("name").and_then(Value::as_str).unwrap_or("");
        let id = name.rsplit('/').next().unwrap_or("").trim();
        if !is_valid_id(id) {
            continue;
        }
        let Some(fields) = doc.get("fields").and_then(Value::as_object) else {
            continue;
        };
        if !fs_bool(fields, "enabled") {
            continue;
        }
        let platform = match fs_str(fields, "platform") {
            "" => "all",
            other => other,
        };
        if platform != "all" && platform != "desktop" && platform != "linux" {
            continue;
        }
        let kind = fs_str(fields, "kind");
        if kind != "video" && kind != "shader" {
            continue;
        }
        let title = fs_str(fields, "title").trim();
        if title.is_empty() {
            continue;
        }
        let size_bytes = fs_u64(fields, "size_bytes");
        if size_bytes == 0 || size_bytes > MAX_ITEM_BYTES {
            continue;
        }
        let sha256 = fs_str(fields, "sha256").trim().to_ascii_lowercase();
        if !is_valid_sha256(&sha256) {
            continue;
        }
        let download_url = fs_str(fields, "download_url").trim();
        if !is_valid_download_url(download_url) {
            continue;
        }
        let thumb_url = fs_str(fields, "thumb_url").trim();
        if !is_valid_thumb_url(thumb_url) {
            continue;
        }
        let resolution = match fs_str(fields, "resolution").trim() {
            "" => "HD",
            other => other,
        };
        items.push(CatalogItem {
            id: id.to_owned(),
            title: title.chars().take(80).collect(),
            kind: kind.to_owned(),
            platform: platform.to_owned(),
            resolution: resolution.chars().take(24).collect(),
            size_bytes,
            sha256,
            download_url: download_url.to_owned(),
            thumb_url: thumb_url.to_owned(),
            featured: fs_bool(fields, "featured"),
        });
    }
    items.sort_by(|a, b| {
        b.featured.cmp(&a.featured).then_with(|| {
            a.title
                .to_ascii_lowercase()
                .cmp(&b.title.to_ascii_lowercase())
        })
    });
    Ok(items)
}

pub fn fetch_catalog(force_refresh: bool) -> Result<Vec<CatalogItem>> {
    let base = cache_base_dir()?;
    let cache_path = base.join("catalog-cache.json");
    if !force_refresh
        && let Ok(meta) = fs::metadata(&cache_path)
        && let Ok(modified) = meta.modified()
        && let Ok(age) = modified.elapsed()
        && age.as_secs() < CACHE_TTL_SECS
        && let Ok(raw) = fs::read_to_string(&cache_path)
        && let Ok(items) = parse_run_query_response(&raw)
    {
        return Ok(items);
    }

    let url = format!(
        "https://{FIRESTORE_HOST}/v1/projects/{PROJECT_ID}/databases/{DATABASE_ID}/documents:runQuery"
    );
    let body = serde_json::json!({
        "structuredQuery": {
            "from": [{ "collectionId": "catalog" }],
            "where": {
                "fieldFilter": {
                    "field": { "fieldPath": "enabled" },
                    "op": "EQUAL",
                    "value": { "booleanValue": true }
                }
            },
            "limit": 100
        }
    });
    let resp = http_agent()
        .post(&url)
        .set("Content-Type", "application/json")
        .set("User-Agent", &format!("M7Wallpaper-Linux/{APP_VERSION}"))
        .send_json(body)
        .context("Catalog request failed")?;
    if resp.status() != 200 {
        bail!("Catalog request failed (HTTP {})", resp.status());
    }
    let mut raw = String::new();
    resp.into_reader()
        .take(MAX_QUERY_BYTES)
        .read_to_string(&mut raw)
        .context("Reading catalog response failed")?;
    let items = parse_run_query_response(&raw)?;
    let _ = fs::create_dir_all(&base);
    let tmp = base.join(format!("catalog-cache.{}.tmp", now_secs()));
    if fs::write(&tmp, raw.as_bytes()).is_ok() {
        let _ = fs::rename(&tmp, &cache_path);
    }
    Ok(items)
}

pub fn fetch_thumbnail(item: &CatalogItem) -> Result<Vec<u8>> {
    if item.thumb_url.is_empty() || !is_valid_thumb_url(&item.thumb_url) || !is_valid_id(&item.id) {
        bail!("No valid thumbnail URL");
    }
    let dir = cache_base_dir()?.join("catalog-thumbs");
    let path = dir.join(format!("{}.img", item.id));
    if path.is_file()
        && let Ok(bytes) = fs::read(&path)
        && bytes.len() > 128
    {
        return Ok(bytes);
    }
    let resp = get_following_trusted_redirects(&item.thumb_url, true)?;
    if resp.status() != 200 {
        bail!("Thumbnail HTTP {}", resp.status());
    }
    let mut bytes = Vec::new();
    resp.into_reader()
        .take(MAX_THUMB_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_THUMB_BYTES {
        bail!("Invalid thumbnail size");
    }
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(&path, &bytes);
    Ok(bytes)
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

pub fn download_verified<F>(item: &CatalogItem, mut on_progress: F) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    if !is_valid_id(&item.id) || !is_valid_download_url(&item.download_url) {
        bail!("Blocked untrusted catalog item");
    }
    if !is_valid_sha256(&item.sha256) || item.size_bytes == 0 || item.size_bytes > MAX_ITEM_BYTES {
        bail!("Invalid catalog integrity metadata");
    }
    let dir = cache_base_dir()?.join("catalog-downloads");
    fs::create_dir_all(&dir)?;
    let ext = safe_extension(item);
    let final_path = dir.join(format!("{}.{}", item.id, ext));
    if final_path.is_file()
        && sha256_file(&final_path).is_ok_and(|d| d.eq_ignore_ascii_case(&item.sha256))
    {
        on_progress(item.size_bytes, item.size_bytes);
        return Ok(final_path);
    }
    let part_path = dir.join(format!("{}.{ext}.part", item.id));
    let result = (|| -> Result<PathBuf> {
        let resp = get_following_trusted_redirects(&item.download_url, false)?;
        if resp.status() != 200 {
            bail!("Download failed (HTTP {})", resp.status());
        }
        let expected_total = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(item.size_bytes);
        if expected_total > MAX_ITEM_BYTES {
            bail!("File exceeds max catalog size");
        }
        let mut reader = resp.into_reader();
        let mut out = File::create(&part_path)?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 32 * 1024];
        let mut total = 0u64;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > MAX_ITEM_BYTES {
                bail!("Download exceeded size cap");
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            on_progress(total, expected_total);
        }
        out.sync_all()?;
        drop(out);
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            hex.push_str(&format!("{b:02x}"));
        }
        if !hex.eq_ignore_ascii_case(&item.sha256) {
            bail!("Checksum mismatch — download discarded");
        }
        fs::rename(&part_path, &final_path)?;
        Ok(final_path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_catalog_urls_and_rejects_untrusted() {
        assert!(is_valid_download_url(
            "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/a/a.wgsl"
        ));
        assert!(!is_valid_download_url(
            "http://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/a/a.wgsl"
        ));
        assert!(!is_valid_download_url(
            "https://github.com/aamir-dev7/M7Wall-Wallpapers/releases/download/pack-01/a.wgsl"
        ));
        assert!(!is_valid_download_url("https://evil.example.com/a.wgsl"));
        assert!(is_valid_thumb_url(""));
        assert!(is_valid_thumb_url(
            "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/thumbs/t.jpg"
        ));
        assert!(!is_valid_thumb_url("https://evil.example.com/t.jpg"));
    }

    #[test]
    fn parses_firestore_catalog_and_filters_desktop() {
        let sha = "b".repeat(64);
        let raw = format!(
            r#"[
              {{
                "document": {{
                  "name": "projects/p/databases/d/documents/catalog/desk_1",
                  "fields": {{
                    "title": {{"stringValue": "Aurora"}},
                    "kind": {{"stringValue": "shader"}},
                    "platform": {{"stringValue": "desktop"}},
                    "resolution": {{"stringValue": "3840x2160"}},
                    "size_bytes": {{"integerValue": "1024"}},
                    "sha256": {{"stringValue": "{sha}"}},
                    "download_url": {{"stringValue": "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/aurora/aurora.wgsl"}},
                    "thumb_url": {{"stringValue": ""}},
                    "featured": {{"booleanValue": true}},
                    "enabled": {{"booleanValue": true}}
                  }}
                }}
              }},
              {{
                "document": {{
                  "name": "projects/p/databases/d/documents/catalog/mob_only",
                  "fields": {{
                    "title": {{"stringValue": "Phone Only"}},
                    "kind": {{"stringValue": "video"}},
                    "platform": {{"stringValue": "mobile"}},
                    "size_bytes": {{"integerValue": "2048"}},
                    "sha256": {{"stringValue": "{sha}"}},
                    "download_url": {{"stringValue": "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/p/p.mp4"}},
                    "enabled": {{"booleanValue": true}}
                  }}
                }}
              }}
            ]"#
        );
        let items = parse_run_query_response(&raw).expect("parse ok");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "desk_1");
        assert_eq!(items[0].title, "Aurora");
    }
}
