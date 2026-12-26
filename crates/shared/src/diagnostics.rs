use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    path::PathBuf,
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::NTSTATUS,
        Networking::WinHttp::*,
        Security::Cryptography::{
            BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
            BCRYPT_SHA256_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash,
            BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCryptOpenAlgorithmProvider,
        },
    },
    core::PCWSTR,
};

use crate::{Fps, Scaling, Snapshot, config_dir, redact_user_paths, updater::Version};

const TELEMETRY_HOST: &str = "firestore.googleapis.com";
const DEFAULT_FIREBASE_PROJECT_ID: &str = "";
const DEFAULT_FIREBASE_DATABASE_ID: &str = "";

const MAX_MESSAGE_CHARS: usize = 400;
const MAX_BANNER_CHARS: usize = 140;
const MAX_PENDING_CRASH_BYTES: u64 = 8 * 1024;
const MAX_RESPONSE_BYTES: usize = 16 * 1024;
const MAX_CRASHES_PER_LAUNCH: usize = 3;
const CONNECT_TIMEOUT_MS: i32 = 2_000;
const IO_TIMEOUT_MS: i32 = 3_000;

fn firebase_project_id() -> &'static str {
    option_env!("KINETIK_FIREBASE_PROJECT_ID").unwrap_or(DEFAULT_FIREBASE_PROJECT_ID)
}

fn firebase_database_id() -> &'static str {
    option_env!("KINETIK_FIREBASE_DATABASE_ID").unwrap_or(DEFAULT_FIREBASE_DATABASE_ID)
}

/// Strictly validates that telemetry requests only ever hit `firestore.googleapis.com` over HTTPS.
/// Kept completely separate from `updater::TRUSTED_HOSTS` so updater trust is never broadened.
pub fn is_trusted_telemetry_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host_port = rest.split('/').next().unwrap_or("");
    if host_port.contains('@') || host_port.contains(':') {
        return false;
    }
    host_port.eq_ignore_ascii_case(TELEMETRY_HOST)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct RemoteFlags {
    pub banner_enabled: bool,
    pub banner_text: String,
    pub pause_auto_update: bool,
    pub recommended_version: String,
    pub disable_acrylic_default: bool,
}

#[derive(Debug, Default, Deserialize, Serialize)]
struct DiagnosticsState {
    install_hash: String,
    last_heartbeat_day: u64,
    last_crash_day: u64,
    crashes_sent_today: u32,
}

#[derive(Debug, Deserialize, Serialize)]
struct PendingCrash {
    source: String,
    severity: String,
    message: String,
    created_day: u64,
}

fn state_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("diagnostics-state.json"))
}

fn pending_crash_path(source: &str) -> Result<PathBuf> {
    let file_name = match source {
        "daemon" => "pending-crash-daemon.json",
        "studio" => "pending-crash-studio.json",
        _ => "pending-crash.json",
    };
    Ok(config_dir()?.join(file_name))
}

fn remote_flags_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("remote-flags.json"))
}

