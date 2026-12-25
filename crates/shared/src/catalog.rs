use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::{Win32::Networking::WinHttp::*, core::PCWSTR};

use crate::{config_dir, updater};

const FIRESTORE_HOST: &str = "firestore.googleapis.com";
const DEFAULT_FIREBASE_PROJECT_ID: &str = "";
const DEFAULT_FIREBASE_DATABASE_ID: &str = "";
const MAX_CATALOG_JSON_BYTES: usize = 512 * 1024;
const MAX_THUMB_BYTES: usize = 5 * 1024 * 1024;
const MAX_ASSET_BYTES: u64 = 250 * 1024 * 1024;
const CACHE_TTL_SECS: u64 = 15 * 60;
const MAX_REDIRECTS: usize = 5;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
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
    pub tags: Vec<String>,
    pub featured: bool,
}

#[derive(Debug, Deserialize, Serialize)]
struct CatalogCache {
    fetched_at_secs: u64,
    items: Vec<CatalogItem>,
}

fn firebase_project_id() -> &'static str {
    option_env!("KINETIK_FIREBASE_PROJECT_ID").unwrap_or(DEFAULT_FIREBASE_PROJECT_ID)
}

fn firebase_database_id() -> &'static str {
    option_env!("KINETIK_FIREBASE_DATABASE_ID").unwrap_or(DEFAULT_FIREBASE_DATABASE_ID)
}

pub fn catalog_cache_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("catalog-cache.json"))
}

pub fn catalog_downloads_dir() -> Result<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return Ok(PathBuf::from(local)
            .join("KinetikWall")
            .join("catalog-downloads"));
    }
    Ok(config_dir()?.join("catalog-downloads"))
}

pub fn catalog_thumbs_dir() -> Result<PathBuf> {
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return Ok(PathBuf::from(local).join("KinetikWall").join("catalog-thumbs"));
    }
    Ok(config_dir()?.join("catalog-thumbs"))
}

