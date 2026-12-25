# M7Wallpaper Diagnostics & Remote Config — Schema v1

Shared across **Windows** (`v0.1.5+`), **Linux** (`wlr-layer-shell` / X11), and **Android** (`WallpaperService` + Media3).

## Privacy & MIT Open-Source Principles
- **Opt-in by default**: `diagnostics_enabled` defaults to `false`. Zero network requests run unless the user explicitly clicks **Allow** (or toggles it on in Settings).
- **Zero personal identifiers in Git**: No personal emails, admin UIDs, or service-account keys live in public source. Admin Panel access requires Google Sign-In with a verified email AND a console-managed `/admins/{uid}` document.
- **Strict redaction**: Client sanitizers strip `%USERPROFILE%`, `%USERNAME%`, `%COMPUTERNAME%`, Windows drive paths, UNC paths, control chars, and media/shader filenames before capping messages at `400` UTF-8 chars.
- **Isolated trust boundary**: `updater.rs::TRUSTED_HOSTS` remains strictly GitHub-only. Diagnostics uses a separate validator locked exclusively to `firestore.googleapis.com:443` with redirects disabled.

## Firestore Collections (Free-Tier Spark Plan)

All client writes use Firestore REST `POST https://firestore.googleapis.com/v1/projects/{projectId}/databases/{databaseId}/documents:commit` with:
- `currentDocument: { "exists": false }` (atomic create-only)
- `updateTransforms: [{ "fieldPath": "created_at", "setToServerValue": "REQUEST_TIME" }]` (passes `created_at == request.time` regardless of client clock skew)
- Note: Firestore REST encodes `integerValue` as a **quoted string** (e.g. `"2"`).

### 1. `heartbeats/{sha256(install_hash + "_" + utc_day)}`
Max 1 write per install per UTC day. Fields:
- `install_hash` (`string`, 64 lowercase hex — SHA-256 of random local seed, never hardware ID/SID)
- `platform` (`"windows" | "linux" | "android"`)
- `version` (strict semver `X.Y.Z`, max 16 chars)
- `os_family` (`string`, `1..=32`)
- `os_build` (`string`, `1..=48`)
- `arch` (`"x86_64" | "aarch64" | "x86" | "arm" | "unknown"`)
- `gpu_vendor` (`"nvidia" | "amd" | "intel" | "qualcomm" | "arm_mali" | "apple" | "software" | "other" | "unknown"`)
- `gpu_backend` (`"dx12" | "vulkan" | "gles" | "warp" | "other" | "unknown"`)
- `display_count` (`int`, `0..=16`)
- `primary_res` (`"unknown"` or `"{W}x{H}"`, max 24)
- `fps_mode` (`"auto" | "30" | "60" | "unknown"`)
- `scaling_mode` (`"fill" | "fit" | "stretch" | "span" | "unknown"`)
- `audio_reactive` (`bool`)
- `has_video` (`bool`)
- `has_shader` (`bool`)
- `created_at` (server `request.time`)

### 2. `crashes/{sha256(install_hash + "_" + signature_hash + "_" + utc_day)}`
Max 3 unique reports per launch. Panic hooks only write locally (`pending-crash.json`); upload happens asynchronously on the next healthy launch. Fields:
- `signature_hash` (`string`, 64 lowercase hex — SHA-256 of `platform|version|severity|source|prefix80`)
- `platform` (`"windows" | "linux" | "android"`)
- `version` (strict semver `X.Y.Z`)
- `severity` (`"PANIC" | "ERROR" | "WARN"`)
- `source` (`"daemon" | "studio" | "android" | "linux"`)
- `message` (`string`, `1..=400`, strictly redacted)
- `os_build` (`string`, `1..=48`)
- `gpu_vendor` (same enum as above)
- `gpu_backend` (same enum as above)
- `display_count` (`int`, `0..=16`)
- `status` (`"open"` on create; admin-only updates to `"open" | "resolved" | "ignored"`)
- `created_at` (server `request.time`)

### 3. `config/global` (Public Single-Doc Read, Admin Write)
Strictly 5 inert flags (zero executable URLs or scripts):
- `banner_enabled` (`bool`)
- `banner_text` (`string`, `<= 140`)
- `pause_auto_update` (`bool`)
- `recommended_version` (`""` or strict semver `X.Y.Z`)
- `disable_acrylic_default` (`bool`)
- `updated_at` (server `request.time`)

### 4. `releases/{windows|linux|android}` (Public Single-Doc Get, Admin List/Write)
- `platform` (must match doc ID)
- `latest_version` (`""` or strict semver `X.Y.Z`)
- `release_url` (`""` or `https://github.com/aamir-dev7/M7Wall/...`)
- `notes_summary` (`string`, `<= 280`)
- `updated_at` (server `request.time`)

### 5. `admins/{uid}` (Console-Managed Only)
- Not writable or listable from clients.
- First-time Admin Panel setup: sign in with Google once, copy your displayed Firebase Auth UID, and create document `admins/<your-uid>` with `{ "enabled": true }` in Firebase Console Firestore (`ai-studio-m7wall-c805aa1d-496c-4277-bc4b-68d054047366`).

## First Windows Release Checklist (`v0.1.5`)
1. Confirm `git status` shows no `admin/node_modules`, `admin/dist`, `.env`, or service-account files.
2. Bump version **together** in both files:
   - `Cargo.toml` (`version = "0.1.5"`)
   - `installer/M7Wallpaper.iss` (`#define AppVersion "0.1.5"`)
3. Push to GitHub and verify `.github/workflows/windows-build.yml` passes:
   - `cargo fmt --all -- --check`
   - `cargo check --workspace`
   - `cargo test -p m7wall-shared` (includes new `diagnostics` unit tests)
   - `M7Wallpaper-Setup.exe <= 13,631,488 bytes` (13 MiB)
4. Tag `v0.1.5` so GitHub Releases publishes the update and existing `v0.1.4` users auto-update cleanly.
5. In the Admin Panel, save initial `config/global` and `releases/windows` values.

## Future Clients (Reuse Same Backend)
- **Linux**: Send `platform: "linux"`, `source: "linux"`, `os_family: "Linux"`, `os_build: "<kernel>-<wayland|x11>"`, `gpu_backend: "vulkan" | "gles"`.
- **Android**: Send `platform: "android"`, `source: "android"`, `os_family: "Android"`, `os_build: "SDK <api>"`, `gpu_vendor: "qualcomm" | "arm_mali" | "other"`, `gpu_backend: "gles" | "vulkan"`.
