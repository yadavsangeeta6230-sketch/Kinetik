# M7Wallpaper Firestore Security Specification

## 1. Data Invariants
1. **Default-Deny Baseline**: Every path not explicitly matched is denied (`read, write: if false`).
2. **Zero Hardcoded Personal Emails**: Admin identity is verified strictly via `isSignedIn() && request.auth.token.email_verified == true && exists(/databases/$(database)/documents/admins/$(request.auth.uid))`. The `/admins/{uid}` collection is never client-writable or listable.
3. **Anonymous Write-Only Telemetry**: `/heartbeats/{id}` and `/crashes/{id}` allow unauthenticated `create` strictly when the document ID is a 64-character lowercase SHA-256 hex digest, all keys match the exact blueprint allowlist (`hasAll` + `hasOnly`), all types/enums/regex/length bounds pass, and `created_at == request.time`. Anonymous clients have **zero** `get`, `list`, `update`, or `delete` access.
4. **Initial Status Lock**: New `/crashes/{id}` documents created by clients MUST start with `status == 'open'`. Only verified admins may update `status` (`open` | `resolved` | `ignored`) via `affectedKeys().hasOnly(['status'])`.
5. **Immortal Fields**: `created_at`, `signature_hash`, `platform`, `version`, `severity`, `source`, `message`, `os_build`, `gpu_vendor`, `gpu_backend`, and `display_count` are immutable after creation.
6. **Inert Remote Config**: `/config/global` permits only 5 strictly typed safety flags (`banner_enabled`, `banner_text <= 140`, `pause_auto_update`, `recommended_version` semver, `disable_acrylic_default`) and server `updated_at == request.time`. Zero arbitrary URLs or scripts.
7. **Repository-Locked Release Links**: `/releases/{platform}` allows only `platform in ['windows', 'linux', 'android']` matching the document ID, and `release_url` must be empty or start with `https://github.com/aamir-dev7/M7Wall`.
8. **Denial-of-Wallet Ordering**: Every rule evaluates auth -> static `isValidId()` / `isValid[Entity]()` -> DB `exists()` lookup (in that order).

## 2. The "Dirty Dozen" Adversarial Payloads (All Must Return PERMISSION_DENIED)
1. **Shadow Field Injection on Heartbeat**: Valid heartbeat payload plus `"isAdmin": true` -> rejected by `hasOnly(...)`.
2. **Shadow Field Injection on Crash**: Valid crash payload plus `"extra": "boom"` -> rejected by `hasOnly(...)`.
3. **Status Shortcutting on Crash Create**: Anonymous `create` on `/crashes/{hex}` with `"status": "resolved"` -> rejected by `incoming().status == 'open'`.
4. **Oversized Crash Message Poisoning**: Anonymous `create` on `/crashes/{hex}` with 401+ char `message` -> rejected by `message.size() <= 400`.
5. **Document ID Poisoning**: Anonymous `create` on `/heartbeats/../../../evil` or 1.5 KB ID -> rejected by `isSha256Hex(heartbeatId)`.
6. **Client Timestamp Forgery**: Anonymous `create` on `/heartbeats/{hex}` with client-supplied past/future `created_at` -> rejected by `incoming().created_at == request.time`.
7. **Anonymous Read / Scraping**: Unauthenticated `get` or `list` on `/heartbeats` or `/crashes` -> rejected by `isAdmin()`.
8. **Signed-In Non-Admin Read**: Authenticated Google user WITHOUT `/admins/{uid}` document attempting `list` on `/crashes` -> rejected by `isAdmin()`.
9. **Unverified Email Spoof**: Signed-in user with `email_verified == false` attempting `get` on `/admins/{uid}` or `update` on `/config/global` -> rejected by `email_verified == true`.
10. **Self-Promotion Attack**: Any authenticated user attempting `create`/`update` on `/admins/{theirUid}` -> rejected (`allow write: if false`).
11. **Malicious Remote Config URL/Value**: Admin `update` on `/config/global` with `banner_text` of 141 chars or `recommended_version: "https://evil.com/x.exe"` -> rejected by `isValidRemoteConfig(incoming())`.
12. **Hijacked Release URL**: Admin `update` on `/releases/windows` with `release_url: "https://evil.example/M7Wall.exe"` -> rejected by strict `github.com/aamir-dev7/M7Wall` regex.

## 3. Verification Notes
- Rules are linted locally via `@firebase/eslint-plugin-security-rules`.
- Every rule branch uses standalone `isValid[Entity]()` helpers with zero `existing()`/`diff()` inside helpers.
- Note: `/test/connection` stays denied by default-deny catch-all; connectivity checks treat `permission-denied` as online and only `"client is offline"` errors as misconfiguration.