fn utc_day_stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Computes SHA-256 hex digest using Windows CNG (zero extra crates).
pub fn sha256_bytes_cng(bytes: &[u8]) -> Result<String> {
    struct AlgGuard(BCRYPT_ALG_HANDLE);
    impl Drop for AlgGuard {
        fn drop(&mut self) {
            // SAFETY: Handle was opened by BCryptOpenAlgorithmProvider.
            let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
        }
    }
    struct HashGuard(BCRYPT_HASH_HANDLE);
    impl Drop for HashGuard {
        fn drop(&mut self) {
            // SAFETY: Handle was created by BCryptCreateHash.
            let _ = unsafe { BCryptDestroyHash(self.0) };
        }
    }
    fn check_nt(status: NTSTATUS, op: &str) -> Result<()> {
        if status.0 < 0 {
            bail!("{op} failed (0x{:08X})", status.0 as u32);
        }
        Ok(())
    }

    let mut alg = BCRYPT_ALG_HANDLE::default();
    // SAFETY: Stack pointer receives opened algorithm provider handle.
    let status = unsafe {
        BCryptOpenAlgorithmProvider(
            &mut alg,
            BCRYPT_SHA256_ALGORITHM,
            PCWSTR::null(),
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
        )
    };
    check_nt(status, "BCryptOpenAlgorithmProvider")?;
    let _alg_guard = AlgGuard(alg);

    let mut hash = BCRYPT_HASH_HANDLE::default();
    // SAFETY: Stack pointer receives created hash handle; algorithm outlives it.
    let status = unsafe { BCryptCreateHash(alg, &mut hash, None, None, 0) };
    check_nt(status, "BCryptCreateHash")?;
    let _hash_guard = HashGuard(hash);

    if !bytes.is_empty() {
        // SAFETY: `hash` is valid and `bytes` is initialized.
        let status = unsafe { BCryptHashData(hash, bytes, 0) };
        check_nt(status, "BCryptHashData")?;
    }

    let mut digest = [0u8; 32];
    // SAFETY: SHA-256 produces exactly 32 bytes.
    let status = unsafe { BCryptFinishHash(hash, &mut digest, 0) };
    check_nt(status, "BCryptFinishHash")?;

    let mut hex = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

fn generate_install_hash() -> Result<String> {
    let mut entropy = Vec::with_capacity(64);
    for _ in 0..4 {
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_u64(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        );
        hasher.write_u32(std::process::id());
        entropy.extend_from_slice(&hasher.finish().to_le_bytes());
    }
    sha256_bytes_cng(&entropy)
}

fn load_state() -> DiagnosticsState {
    let Ok(path) = state_path() else {
        return DiagnosticsState::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return DiagnosticsState::default();
    };
    let mut state: DiagnosticsState = serde_json::from_str(&raw).unwrap_or_default();
    if !is_sha256_hex(&state.install_hash) {
        state.install_hash.clear();
    }
    state
}

fn save_state(state: &DiagnosticsState) {
    let Ok(dir) = config_dir() else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    if let Ok(path) = state_path()
        && let Ok(bytes) = serde_json::to_vec(state)
    {
        let _ = fs::write(path, bytes);
    }
}

/// Strictly scrubs user paths, usernames, hostnames, drive paths, UNC paths,
/// control characters, and private media/shader filenames before any upload.
pub fn sanitize_diagnostic_message(raw: &str) -> String {
    let mut text = redact_user_paths(raw);
    if let Ok(computer) = std::env::var("COMPUTERNAME")
        && computer.len() >= 2
    {
        text = crate::replace_ascii_case_insensitive(&text, &computer, "<host>");
    }

    let cleaned: String = text
        .chars()
        .map(|ch| if ch < ' ' || ch == '\x7f' { ' ' } else { ch })
        .collect();

    let scrubbed = redact_paths_with_spaces(&cleaned);

    let mut tokens = Vec::new();
    for part in scrubbed.split_whitespace() {
        let lower = part.to_ascii_lowercase();
        if looks_like_windows_drive_path(&lower) {
            tokens.push("<path>");
        } else if lower.starts_with("\\\\") {
            tokens.push("<netpath>");
        } else if looks_like_private_filename(&lower) {
            tokens.push("<file>");
        } else {
            tokens.push(part);
        }
    }

    let joined = tokens.join(" ");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        return "unspecified error".to_owned();
    }
    trimmed.chars().take(MAX_MESSAGE_CHARS).collect()
}