pub fn is_valid_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn is_valid_sha256_hex(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_vercel_blob_host(host: &str) -> bool {
    let lower = host.to_ascii_lowercase();
    let Some(sub) = lower.strip_suffix(".public.blob.vercel-storage.com") else {
        return false;
    };
    !sub.is_empty() && sub.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub fn is_trusted_download_url(url: &str) -> bool {
    let Ok((host, port, path)) = split_https_url(url) else {
        return false;
    };
    port == 443 && is_vercel_blob_host(&host) && path.len() > 1 && !url.contains("..")
}

pub fn is_trusted_thumb_url(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    let Ok((host, port, path)) = split_https_url(url) else {
        return false;
    };
    port == 443 && is_vercel_blob_host(&host) && path.len() > 1 && !url.contains("..")
}

fn is_stream_host_allowed(host: &str, port: u16) -> bool {
    port == 443 && is_vercel_blob_host(host)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn safe_extension_for_item(item: &CatalogItem) -> &'static str {
    let path_part = item.download_url.split('?').next().unwrap_or("");
    let ext = Path::new(path_part)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mp4" => "mp4",
        "webm" => "webm",
        "mkv" => "mkv",
        "wgsl" => "wgsl",
        "hlsl" => "hlsl",
        _ if item.kind == "shader" => "wgsl",
        _ => "mp4",
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn fs_string(fields: &Value, key: &str) -> String {
    fields
        .get(key)
        .and_then(|v| v.get("stringValue"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn fs_bool(fields: &Value, key: &str) -> bool {
    fields
        .get(key)
        .and_then(|v| v.get("booleanValue"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn fs_int(fields: &Value, key: &str) -> u64 {
    fields
        .get(key)
        .and_then(|v| v.get("integerValue"))
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| v.as_u64())
        })
        .unwrap_or(0)
}

fn fs_tags(fields: &Value) -> Vec<String> {
    fields
        .get("tags")
        .and_then(|v| v.get("arrayValue"))
        .and_then(|v| v.get("values"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.get("stringValue").and_then(Value::as_str))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .take(8)
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_firestore_catalog(json_body: &str, desktop_only: bool) -> Result<Vec<CatalogItem>> {
    let root: Value = serde_json::from_str(json_body).context("Parse catalog response JSON")?;
    let mut items = Vec::new();
    let Some(docs) = root.get("documents").and_then(Value::as_array) else {
        return Ok(items);
    };
    for doc in docs {
        let Some(name) = doc.get("name").and_then(Value::as_str) else {
            continue;
        };
        let id = name.rsplit('/').next().unwrap_or("");
        if !is_valid_safe_id(id) {
            continue;
        }
        let Some(fields) = doc.get("fields") else {
            continue;
        };
        if !fs_bool(fields, "enabled") {
            continue;
        }
        let platform = fs_string(fields, "platform");
        if desktop_only && !matches!(platform.as_str(), "all" | "desktop" | "windows") {
            continue;
        }
        let title = fs_string(fields, "title").trim().to_string();
        let kind = fs_string(fields, "kind");
        let size_bytes = fs_int(fields, "size_bytes");
        let sha256 = fs_string(fields, "sha256").trim().to_ascii_lowercase();
        let download_url = fs_string(fields, "download_url").trim().to_string();
        let thumb_url = fs_string(fields, "thumb_url").trim().to_string();
        if title.is_empty()
            || !matches!(kind.as_str(), "video" | "shader")
            || size_bytes == 0
            || size_bytes > MAX_ASSET_BYTES
            || !is_valid_sha256_hex(&sha256)
            || !is_trusted_download_url(&download_url)
            || !is_trusted_thumb_url(&thumb_url)
        {
            continue;
        }
        let resolution = {
            let r = fs_string(fields, "resolution").trim().to_string();
            if r.is_empty() { "unknown".into() } else { r }
        };
        items.push(CatalogItem {
            id: id.to_string(),
            title,
            kind,
            platform,
            resolution,
            size_bytes,
            sha256,
            download_url,
            thumb_url,
            tags: fs_tags(fields),
            featured: fs_bool(fields, "featured"),
        });
    }
    items.sort_by(|a, b| {
        b.featured
            .cmp(&a.featured)
            .then_with(|| a.title.cmp(&b.title))
    });
    Ok(items)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DownloadPhase {
    Progress { done: u64, total: u64 },
    Verifying,
}

pub fn load_cached_catalog_stale_ok() -> Option<Vec<CatalogItem>> {
    let path = catalog_cache_path().ok()?;
    let raw = fs::read_to_string(path).ok()?;
    let cache: CatalogCache = serde_json::from_str(&raw).ok()?;
    Some(cache.items)
}

pub fn load_cached_catalog() -> Option<Vec<CatalogItem>> {
    let path = catalog_cache_path().ok()?;
    let raw = fs::read_to_string(path).ok()?;
    let cache: CatalogCache = serde_json::from_str(&raw).ok()?;
    if now_secs().saturating_sub(cache.fetched_at_secs) > CACHE_TTL_SECS {
        return None;
    }
    Some(cache.items)
}

pub fn fetch_catalog(force_refresh: bool) -> Result<Vec<CatalogItem>> {
    if !force_refresh && let Some(cached) = load_cached_catalog() {
        return Ok(cached);
    }
    let project = firebase_project_id();
    let database = firebase_database_id();
    let url = format!(
        "https://{FIRESTORE_HOST}/v1/projects/{project}/databases/{database}/documents:runQuery"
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
    })
    .to_string();

    let raw = post_json_https(&url, &body, MAX_CATALOG_JSON_BYTES)?;
    // runQuery returns an array of `{ "document": { ... } }` objects.
    let entries: Vec<Value> = serde_json::from_str(&raw).context("Parse runQuery array")?;
    let docs: Vec<Value> = entries
        .into_iter()
        .filter_map(|e| e.get("document").cloned())
        .collect();
    let normalized = serde_json::json!({ "documents": docs }).to_string();
    let items = parse_firestore_catalog(&normalized, true)?;

    if let Ok(path) = catalog_cache_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let cache = CatalogCache {
            fetched_at_secs: now_secs(),
            items: items.clone(),
        };
        if let Ok(serialized) = serde_json::to_string(&cache) {
            let _ = fs::write(path, serialized);
        }
    }
    Ok(items)
}

pub fn read_cached_thumbnail(id: &str) -> Option<Vec<u8>> {
    if !is_valid_safe_id(id) {
        return None;
    }
    let dir = catalog_thumbs_dir().ok()?;
    let dest = dir.join(format!("{id}.img"));
    let meta = fs::metadata(&dest).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_THUMB_BYTES as u64 {
        let _ = fs::remove_file(&dest);
        return None;
    }
    fs::read(&dest).ok().filter(|bytes| !bytes.is_empty())
}

pub fn fetch_thumbnail_cached(item: &CatalogItem) -> Option<Vec<u8>> {
    if item.thumb_url.is_empty() || !is_trusted_thumb_url(&item.thumb_url) {
        return None;
    }
    if let Some(bytes) = read_cached_thumbnail(&item.id) {
        return Some(bytes);
    }
    let dir = catalog_thumbs_dir().ok()?;
    let _ = fs::create_dir_all(&dir);
    let dest = dir.join(format!("{}.img", item.id));
    let mut bytes = Vec::new();
    stream_https_get(
        &item.thumb_url,
        MAX_THUMB_BYTES as u64,
        &mut bytes,
        |_, _| {},
    )
    .ok()?;
    if bytes.is_empty() {
        return None;
    }
    let _ = fs::write(&dest, &bytes);
    Some(bytes)
}

pub fn download_catalog_item(
    item: &CatalogItem,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf> {
    download_catalog_item_with_phase(item, |phase| {
        if let DownloadPhase::Progress { done, total } = phase {
            on_progress(done, total);
        }
    })
}

pub fn download_catalog_item_with_phase(
    item: &CatalogItem,
    mut on_phase: impl FnMut(DownloadPhase),
) -> Result<PathBuf> {
    if !is_valid_safe_id(&item.id) {
        bail!("Invalid catalog item ID");
    }
    if !is_trusted_download_url(&item.download_url) {
        bail!("Untrusted catalog download URL");
    }
    if item.size_bytes == 0 || item.size_bytes > MAX_ASSET_BYTES {
        bail!("Catalog item size out of bounds");
    }
    if !is_valid_sha256_hex(&item.sha256) {
        bail!("Invalid catalog item SHA-256 digest");
    }
    let dir = catalog_downloads_dir()?;
    fs::create_dir_all(&dir)?;
    let ext = safe_extension_for_item(item);
    let final_path = dir.join(format!("{}.{}", item.id, ext));
    if final_path.is_file() {
        on_phase(DownloadPhase::Verifying);
        if updater::sha256_file_cng(&final_path).is_ok_and(|d| d.eq_ignore_ascii_case(&item.sha256))
        {
            on_phase(DownloadPhase::Progress {
                done: item.size_bytes,
                total: item.size_bytes,
            });
            return Ok(final_path);
        }
    }

    let part_path = dir.join(format!("{}.{}.part", item.id, ext));
    let _ = fs::remove_file(&part_path);
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)?;
        let expected = item.size_bytes;
        let written = stream_https_get(
            &item.download_url,
            MAX_ASSET_BYTES,
            &mut file,
            |done, total| {
                on_phase(DownloadPhase::Progress {
                    done,
                    total: total.max(expected),
                });
            },
        )?;
        file.flush()?;
        drop(file);
        if written == 0 {
            bail!("Downloaded file was empty");
        }
        on_phase(DownloadPhase::Verifying);
        let actual_sha = updater::sha256_file_cng(&part_path)?;
        if !actual_sha.eq_ignore_ascii_case(&item.sha256) {
            bail!("SHA-256 verification failed for {}", item.title);
        }
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&part_path, &final_path)?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    Ok(final_path)
}

struct WinHttpHandle(*mut core::ffi::c_void);
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Handle originated from WinHttpOpen/Connect/OpenRequest.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn split_https_url(url: &str) -> Result<(String, u16, String)> {
    let rest = url
        .strip_prefix("https://")
        .context("Only HTTPS URLs are allowed")?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        bail!("Invalid URL authority");
    }
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        (h, p.parse::<u16>().context("Invalid URL port")?)
    } else {
        (authority, 443u16)
    };
    if host.is_empty() {
        bail!("Missing URL host");
    }
    Ok((host.to_string(), port, path.to_string()))
}

fn post_json_https(url: &str, body: &str, max_bytes: usize) -> Result<String> {
    let (host, port, path) = split_https_url(url)?;
    if port != 443 || !host.eq_ignore_ascii_case(FIRESTORE_HOST) {
        bail!("Catalog API host not allowed");
    }
    let agent = wide_null(&format!("KinetikWall/{}", updater::CURRENT_VERSION));
    // SAFETY: Creates a WinHTTP session with OS proxy auto-detection.
    let session = WinHttpHandle(unsafe {
        WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        bail!("WinHttpOpen failed: {}", windows::core::Error::from_win32());
    }
    let host_w = wide_null(&host);
    let path_w = wide_null(&path);
    let verb_w = wide_null("POST");
    let connect =
        WinHttpHandle(unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0) });
    if connect.0.is_null() {
        bail!("WinHttpConnect failed");
    }
    let request = WinHttpHandle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if request.0.is_null() {
        bail!("WinHttpOpenRequest failed");
    }
    let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
    unsafe {
        let _ = WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&never),
        );
        let _ = WinHttpSetTimeouts(request.0, 4000, 4000, 5000, 8000);
    }
    let headers = wide_null("Content-Type: application/json\r\n");
    let payload = body.as_bytes();
    unsafe {
        WinHttpSendRequest(
            request.0,
            Some(&headers[..headers.len() - 1]),
            Some(payload.as_ptr().cast()),
            payload.len() as u32,
            payload.len() as u32,
            0,
        )
        .context("WinHttpSendRequest")?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())
            .context("WinHttpReceiveResponse")?;
    }
    let (status, _, _) = query_status_and_location(request.0)?;
    if status != 200 {
        bail!("Catalog server returned HTTP {status}");
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let mut avail = 0u32;
        unsafe {
            WinHttpQueryDataAvailable(request.0, &mut avail)?;
        }
        if avail == 0 {
            break;
        }
        let want = (avail as usize).min(buf.len());
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(request.0, buf.as_mut_ptr().cast(), want as u32, &mut read)?;
        }
        if read == 0 {
            break;
        }
        if out.len() + read as usize > max_bytes {
            bail!("Catalog response exceeded size limit");
        }
        out.extend_from_slice(&buf[..read as usize]);
    }
    String::from_utf8(out).context("Catalog response is not valid UTF-8")
}

