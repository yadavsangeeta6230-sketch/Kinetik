use std::{
    fs::{self, File},
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{APP_VERSION, config_dir};

pub const CURRENT_VERSION: &str = APP_VERSION;
const RELEASES_URL: &str = "https://api.github.com/repos/aamir-dev7/M7Wall/releases?per_page=20";
const RELEASE_TAG_PREFIX: &str = "linux-v";
const CHECKSUM_NAME: &str = "SHA256SUMS.txt";
const MAX_API_BYTES: u64 = 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 64 * 1024;
const MIN_ASSET_BYTES: u64 = 256 * 1024;
const MAX_ASSET_BYTES: u64 = 150 * 1024 * 1024;
const RETRY_COOLDOWN_SECS: u64 = 15 * 60;
const TRUSTED_HOSTS: [&str; 4] = [
    "api.github.com",
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let clean = trimmed
            .strip_prefix(RELEASE_TAG_PREFIX)
            .or_else(|| trimmed.strip_prefix('v'))
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        if clean.is_empty() || clean.contains(['-', '+']) {
            return None;
        }
        let mut parts = clean.split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        let patch = parts.next()?.parse::<u32>().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

#[derive(Clone, Debug)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub release_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub expected_sha256: String,
    pub is_appimage: bool,
}

#[derive(Debug, Deserialize)]
struct ReleasePayload {
    tag_name: String,
    draft: bool,
    html_url: String,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct UpdateState {
    last_version: String,
    attempted_at_secs: u64,
}

pub fn is_trusted_github_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    TRUSTED_HOSTS
        .iter()
        .any(|host| authority.eq_ignore_ascii_case(host))
}

pub fn running_appimage_path() -> Option<PathBuf> {
    let raw = std::env::var_os("APPIMAGE")?;
    let path = PathBuf::from(raw);
    path.is_file().then_some(path)
}

fn updates_dir() -> Result<PathBuf> {
    if let Some(cache) = std::env::var_os("XDG_CACHE_HOME")
        && !cache.is_empty()
    {
        return Ok(PathBuf::from(cache).join("m7wall").join("updates"));
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return Ok(PathBuf::from(home)
            .join(".cache")
            .join("m7wall")
            .join("updates"));
    }
    Ok(config_dir()?.join("updates"))
}

fn state_path() -> Result<PathBuf> {
    Ok(updates_dir()?.join("state.json"))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn recently_failed(version: &str) -> bool {
    let Ok(path) = state_path() else {
        return false;
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(state) = serde_json::from_str::<UpdateState>(&raw) else {
        return false;
    };
    state.last_version == version
        && now_secs().saturating_sub(state.attempted_at_secs) < RETRY_COOLDOWN_SECS
}

pub fn record_attempt(version: &str) {
    if let Ok(dir) = updates_dir() {
        let _ = fs::create_dir_all(&dir);
        let state = UpdateState {
            last_version: version.to_owned(),
            attempted_at_secs: now_secs(),
        };
        if let Ok(bytes) = serde_json::to_vec(&state) {
            let _ = fs::write(dir.join("state.json"), bytes);
        }
    }
}

pub fn cleanup_old_updates() {
    let Ok(dir) = updates_dir() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".part") || name.ends_with(".AppImage") || name.ends_with(".deb") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(5))
        .timeout_read(std::time::Duration::from_secs(30))
        .redirects(0)
        .build()
}

fn get_following_trusted_redirects(url: &str) -> Result<ureq::Response> {
    let http = agent();
    let mut current = url.to_owned();
    for _ in 0..=5 {
        if !is_trusted_github_url(&current) {
            bail!("Blocked untrusted update URL");
        }
        let mut req = http.get(&current).set(
            "User-Agent",
            &format!("M7Wallpaper-Linux/{CURRENT_VERSION}"),
        );
        if current.starts_with("https://api.github.com/") {
            req = req.set("Accept", "application/vnd.github+json");
        }
        let resp = req.call();
        match resp {
            Ok(r) if (300..400).contains(&r.status()) => {
                let next = r
                    .header("Location")
                    .context("Update redirect missing Location header")?;
                current = next.to_owned();
            }
            Ok(r) => return Ok(r),
            Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => {
                let next = r
                    .header("Location")
                    .context("Update redirect missing Location header")?;
                current = next.to_owned();
            }
            Err(e) => return Err(e.into()),
        }
    }
    bail!("Too many redirects while checking updates")
}

fn read_bounded(resp: ureq::Response, max_bytes: u64) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    resp.into_reader()
        .take(max_bytes + 1)
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > max_bytes {
        bail!("Update response exceeded size limit");
    }
    Ok(buf)
}