fn redact_paths_with_spaces(input: &str) -> String {
    const EXTS: [&str; 10] = [
        ".mp4", ".webm", ".mkv", ".avi", ".mov", ".wgsl", ".hlsl", ".spv", ".png", ".jpg",
    ];
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let is_drive = i + 2 < bytes.len()
            && input.is_char_boundary(i)
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
            && (i == 0
                || matches!(
                    bytes[i - 1],
                    b' ' | b'"' | b'\'' | b'(' | b'[' | b':' | b'=' | b',' | b';'
                ));
        let is_unc = i + 2 < bytes.len()
            && input.is_char_boundary(i)
            && bytes[i] == b'\\'
            && bytes[i + 1] == b'\\'
            && (i == 0
                || matches!(
                    bytes[i - 1],
                    b' ' | b'"' | b'\'' | b'(' | b'[' | b':' | b'=' | b',' | b';'
                ));
        if is_drive || is_unc {
            let quote = if i > 0 && (bytes[i - 1] == b'"' || bytes[i - 1] == b'\'') {
                Some(bytes[i - 1])
            } else {
                None
            };
            let rest = &input[i..];
            let mut end = None;
            if let Some(q) = quote
                && let Some(pos) = rest.find(q as char)
            {
                end = Some(pos);
            }
            if end.is_none() {
                let rest_lower = rest.to_ascii_lowercase();
                for ext in EXTS {
                    if let Some(pos) = rest_lower.find(ext) {
                        let candidate_end = pos + ext.len();
                        let next_ok = rest
                            .as_bytes()
                            .get(candidate_end)
                            .is_none_or(|b| !b.is_ascii_alphanumeric());
                        if next_ok {
                            let next =
                                end.map_or(candidate_end, |cur: usize| cur.min(candidate_end));
                            end = Some(next);
                        }
                    }
                }
            }
            if let Some(len) = end {
                out.push_str(if is_unc { "<netpath>" } else { "<path>" });
                i += len;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn looks_like_windows_drive_path(lower: &str) -> bool {
    let trimmed =
        lower.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';'));
    let bytes = trimmed.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

fn looks_like_private_filename(lower: &str) -> bool {
    const EXTENSIONS: [&str; 10] = [
        ".mp4", ".webm", ".mkv", ".avi", ".mov", ".wgsl", ".hlsl", ".spv", ".png", ".jpg",
    ];
    let trimmed = lower
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | ',' | ';' | ':'));
    EXTENSIONS.iter().any(|ext| trimmed.ends_with(ext))
}

fn sanitize_banner_text(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch < ' ' || ch == '\x7f' { ' ' } else { ch })
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_BANNER_CHARS)
        .collect()
}

/// Panic-hook-safe local writer. Performs ZERO network I/O and never blocks exit.
pub fn record_pending_crash(source: &str, severity: &str, raw_message: &str) {
    let safe_source = match source {
        "daemon" => "daemon",
        _ => "studio",
    };
    let safe_severity = match severity {
        "PANIC" => "PANIC",
        "WARN" => "WARN",
        _ => "ERROR",
    };
    let Ok(dir) = config_dir() else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    let Ok(path) = pending_crash_path(safe_source) else {
        return;
    };
    let payload = PendingCrash {
        source: safe_source.to_owned(),
        severity: safe_severity.to_owned(),
        message: sanitize_diagnostic_message(raw_message),
        created_day: utc_day_stamp(),
    };
    if let Ok(bytes) = serde_json::to_vec(&payload)
        && (bytes.len() as u64) <= MAX_PENDING_CRASH_BYTES
    {
        let _ = fs::write(path, bytes);
    }
}

/// Instant local-cache read so Studio startup never blocks on remote network calls.
pub fn load_cached_remote_flags() -> RemoteFlags {
    let Ok(path) = remote_flags_path() else {
        return RemoteFlags::default();
    };
    let Ok(raw) = fs::read_to_string(path) else {
        return RemoteFlags::default();
    };
    let mut flags: RemoteFlags = serde_json::from_str(&raw).unwrap_or_default();
    flags.banner_text = sanitize_banner_text(&flags.banner_text);
    if !flags.recommended_version.is_empty() && Version::parse(&flags.recommended_version).is_none()
    {
        flags.recommended_version.clear();
    }
    flags
}

fn save_cached_remote_flags(flags: &RemoteFlags) {
    let Ok(dir) = config_dir() else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    if let Ok(path) = remote_flags_path()
        && let Ok(bytes) = serde_json::to_vec(flags)
    {
        let _ = fs::write(path, bytes);
    }
}

