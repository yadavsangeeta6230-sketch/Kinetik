<div align="center">

<img src="assets/brand/kinetik_logo_512.png" width="96" alt="Kinetik Wall logo">

# Kinetik Wall

**Native, lightweight live wallpapers for Windows — by Kinetik Labs.**

Play hardware-decoded videos or interactive GPU shaders behind your desktop icons with minimal CPU, RAM, and VRAM usage — no embedded browser engine.

</div>

---

## Features

- **Video & Live GPU Shaders** — Plays MP4, WebM, MKV, WGSL, and HLSL wallpapers. Includes 5 built-in interactive shaders (`kinetik_pulse`, `solar_aurora`, `ronin_storm`, `void_singularity`, `koi_eclipse`).
- **Dark / Light Mode + 5 Accent Colors** — Switch between Dark and Light themes and customize accents (`Cyan`, `Emerald`, `Amber`, `Purple`, `Rose`) live in Settings.
- **Custom Global Hotkey** — Choose `Ctrl + Alt + Right`, `Ctrl + Alt + N`, `Ctrl + Shift + Right`, or `Ctrl + Shift + W` to jump to the next wallpaper.
- **Playlist Auto-Rotation** — Automatically cycle wallpapers every 5, 15, 30, or 60 minutes (or turn off).
- **Audio-Reactive Shaders** — Live WASAPI loopback drives shader visuals on Windows.
- **Automatic 4K Proxies** — Background low-priority transcoding keeps oversized clips fast and lightweight.
- **Multi-Monitor & Smart Pause** — Per-monitor or spanned wallpapers with automatic pause on fullscreen apps and battery power.
- **Kinetik Store** — Clean offline-ready storefront UI ready for connecting your own catalog backend.

---

## Download & Install

1. Download **`KinetikWall-Setup.exe`** from the **[Releases page](https://github.com/yadavsangeeta6230-sketch/Kinetik/releases/latest)**.
2. Run the installer (per-user install, no admin required).
3. Close the Studio window anytime — the lightweight daemon (`kinetikwall-daemon.exe`) keeps running in your system tray.
4. Logs and settings live in `%APPDATA%\KinetikWall\`.

---

## Build From Source (Windows)

Requires **Rust 1.95+**, **Visual Studio C++ Build Tools**, and the **Windows SDK**:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo check --workspace --locked --target x86_64-pc-windows-msvc
cargo test -p kinetikwall-shared --locked --target x86_64-pc-windows-msvc
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
```

Package the installer with [Inno Setup 6 or 7](https://jrsoftware.org/inno-setup/downloads):

```powershell
.\installer\build.ps1
```

---

## Repository Layout

```text
crates/
  daemon/     # Wallpaper engine (kinetikwall-daemon), tray icon, video, shaders, audio
  studio/     # Library & settings UI (kinetikwall-studio, named-pipe IPC to daemon)
  shared/     # Config, display helpers, IPC protocol, shader helpers
assets/       # Kinetik Wall brand artwork, UI SVGs, bundled HLSL shaders
installer/    # Per-user Inno Setup scripts (KinetikWall.iss) & CI build helpers
```

---

## License

Licensed under the **MIT License** — see [LICENSE](LICENSE). Bundled open-source components retain their original licenses in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).