fn stream_https_get<W: Write>(
    url: &str,
    max_bytes: u64,
    writer: &mut W,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<u64> {
    let agent = wide_null(&format!("KinetikWall/{}", updater::CURRENT_VERSION));
    let session = WinHttpHandle(unsafe {
        WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        bail!("WinHttpOpen failed");
    }

    let mut current_url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let (host, port, path) = split_https_url(&current_url)?;
        if !is_stream_host_allowed(&host, port) {
            bail!("Blocked untrusted download host: {host}");
        }
        let host_w = wide_null(&host);
        let path_w = wide_null(&path);
        let verb_w = wide_null("GET");
        let connect =
            WinHttpHandle(unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0) });
        if connect.0.is_null() {
            bail!("WinHttpConnect failed");
        }
        let request = WinHttpHandle(unsafe {
            WinHttpOpenRequest(
                connect.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        });
        if request.0.is_null() {
            bail!("WinHttpOpenRequest failed");
        }
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
        unsafe {
            let _ = WinHttpSetOption(
                Some(request.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&never),
            );
            let _ = WinHttpSetTimeouts(request.0, 4000, 5000, 10000, 15000);
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).context("WinHttpSendRequest")?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .context("WinHttpReceiveResponse")?;
        }
        let (status, content_len, location) = query_status_and_location(request.0)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let next = location.context("Redirect missing Location header")?;
            current_url = next;
            continue;
        }
        if status != 200 {
            bail!("Download server returned HTTP {status}");
        }
        if content_len > max_bytes {
            bail!("File exceeds maximum allowed size");
        }
        let mut total = 0u64;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            unsafe {
                WinHttpReadData(
                    request.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                )?;
            }
            if read == 0 {
                break;
            }
            total += read as u64;
            if total > max_bytes {
                bail!("Download exceeded size limit");
            }
            writer.write_all(&buf[..read as usize])?;
            on_progress(total, content_len);
        }
        return Ok(total);
    }
    bail!("Too many redirects")
}