fn normalize_semver(raw: &str) -> String {
    match Version::parse(raw) {
        Some(v) => v.to_string(),
        None => "0.0.0".to_owned(),
    }
}

fn arch_enum() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "x86" => "x86",
        "arm" => "arm",
        _ => "unknown",
    }
}

fn fps_enum(fps: Fps) -> &'static str {
    match fps {
        Fps::Auto => "auto",
        Fps::Fifteen => "15",
        Fps::TwentyFour => "24",
        Fps::Thirty => "30",
        Fps::FortyFive => "45",
        Fps::Sixty => "60",
        Fps::OneTwenty => "120",
        Fps::Monitor => "monitor",
    }
}

fn scaling_enum(scaling: Scaling) -> &'static str {
    match scaling {
        Scaling::Fill => "fill",
        Scaling::Fit => "fit",
        Scaling::Stretch => "stretch",
        Scaling::Span => "span",
    }
}

fn sanitize_gpu_vendor(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("nvidia") {
        "nvidia"
    } else if lower.contains("amd") || lower.contains("radeon") {
        "amd"
    } else if lower.contains("intel") {
        "intel"
    } else if lower.contains("qualcomm") || lower.contains("adreno") {
        "qualcomm"
    } else if lower.contains("warp") || lower.contains("software") || lower.contains("cpu") {
        "software"
    } else {
        "unknown"
    }
}

fn sanitize_gpu_backend(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("dx12") {
        "dx12"
    } else if lower.contains("vulkan") {
        "vulkan"
    } else if lower.contains("gl") {
        "gles"
    } else if lower.contains("warp") {
        "warp"
    } else {
        "unknown"
    }
}

/// Launches a single detached background sync ONLY when the user has opted in.
/// Drops silently on offline/firewall failures with zero UI banners or retries.
pub fn spawn_background_sync(
    snapshot: Snapshot,
    current_version: String,
    gpu_backend: String,
    gpu_vendor: String,
) {
    if !snapshot.config.diagnostics_enabled {
        return;
    }
    let _ = thread::Builder::new()
        .name("kinetikwall-diag".into())
        .spawn(move || {
            let _ = run_sync_once(&snapshot, &current_version, &gpu_backend, &gpu_vendor);
        });
}