fn parse_checksum(sums_text: &str, file_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(digest), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let clean = name.trim_start_matches('*').trim_start_matches("./");
        if clean == file_name && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

pub fn check_latest() -> Result<Option<UpdateInfo>> {
    let current = Version::parse(CURRENT_VERSION).context("Invalid local version")?;
    let resp = get_following_trusted_redirects(RELEASES_URL)?;
    if resp.status() != 200 {
        bail!("GitHub releases returned HTTP {}", resp.status());
    }
    let body = read_bounded(resp, MAX_API_BYTES)?;
    let releases: Vec<ReleasePayload> = serde_json::from_slice(&body)?;
    let prefer_appimage = running_appimage_path().is_some();

    let mut best: Option<(Version, ReleasePayload)> = None;
    for rel in releases {
        if rel.draft || !rel.tag_name.starts_with(RELEASE_TAG_PREFIX) {
            continue;
        }
        let Some(ver) = Version::parse(&rel.tag_name) else {
            continue;
        };
        if ver <= current {
            continue;
        }
        if best.as_ref().is_none_or(|(b, _)| ver > *b) {
            best = Some((ver, rel));
        }
    }
    let Some((ver, rel)) = best else {
        return Ok(None);
    };

    let sums_asset = rel
        .assets
        .iter()
        .find(|a| a.name == CHECKSUM_NAME)
        .context("Linux release is missing SHA256SUMS.txt")?;
    let appimage_asset = rel.assets.iter().find(|a| a.name.ends_with(".AppImage"));
    let deb_asset = rel.assets.iter().find(|a| a.name.ends_with(".deb"));
    let asset = if prefer_appimage {
        appimage_asset.or(deb_asset)
    } else {
        deb_asset.or(appimage_asset)
    }
    .context("Linux release is missing .AppImage / .deb asset")?;

    if !is_trusted_github_url(&asset.browser_download_url)
        || !is_trusted_github_url(&sums_asset.browser_download_url)
        || !is_trusted_github_url(&rel.html_url)
    {
        bail!("Release URL is not on a trusted GitHub host");
    }
    if asset.size < MIN_ASSET_BYTES || asset.size > MAX_ASSET_BYTES {
        bail!("Release asset size is outside safe bounds");
    }

    let sums_resp = get_following_trusted_redirects(&sums_asset.browser_download_url)?;
    let sums_bytes = read_bounded(sums_resp, MAX_SUMS_BYTES)?;
    let sums_text = String::from_utf8(sums_bytes).context("SHA256SUMS.txt must be UTF-8")?;
    let expected_sha256 = parse_checksum(&sums_text, &asset.name)
        .context("SHA256SUMS.txt is missing digest for selected package")?;

    Ok(Some(UpdateInfo {
        version: format!("{}.{}.{}", ver.major, ver.minor, ver.patch),
        tag: rel.tag_name,
        release_url: rel.html_url,
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        expected_sha256,
        is_appimage: asset.name.ends_with(".AppImage"),
    }))
}

pub fn download_and_verify<F>(info: &UpdateInfo, mut on_progress: F) -> Result<PathBuf>
where
    F: FnMut(u64, u64),
{
    if !is_trusted_github_url(&info.asset_url) {
        bail!("Untrusted update download URL");
    }
    let dir = updates_dir()?;
    fs::create_dir_all(&dir)?;
    let safe_name = Path::new(&info.asset_name)
        .file_name()
        .context("Invalid update filename")?
        .to_string_lossy()
        .into_owned();
    let final_path = dir.join(&safe_name);
    let part_path = dir.join(format!("{safe_name}.part"));

    let resp = get_following_trusted_redirects(&info.asset_url)?;
    if resp.status() != 200 {
        bail!("Download failed with HTTP {}", resp.status());
    }

    let mut reader = resp.into_reader();
    let mut file = File::create(&part_path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    let mut last_reported = 0u64;

    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > MAX_ASSET_BYTES {
            drop(file);
            let _ = fs::remove_file(&part_path);
            bail!("Update download exceeded size limit");
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        if total.saturating_sub(last_reported) >= 256 * 1024 {
            last_reported = total;
            on_progress(total, info.asset_size);
        }
    }
    on_progress(total, info.asset_size.max(total));
    file.sync_all()?;
    drop(file);

    if total < MIN_ASSET_BYTES {
        let _ = fs::remove_file(&part_path);
        bail!("Downloaded update package is too small");
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual != info.expected_sha256 {
        let _ = fs::remove_file(&part_path);
        bail!("SHA-256 verification failed; update discarded");
    }
    fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

pub fn apply_appimage_and_relaunch(downloaded: &Path) -> Result<()> {
    let current = running_appimage_path().context("Not running from an AppImage")?;
    let parent = current
        .parent()
        .context("AppImage has no parent directory")?;
    let staged = parent.join(format!(".m7wall-update-{}.AppImage", std::process::id()));
    let apply = (|| -> Result<()> {
        fs::copy(downloaded, &staged)?;
        let mut perms = fs::metadata(&staged)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&staged, perms)?;
        fs::rename(&staged, &current)?;
        Ok(())
    })();
    if let Err(err) = apply {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    // Ask the old daemon to exit cleanly so the updated AppImage does not collide with it.
    let _ = crate::send_command(&crate::Command::Exit);
    std::thread::sleep(std::time::Duration::from_millis(300));
    Command::new(&current)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

pub fn open_url(url: &str) {
    if !is_trusted_github_url(url) {
        return;
    }
    let _ = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linux_tags_only_for_prefix() {
        assert_eq!(
            Version::parse("linux-v0.2.3"),
            Some(Version {
                major: 0,
                minor: 2,
                patch: 3
            })
        );
        assert!(Version::parse("linux-v0.2.3-rc1").is_none());
    }

    #[test]
    fn checksum_parser_matches_exact_filename() {
        let digest = "a".repeat(64);
        let text = format!("{digest}  ./M7Wallpaper-0.2.0-x86_64.AppImage\n");
        assert_eq!(
            parse_checksum(&text, "M7Wallpaper-0.2.0-x86_64.AppImage"),
            Some(digest)
        );
    }

    #[test]
    fn rejects_untrusted_hosts() {
        assert!(!is_trusted_github_url("http://github.com/a/b"));
        assert!(!is_trusted_github_url("https://evil.example/a.AppImage"));
        assert!(is_trusted_github_url(
            "https://github.com/aamir-dev7/M7Wall/releases/tag/linux-v0.1.0"
        ));
    }
}
