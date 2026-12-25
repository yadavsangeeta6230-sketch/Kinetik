use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    path::PathBuf,
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{APP_VERSION, DisplayServer, Fps, Scaling, Snapshot, config_dir, redact_user_paths};

const TELEMETRY_HOST: &str = "firestore.googleapis.com";
const DEFAULT_PROJECT_ID: &str = "gen-lang-client-0098076593";
const DEFAULT_DATABASE_ID: &str = "ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366";

const MAX_MESSAGE_CHARS: usize = 400;
const MAX_PENDING_CRASH_BYTES: u64 = 8 * 1024;
const MAX_CRASHES_PER_LAUNCH: usize = 3;

fn project_id() -> &'static str {
    option_env!("M7WALL_FIREBASE_PROJECT_ID").unwrap_or(DEFAULT_PROJECT_ID)
}

fn database_id() -> &'static str {
    option_env!("M7WALL_FIREBASE_DATABASE_ID").unwrap_or(DEFAULT_DATABASE_ID)
}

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

#[derive(Debug, Default, Deserialize, Serialize)]
struct DiagnosticsState {
    install_hash: String,
    last_heartbeat_day: u64,
    last_crash_day: u64,
    crashes_sent_today: u32,
}

#[derive(Debug, Deserialize, Serialize)]
struct PendingCrash {
    severity: String,
    message: String,
    created_day: u64,
}

fn state_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("diagnostics-state.json"))
}

fn pending_crash_path() -> Result<PathBuf> {
    Ok(config_dir()?.join("pending-crash.json"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn utc_day_stamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400
}

fn generate_install_hash() -> String {
    let mut entropy = Vec::with_capacity(64);
    for _ in 0..4 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64,
        );
        h.write_u32(std::process::id());
        entropy.extend_from_slice(&h.finish().to_le_bytes());
    }
    sha256_hex(&entropy)
}

pub fn sanitize_message(raw: &str) -> String {
    let text = redact_user_paths(raw);
    let cleaned: String = text
        .chars()
        .map(|ch| if ch < ' ' || ch == '\x7f' { ' ' } else { ch })
        .collect();
    let mut tokens = Vec::new();
    for part in cleaned.split_whitespace() {
        let lower = part.to_ascii_lowercase();
        if part.starts_with('/') && part.len() > 1 {
            tokens.push("<path>");
        } else if [
            ".mp4", ".webm", ".mkv", ".wgsl", ".glsl", ".frag", ".png", ".jpg",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext))
        {
            tokens.push("<file>");
        } else {
            tokens.push(part);
        }
    }
    let joined = tokens.join(" ");
    if joined.trim().is_empty() {
        return "unspecified error".to_owned();
    }
    joined.trim().chars().take(MAX_MESSAGE_CHARS).collect()
}

pub fn record_pending_crash(severity: &str, raw_message: &str) {
    let Ok(dir) = config_dir() else {
        return;
    };
    let _ = fs::create_dir_all(&dir);
    let Ok(path) = pending_crash_path() else {
        return;
    };
    let safe_severity = match severity {
        "PANIC" => "PANIC",
        "WARN" => "WARN",
        _ => "ERROR",
    };
    let payload = PendingCrash {
        severity: safe_severity.to_owned(),
        message: sanitize_message(raw_message),
        created_day: utc_day_stamp(),
    };
    if let Ok(bytes) = serde_json::to_vec(&payload)
        && (bytes.len() as u64) <= MAX_PENDING_CRASH_BYTES
    {
        let _ = fs::write(path, bytes);
    }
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

pub fn spawn_background_sync(snapshot: Snapshot, gpu_vendor: String, gpu_backend: String) {
    if !snapshot.config.diagnostics_enabled {
        return;
    }
    let _ = thread::Builder::new()
        .name("m7wall-diag".into())
        .spawn(move || {
            let _ = run_sync_once(&snapshot, &gpu_vendor, &gpu_backend);
        });
}

fn linux_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "aarch64",
        "x86" => "x86",
        "arm" => "arm",
        _ => "unknown",
    }
}

fn normalize_vendor(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("nvidia") {
        "nvidia"
    } else if lower.contains("amd") || lower.contains("radeon") {
        "amd"
    } else if lower.contains("intel") {
        "intel"
    } else if lower.contains("llvmpipe") || lower.contains("software") {
        "software"
    } else {
        "unknown"
    }
}

fn normalize_backend(raw: &str) -> &'static str {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("vulkan") {
        "vulkan"
    } else if lower.contains("gl") {
        "gles"
    } else {
        "unknown"
    }
}