fn run_sync_once(
    snapshot: &Snapshot,
    current_version: &str,
    gpu_backend: &str,
    gpu_vendor: &str,
) -> Result<()> {
    let today = utc_day_stamp();
    let mut state = load_state();
    if !is_sha256_hex(&state.install_hash) {
        state.install_hash = generate_install_hash()?;
    }
    if state.last_crash_day != today {
        state.last_crash_day = today;
        state.crashes_sent_today = 0;
    }

    // 1. Fetch tiny inert remote config (<= 5 flags, zero executable URLs).
    if let Ok(flags) = fetch_remote_flags() {
        save_cached_remote_flags(&flags);
    }

    let (os_family, os_build) = crate::windows_os_telemetry();
    let version = normalize_semver(current_version);
    let backend = sanitize_gpu_backend(gpu_backend);
    let vendor = sanitize_gpu_vendor(gpu_vendor);
    let display_count = snapshot.displays.len().min(16) as i64;

    // 2. Send at most 1 heartbeat per install per UTC day (enforced locally & by doc ID).
    if state.last_heartbeat_day != today {
        let primary_res = snapshot
            .displays
            .iter()
            .find(|d| d.primary)
            .or_else(|| snapshot.displays.first())
            .map(|d| format!("{}x{}", d.width.min(99_999), d.height.min(99_999)))
            .unwrap_or_else(|| "unknown".to_owned());
        let has_video = snapshot.config.library.iter().any(|w| w.kind.video());
        let has_shader = snapshot.config.library.iter().any(|w| w.kind.shader());
        let doc_id = sha256_bytes_cng(format!("{}_{today}", state.install_hash).as_bytes())?;
        let doc_name = format!(
            "projects/{}/databases/{}/documents/heartbeats/{doc_id}",
            firebase_project_id(),
            firebase_database_id()
        );
        let payload = json!({
            "writes": [{
                "update": {
                    "name": doc_name,
                    "fields": {
                        "install_hash": { "stringValue": state.install_hash },
                        "platform": { "stringValue": "windows" },
                        "version": { "stringValue": version },
                        "os_family": { "stringValue": os_family },
                        "os_build": { "stringValue": os_build },
                        "arch": { "stringValue": arch_enum() },
                        "gpu_vendor": { "stringValue": vendor },
                        "gpu_backend": { "stringValue": backend },
                        "display_count": { "integerValue": display_count.to_string() },
                        "primary_res": { "stringValue": primary_res },
                        "fps_mode": { "stringValue": fps_enum(snapshot.config.fps) },
                        "scaling_mode": { "stringValue": scaling_enum(snapshot.config.scaling) },
                        "audio_reactive": { "booleanValue": snapshot.config.audio_reactive },
                        "has_video": { "booleanValue": has_video },
                        "has_shader": { "booleanValue": has_shader }
                    }
                },
                "updateTransforms": [{
                    "fieldPath": "created_at",
                    "setToServerValue": "REQUEST_TIME"
                }],
                "currentDocument": { "exists": false }
            }]
        });
        let status = firestore_commit(&payload)?;
        // HTTP 200 (created) or 409 (already recorded for today) both finalize today's slot.
        if status == 200 || status == 409 {
            state.last_heartbeat_day = today;
        }
    }

    // 3. Flush per-source pending crashes written safely by earlier panic hooks.
    // Remove a file only after HTTP 200/409 (or if corrupt/oversized) so offline crashes retry next launch.
    for queue_source in ["daemon", "studio", "legacy"] {
        if (state.crashes_sent_today as usize) >= MAX_CRASHES_PER_LAUNCH {
            break;
        }
        let Ok(crash_path) = pending_crash_path(queue_source) else {
            continue;
        };
        if !crash_path.is_file() {
            continue;
        }
        let Ok(meta) = fs::metadata(&crash_path) else {
            continue;
        };
        if meta.len() > MAX_PENDING_CRASH_BYTES {
            let _ = fs::remove_file(&crash_path);
            continue;
        }
        let Ok(bytes) = fs::read(&crash_path) else {
            continue;
        };
        let Ok(pending) = serde_json::from_slice::<PendingCrash>(&bytes) else {
            let _ = fs::remove_file(&crash_path);
            continue;
        };

        let clean_msg = sanitize_diagnostic_message(&pending.message);
        let source = if pending.source == "daemon" {
            "daemon"
        } else {
            "studio"
        };
        let severity = match pending.severity.as_str() {
            "PANIC" => "PANIC",
            "WARN" => "WARN",
            _ => "ERROR",
        };
        let sig_prefix: String = clean_msg.chars().take(80).collect();
        let signature_hash = sha256_bytes_cng(
            format!("windows|{version}|{severity}|{source}|{sig_prefix}").as_bytes(),
        )?;
        let doc_id = sha256_bytes_cng(
            format!("{}_{signature_hash}_{today}", state.install_hash).as_bytes(),
        )?;
        let doc_name = format!(
            "projects/{}/databases/{}/documents/crashes/{doc_id}",
            firebase_project_id(),
            firebase_database_id()
        );
        let payload = json!({
            "writes": [{
                "update": {
                    "name": doc_name,
                    "fields": {
                        "signature_hash": { "stringValue": signature_hash },
                        "platform": { "stringValue": "windows" },
                        "version": { "stringValue": version },
                        "severity": { "stringValue": severity },
                        "source": { "stringValue": source },
                        "message": { "stringValue": clean_msg },
                        "os_build": { "stringValue": os_build },
                        "gpu_vendor": { "stringValue": vendor },
                        "gpu_backend": { "stringValue": backend },
                        "display_count": { "integerValue": display_count.to_string() },
                        "status": { "stringValue": "open" }
                    }
                },
                "updateTransforms": [{
                    "fieldPath": "created_at",
                    "setToServerValue": "REQUEST_TIME"
                }],
                "currentDocument": { "exists": false }
            }]
        });
        if let Ok(status) = firestore_commit(&payload)
            && (status == 200 || status == 409)
        {
            let _ = fs::remove_file(&crash_path);
            state.crashes_sent_today = state.crashes_sent_today.saturating_add(1);
        }
    }

    save_state(&state);
    Ok(())
}

