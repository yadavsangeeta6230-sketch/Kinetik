# Kinetik Wall

Use Rust 2024 on Windows x64. Keep the wallpaper engine and tray in `kinetikwall-daemon`. Keep `kinetikwall-studio` in a separate process and use the shared named-pipe protocol (`kinetikwall_ipc`) for mutations. Closing Studio must leave the daemon alive.

Use local assets and Win32 APIs. Keep generated brand artwork reproducible via `crates/shared/build.rs` and `assets/brand/kinetik_mark.svg`, and prevent invalid media or shader files from replacing the active wallpaper. Exercise playback and IPC through the shipped executables and measure performance before making resource-budget claims.