fn run_sync_once(snapshot: &Snapshot, gpu_vendor: &str, gpu_backend: &str) -> Result<()> {
    let today = utc_day_stamp();
    let mut state = load_state();
    if !is_sha256_hex(&state.install_hash) {
        state.install_hash = generate_install_hash();
    }
    if state.last_crash_day != today {
        state.last_crash_day = today;
        state.crashes_sent_today = 0;
    }

    let server = DisplayServer::detect();
    let os_build = format!("linux-{}", server.os_tag());
    let vendor = normalize_vendor(gpu_vendor);
    let backend = normalize_backend(gpu_backend);
    let display_count = snapshot.displays.len().min(16) as i64;
    let fps_mode = match snapshot.config.fps {
        Fps::Auto => "auto",
        Fps::Thirty => "30",
        Fps::Sixty => "60",
    };
    let scaling_mode = match snapshot.config.scaling {
        Scaling::Fill => "fill",
        Scaling::Fit => "fit",
        Scaling::Stretch => "stretch",
        Scaling::Span => "span",
    };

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
        let doc_id = sha256_hex(format!("{}_{today}", state.install_hash).as_bytes());
        let doc_name = format!(
            "projects/{}/databases/{}/documents/heartbeats/{doc_id}",
            project_id(),
            database_id()
        );
        let payload = json!({
            "writes": [{
                "update": {
                    "name": doc_name,
                    "fields": {
                        "install_hash": { "stringValue": state.install_hash },
                        "platform": { "stringValue": "linux" },
                        "version": { "stringValue": APP_VERSION },
                        "os_family": { "stringValue": "Linux" },
                        "os_build": { "stringValue": os_build },
                        "arch": { "stringValue": linux_arch() },
                        "gpu_vendor": { "stringValue": vendor },
                        "gpu_backend": { "stringValue": backend },
                        "display_count": { "integerValue": display_count.to_string() },
                        "primary_res": { "stringValue": primary_res },
                        "fps_mode": { "stringValue": fps_mode },
                        "scaling_mode": { "stringValue": scaling_mode },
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
        let status = post_commit(&payload)?;
        if status == 200 || status == 409 {
            state.last_heartbeat_day = today;
        }
    }

    if let Ok(path) = pending_crash_path()
        && path.is_file()
    {
        let within_cap = (state.crashes_sent_today as usize) < MAX_CRASHES_PER_LAUNCH;
        let maybe_bytes = fs::metadata(&path)
            .ok()
            .filter(|m| m.len() <= MAX_PENDING_CRASH_BYTES)
            .and_then(|_| fs::read(&path).ok());
        let _ = fs::remove_file(&path);
        if within_cap
            && let Some(bytes) = maybe_bytes
            && let Ok(pending) = serde_json::from_slice::<PendingCrash>(&bytes)
        {
            let clean_msg = sanitize_message(&pending.message);
            let severity = match pending.severity.as_str() {
                "PANIC" => "PANIC",
                "WARN" => "WARN",
                _ => "ERROR",
            };
            let prefix: String = clean_msg.chars().take(80).collect();
            let signature_hash =
                sha256_hex(format!("linux|{APP_VERSION}|{severity}|linux|{prefix}").as_bytes());
            let doc_id =
                sha256_hex(format!("{}_{signature_hash}_{today}", state.install_hash).as_bytes());
            let doc_name = format!(
                "projects/{}/databases/{}/documents/crashes/{doc_id}",
                project_id(),
                database_id()
            );
            let payload = json!({
                "writes": [{
                    "update": {
                        "name": doc_name,
                        "fields": {
                            "signature_hash": { "stringValue": signature_hash },
                            "platform": { "stringValue": "linux" },
                            "version": { "stringValue": APP_VERSION },
                            "severity": { "stringValue": severity },
                            "source": { "stringValue": "linux" },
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
            let _ = post_commit(&payload);
            state.crashes_sent_today = state.crashes_sent_today.saturating_add(1);
        }
    }

    save_state(&state);
    Ok(())
}

fn post_commit(payload: &Value) -> Result<u32> {
    let url = format!(
        "https://{TELEMETRY_HOST}/v1/projects/{}/databases/{}/documents:commit",
        project_id(),
        database_id()
    );
    if !is_trusted_telemetry_url(&url) {
        bail!("Blocked untrusted telemetry URL");
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(2))
        .timeout_read(Duration::from_secs(3))
        .timeout_write(Duration::from_secs(3))
        .redirects(0)
        .build();
    let response = agent
        .post(&url)
        .set("Content-Type", "application/json")
        .send_json(payload.clone())
        .or_else(|err| match err {
            ureq::Error::Status(code, resp) => Ok(resp_with_code(code, resp)),
            other => Err(other),
        })
        .context("Send diagnostics commit")?;
    Ok(response.status() as u32)
}

fn resp_with_code(_code: u16, resp: ureq::Response) -> ureq::Response {
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validator_locks_to_firestore() {
        assert!(is_trusted_telemetry_url(
            "https://firestore.googleapis.com/v1/projects/p/databases/d/documents:commit"
        ));
        assert!(!is_trusted_telemetry_url(
            "http://firestore.googleapis.com/v1/test"
        ));
        assert!(!is_trusted_telemetry_url(
            "https://firestore.googleapis.com@evil.example/v1"
        ));
        assert!(!is_trusted_telemetry_url("https://example.com/v1"));
    }

    #[test]
    fn sanitizer_redacts_paths_and_caps_chars() {
        let cleaned = sanitize_message("Failed /home/alice/Videos/clip.mp4 and secret.mkv");
        assert!(!cleaned.contains("alice"));
        assert!(!cleaned.contains("secret.mkv"));
        assert!(cleaned.contains("<path>"));
        assert!(cleaned.contains("<file>"));

        let long = "é".repeat(600);
        assert_eq!(sanitize_message(&long).chars().count(), MAX_MESSAGE_CHARS);
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