struct WinHttpHandle(*mut core::ffi::c_void);
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Handle came from WinHttpOpen/Connect/OpenRequest.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn winhttp_request(method: &str, path: &str, body: Option<&[u8]>) -> Result<(u32, Vec<u8>)> {
    let full_url = format!("https://{TELEMETRY_HOST}{path}");
    if !is_trusted_telemetry_url(&full_url) {
        bail!("Blocked untrusted telemetry URL");
    }
    let agent = wide_null(&format!("KinetikWall/{}", crate::updater::CURRENT_VERSION));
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
        bail!("WinHttpOpen failed");
    }
    let host_w = wide_null(TELEMETRY_HOST);
    // SAFETY: Session handle is live; connects strictly to firestore.googleapis.com:443.
    let connect =
        WinHttpHandle(unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), 443, 0) });
    if connect.0.is_null() {
        bail!("WinHttpConnect failed");
    }
    let method_w = wide_null(method);
    let path_w = wide_null(path);
    // SAFETY: Connect handle is live; opens HTTPS request with OS TLS verification.
    let request = WinHttpHandle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            PCWSTR(method_w.as_ptr()),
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
    // Never follow redirects from telemetry endpoints.
    let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
    // SAFETY: Request handle is live; sets redirect policy and bounded timeouts.
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&never),
        )?;
        let _ = WinHttpSetTimeouts(
            request.0,
            CONNECT_TIMEOUT_MS,
            CONNECT_TIMEOUT_MS,
            IO_TIMEOUT_MS,
            IO_TIMEOUT_MS,
        );
    }

    let headers = wide_null(if body.is_some() {
        "Content-Type: application/json\r\nAccept: application/json\r\n"
    } else {
        "Accept: application/json\r\n"
    });
    let hdr_slice = &headers[..headers.len().saturating_sub(1)];
    let (opt_ptr, opt_len) = match body {
        Some(bytes) => (Some(bytes.as_ptr().cast()), bytes.len() as u32),
        None => (None, 0),
    };
    // SAFETY: Request handle, headers, and optional body live across the synchronous call.
    unsafe {
        WinHttpSendRequest(request.0, Some(hdr_slice), opt_ptr, opt_len, opt_len, 0)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
    }

    let mut status_code: u32 = 0;
    let mut len = std::mem::size_of::<u32>() as u32;
    let mut index = 0u32;
    // SAFETY: Queries numeric HTTP status code into stack u32.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut len,
            &mut index,
        )?;
    }

    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut bytes_read = 0u32;
        // SAFETY: Request handle is live and buffer is writable up to buf.len().
        unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut bytes_read,
            )?;
        }
        if bytes_read == 0 {
            break;
        }
        if out.len().saturating_add(bytes_read as usize) > MAX_RESPONSE_BYTES {
            bail!("Telemetry response exceeded size limit");
        }
        out.extend_from_slice(&buf[..bytes_read as usize]);
    }
    Ok((status_code, out))
}

fn firestore_commit(payload: &Value) -> Result<u32> {
    let body = serde_json::to_vec(payload)?;
    let path = format!(
        "/v1/projects/{}/databases/{}/documents:commit",
        firebase_project_id(),
        firebase_database_id()
    );
    let (status, _) = winhttp_request("POST", &path, Some(&body))?;
    Ok(status)
}