fn query_status_and_location(
    request: *mut core::ffi::c_void,
) -> Result<(u32, u64, Option<String>)> {
    let mut status_code = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut len,
            &mut index,
        )
        .context("Query HTTP status")?;
    }
    let mut content_length = 0u64;
    let mut cl_buf = [0u16; 64];
    let mut cl_bytes = (cl_buf.len() * 2) as u32;
    let mut cl_idx = 0u32;
    if unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_CONTENT_LENGTH,
            PCWSTR::null(),
            Some(cl_buf.as_mut_ptr().cast()),
            &mut cl_bytes,
            &mut cl_idx,
        )
    }
    .is_ok()
    {
        let chars = (cl_bytes as usize) / 2;
        if let Ok(parsed) = String::from_utf16_lossy(&cl_buf[..chars])
            .trim_matches('\0')
            .trim()
            .parse::<u64>()
        {
            content_length = parsed;
        }
    }
    let mut location = None;
    if matches!(status_code, 301 | 302 | 303 | 307 | 308) {
        let mut loc_buf = [0u16; 2048];
        let mut loc_bytes = (loc_buf.len() * 2) as u32;
        let mut loc_idx = 0u32;
        if unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(loc_buf.as_mut_ptr().cast()),
                &mut loc_bytes,
                &mut loc_idx,
            )
        }
        .is_ok()
        {
            let chars = (loc_bytes as usize) / 2;
            let text = String::from_utf16_lossy(&loc_buf[..chars])
                .trim_matches('\0')
                .trim()
                .to_string();
            if !text.is_empty() {
                location = Some(text);
            }
        }
    }
    Ok((status_code, content_length, location))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_catalog_urls_and_rejects_untrusted() {
        assert!(is_trusted_download_url(
            "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/demo/clip.mp4"
        ));
        assert!(!is_trusted_download_url(
            "http://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/demo/clip.mp4"
        ));
        assert!(!is_trusted_download_url(
            "https://github.com/kinetik-labs/Kinetik-Wallpapers/releases/download/pack-01/clip.mp4"
        ));
        assert!(!is_trusted_download_url("https://evil.example/clip.mp4"));
        assert!(is_trusted_thumb_url(""));
        assert!(is_trusted_thumb_url(
            "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/thumbs/a.jpg"
        ));
        assert!(!is_trusted_thumb_url("https://evil.example/thumb.jpg"));
        assert!(is_stream_host_allowed(
            "nlmlzrhabu8e3fid.public.blob.vercel-storage.com",
            443
        ));
        assert!(!is_stream_host_allowed(
            "nlmlzrhabu8e3fid.public.blob.vercel-storage.com",
            80
        ));
        assert!(!is_stream_host_allowed("evil.example", 443));
    }

    #[test]
    fn parses_firestore_catalog_and_filters_desktop() {
        let digest = "a".repeat(64);
        let body = serde_json::json!({
            "documents": [
                {
                    "name": "projects/p/databases/d/documents/catalog/ok-desktop",
                    "fields": {
                        "title": { "stringValue": "Cobalt Horizon" },
                        "kind": { "stringValue": "shader" },
                        "platform": { "stringValue": "desktop" },
                        "resolution": { "stringValue": "1920x1080" },
                        "size_bytes": { "integerValue": "2048" },
                        "sha256": { "stringValue": digest },
                        "download_url": { "stringValue": "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/cobalt/cobalt.wgsl" },
                        "thumb_url": { "stringValue": "" },
                        "featured": { "booleanValue": true },
                        "enabled": { "booleanValue": true }
                    }
                },
                {
                    "name": "projects/p/databases/d/documents/catalog/mobile-only",
                    "fields": {
                        "title": { "stringValue": "Mobile Clip" },
                        "kind": { "stringValue": "video" },
                        "platform": { "stringValue": "mobile" },
                        "size_bytes": { "integerValue": "2048" },
                        "sha256": { "stringValue": digest },
                        "download_url": { "stringValue": "https://nlmlzrhabu8e3fid.public.blob.vercel-storage.com/wallpapers/m/m.mp4" },
                        "enabled": { "booleanValue": true }
                    }
                }
            ]
        })
        .to_string();
        let items = parse_firestore_catalog(&body, true).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "ok-desktop");
        assert!(items[0].featured);
    }
}