fn fetch_remote_flags() -> Result<RemoteFlags> {
    let path = format!(
        "/v1/projects/{}/databases/{}/documents/config/global",
        firebase_project_id(),
        firebase_database_id()
    );
    let (status, body) = winhttp_request("GET", &path, None)?;
    if status != 200 {
        bail!("Remote config returned HTTP {status}");
    }
    let parsed: Value = serde_json::from_slice(&body).context("Parse remote config JSON")?;
    let fields = parsed
        .get("fields")
        .and_then(Value::as_object)
        .context("Missing fields in remote config")?;
    let read_bool = |key: &str| {
        fields
            .get(key)
            .and_then(|v| v.get("booleanValue"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let read_str = |key: &str| {
        fields
            .get(key)
            .and_then(|v| v.get("stringValue"))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let recommended = read_str("recommended_version").trim().to_owned();
    let recommended_version = if Version::parse(&recommended).is_some() {
        recommended
    } else {
        String::new()
    };
    Ok(RemoteFlags {
        banner_enabled: read_bool("banner_enabled"),
        banner_text: sanitize_banner_text(read_str("banner_text")),
        pause_auto_update: read_bool("pause_auto_update"),
        recommended_version,
        disable_acrylic_default: read_bool("disable_acrylic_default"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_url_validator_locks_host() {
        assert!(is_trusted_telemetry_url(
            "https://firestore.googleapis.com/v1/projects/demo/databases/db/documents/config/global"
        ));
        assert!(!is_trusted_telemetry_url(
            "http://firestore.googleapis.com/v1/test"
        ));
        assert!(!is_trusted_telemetry_url(
            "https://api.github.com/repos/yadavsangeeta6230-sketch/Kinetik"
        ));
        assert!(!is_trusted_telemetry_url(
            "https://firestore.googleapis.com@evil.example/v1"
        ));
        assert!(!is_trusted_telemetry_url(
            "https://firestore.googleapis.com:8443/v1"
        ));
    }

    #[test]
    fn sanitize_strips_paths_files_and_caps_utf8_chars() {
        let raw = concat!(
            r"Failed loading C:\Users\Someone\Videos\PrivateAnime.mp4 ",
            r"on \\server\share\clip.mkv\nwith extra",
        );
        let clean = sanitize_diagnostic_message(raw);
        assert!(!clean.contains("Someone"));
        assert!(!clean.contains("PrivateAnime"));
        assert!(!clean.contains("server"));
        assert!(clean.contains("<path>"));
        assert!(clean.contains("<netpath>"));

        let spaced = concat!(
            r#"Open "C:\Users\Alice\My Videos\Private Clip.mp4" "#,
            r"or \\server\My Share\clip.mkv or D:\Clips\日本語 動画.mp4",
        );
        let clean_spaced = sanitize_diagnostic_message(spaced);
        assert!(!clean_spaced.contains("Alice"));
        assert!(!clean_spaced.contains("Private Clip"));
        assert!(!clean_spaced.contains("My Share"));
        assert!(!clean_spaced.contains("日本語"));
        assert!(clean_spaced.contains("<path>"));
        assert!(clean_spaced.contains("<netpath>"));

        let long_utf8 = "é".repeat(600);
        let capped = sanitize_diagnostic_message(&long_utf8);
        assert_eq!(capped.chars().count(), MAX_MESSAGE_CHARS);
    }

    #[test]
    fn sha256_bytes_cng_matches_known_vector() {
        assert_eq!(
            sha256_bytes_cng(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn pending_crash_paths_are_isolated_per_source() {
        let daemon = pending_crash_path("daemon").unwrap();
        let studio = pending_crash_path("studio").unwrap();
        let legacy = pending_crash_path("legacy").unwrap();
        assert_ne!(daemon, studio);
        assert_ne!(daemon, legacy);
        assert_ne!(studio, legacy);
        assert_eq!(
            daemon.file_name().and_then(|n| n.to_str()),
            Some("pending-crash-daemon.json")
        );
        assert_eq!(
            studio.file_name().and_then(|n| n.to_str()),
            Some("pending-crash-studio.json")
        );
    }
}
