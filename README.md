<div align="center">

<img src="assets/brand/m7wall-hero.jpg" width="900" alt="M7Wallpaper across Windows, Linux, and Android">

<br><br>

# M7Wallpaper

**Native, zero-bloat live wallpapers for Windows, Android, and Linux.**

Play videos or interactive GPU shaders right behind your icons with near-zero CPU, RAM, and VRAM overhead — no embedded browser engine, no bloat.

<p>
  <a href="https://github.com/aamir-dev7/M7Wall/actions/workflows/windows-build.yml">
    <img src="https://github.com/aamir-dev7/M7Wall/actions/workflows/windows-build.yml/badge.svg" alt="Windows build">
  </a>
  <a href="https://github.com/aamir-dev7/M7Wall/actions/workflows/linux-build.yml">
    <img src="https://github.com/aamir-dev7/M7Wall/actions/workflows/linux-build.yml/badge.svg" alt="Linux build">
  </a>
  <a href="https://github.com/aamir-dev7/M7Wall/actions/workflows/android-build.yml">
    <img src="https://github.com/aamir-dev7/M7Wall/actions/workflows/android-build.yml/badge.svg" alt="Android build">
  </a>
</p>

<p>
  <img src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D6?style=for-the-badge&logo=windows11&logoColor=white" alt="Windows 10/11 x64">
  <img src="https://img.shields.io/badge/Android-8.0%2B-3DDC84?style=for-the-badge&logo=android&logoColor=white" alt="Android 8.0+">
  <img src="https://img.shields.io/badge/Linux-Wayland%20%2F%20X11-FCC624?style=for-the-badge&logo=linux&logoColor=black" alt="Linux Wayland/X11">
  <img src="https://img.shields.io/badge/License-MIT-7C3AED?style=for-the-badge" alt="MIT License">
</p>

<p>
  <a href="https://github.com/aamir-dev7/M7Wall/releases/latest"><strong>⬇️ Download Latest</strong></a>
  &nbsp;·&nbsp;
  <a href="https://discord.gg/wKncq53GpF"><img src="assets/icons/discord-blurple.svg" width="16" alt=""> <strong>Discord</strong></a>
  &nbsp;·&nbsp;
  <a href="https://www.youtube.com/@Minatodev7"><strong>📺 YouTube</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/aamir-dev7/M7Wall/issues"><strong>🐛 Report a Bug</strong></a>
</p>

</div>

---

## Downloads

| Platform | Status | Latest Download | Size |
|:--|:--|:--|:--|
| **Windows 10 (1809+) / 11 x64** | 🟢 **Stable** | [`M7Wallpaper-Setup.exe`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/M7Wallpaper-Setup.exe) (`v0.1.5`) | 9.00 MB |
| **Android 8.0+ (API 26–35)** | 🟢 **Ready (Signed)** | [`M7Wallpaper-Android-v0.1.4.apk`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/M7Wallpaper-Android-v0.1.4.apk) (`v0.1.4`) | 1.74 MB |
| **Linux x86_64** | 🟢 **Ready** | [`AppImage`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/M7Wallpaper-0.1.0-x86_64.AppImage) · [`.deb`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/m7wall_0.1.0_amd64.deb) (`linux-v0.1.0`) | 9.60 MB / 7.47 MB |

All installers and APKs ship with verified **`SHA256SUMS.txt`** digests on the [Releases page](https://github.com/aamir-dev7/M7Wall/releases).

> **Android sideload note:** Because M7Wallpaper is not on Google Play Store yet, Play Protect may show an *"Unknown app"* prompt on first install — tap **More details → Install anyway**. The app is signed, strictly silent, and requests only **`INTERNET`** (update checks) and **`REQUEST_INSTALL_PACKAGES`** (in-app updates).

---

<div align="center">
  <img src="assets/brand/m7wall-showcase.jpg" width="900" alt="M7Wallpaper UI across Windows, Android, and Linux">
</div>

---

## Real Measured Performance

Actual numbers captured on real user hardware — no synthetic claims:

### Windows 11 x64 (`v0.1.5`)
Playing a **`4096 × 1714 · 30 FPS`** MP4 wallpaper (active playback):

| Metric | Measured |
|:--|:--|
| **CPU** | **0.0%** |
| **GPU** | **0.0%** |
| **VRAM** | **74 MB** |
| **RAM** | **78 MB** |
| **Installer** | **9.00 MB** (no VC++ Redistributable required) |

### Android 15 (`v0.1.2`)
Live wallpaper active on a budget **Moto G05** (`MediaTek MT6769V/CB`):

| Metric | Measured |
|:--|:--|
| **Total PSS RAM** | **47.4 MB** (`~4.8 MB` Java · `~3.5 MB` Native · `~24.4 MB` Graphics/EGL) |
| **CPU** | **~15.6–17.0%** of 1 core (~2% total across 8 cores) |
| **Audio** | **Strictly silent** (zero audio playback, zero mic permissions) |
| **Permissions** | Only `INTERNET` & `REQUEST_INSTALL_PACKAGES` |
| **APK Size** | **1.73 MB** |

### Linux x86_64 (`linux-v0.1.0` Preview)
Standalone Rust workspace supporting **`wlr-layer-shell`** compositors (KDE Plasma 6, Hyprland, Sway, River, Niri) and **X11**. Community testing welcome — see [`platforms/linux/packaging/gnome-wayland-note.md`](platforms/linux/packaging/gnome-wayland-note.md) for GNOME notes.

*Results vary by GPU driver, display resolution, and video codec.*

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/icons/play.svg" width="18" alt=""> <strong>Video Wallpapers</strong><br>
      Hardware-decoded MP4, WebM, and MKV playback with seamless looping and display-friendly scaling (Fill, Fit, Stretch, Span).
    </td>
    <td width="50%" valign="top">
      <img src="assets/icons/shaders.svg" width="18" alt=""> <strong>Live GPU Shaders</strong><br>
      Runs WGSL and HLSL shaders (Windows) and GLSL ES 3.0 shaders (Android). Ships with <code>anime_multiverse</code>, <code>nebula_drift</code>, and <code>synthwave_grid</code>.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/icons/bolt.svg" width="18" alt=""> <strong>Automatic Proxies (Windows)</strong><br>
      Oversized 4K clips transcode in the background at low priority to keep GPU/VRAM usage tiny.
    </td>
    <td width="50%" valign="top">
      <img src="assets/icons/displays.svg" width="18" alt=""> <strong>Multi-Monitor &amp; DPI Aware</strong><br>
      Assign unique wallpapers per monitor or span across displays with full mixed-DPI scaling.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/icons/pause.svg" width="18" alt=""> <strong>Smart Pause &amp; Low Power</strong><br>
      Sleeps the render loop on fullscreen apps, screen-off, or battery saver. Windows daemon uses EcoQoS.
    </td>
    <td width="50%" valign="top">
      <img src="assets/icons/settings.svg" width="18" alt=""> <strong>Safe &amp; Self-Updating</strong><br>
      Invalid files never replace the active wallpaper. Built-in HTTPS + SHA-256 updaters verify every release before installing.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/icons/audio.svg" width="18" alt=""> <strong>Desktop Audio-Reactive</strong><br>
      Live WASAPI loopback spectrum bands drive shader visuals on Windows (and PipeWire/PulseAudio on Linux). Android stays strictly silent.
    </td>
    <td width="50%" valign="top">
      <img src="assets/icons/check.svg" width="18" alt=""> <strong>Privacy First</strong><br>
      Diagnostics are <strong>off by default</strong>, strictly anonymous if opted in, and never upload wallpaper names, paths, or screenshots.
    </td>
  </tr>
</table>

---

## Quick Start

### Windows
1. Download and run [`M7Wallpaper-Setup.exe`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/M7Wallpaper-Setup.exe) (per-user install, no admin required).
2. Studio launches with 3 built-in shaders — click **+ Add Wallpaper** to import videos or shaders.
3. Close Studio anytime; the lightweight daemon keeps running in your system tray.
4. Press `Ctrl + Alt + Right` to jump to the next wallpaper. Logs live in `%APPDATA%\M7Wall\logs\`.

### Android
1. Install [`M7Wallpaper-Android-v0.1.4.apk`](https://github.com/aamir-dev7/M7Wall/releases/download/v0.1.5/M7Wallpaper-Android-v0.1.4.apk).
2. Tap **Set as Live Wallpaper** and pick your video or shader.
3. Check **Settings → Updates** anytime for SHA-256 verified updates (live status shown inline).

### Linux
- **Debian / Ubuntu / Mint / Pop!_OS:** `sudo dpkg -i m7wall_0.1.0_amd64.deb`
- **Other distros:** `chmod +x M7Wallpaper-0.1.0-x86_64.AppImage && ./M7Wallpaper-0.1.0-x86_64.AppImage`

---

## Build From Source

### Windows
Requires **Rust 1.95+**, **Visual Studio C++ Build Tools**, and the **Windows SDK**:

```powershell
rustup target add x86_64-pc-windows-msvc
cargo fmt --all -- --check
cargo check --workspace --locked --target x86_64-pc-windows-msvc
cargo test --workspace --locked --target x86_64-pc-windows-msvc
cargo build --workspace --release --locked --target x86_64-pc-windows-msvc
```

Package the installer with [Inno Setup 6 or 7](https://jrsoftware.org/inno-setup/downloads):

```powershell
.\installer\build.ps1
```

### Linux & Android
- **Linux:** `platforms/linux/` (built automatically via [`.github/workflows/linux-build.yml`](.github/workflows/linux-build.yml))
- **Android:** `platforms/android/` (built & signed automatically via [`.github/workflows/android-build.yml`](.github/workflows/android-build.yml))

---

## Repository Layout

```text
crates/
  daemon/     wallpaper engine, tray icon, Media Foundation video, shaders, audio
  studio/     library & settings UI (separate process over named-pipe IPC)
  shared/     config, display helpers, IPC protocol, updater, diagnostics
assets/       brand artwork, UI SVGs, example shaders
installer/    per-user Inno Setup scripts & CI build helper
platforms/
  linux/      isolated Linux Rust workspace (Wayland/X11, .deb & AppImage)
  android/    isolated Android Kotlin project (GLES 3.0, silent MediaPlayer)
```

---

## Contributing & License

Pull requests and bug reports are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md).

Licensed under **MIT** — see [LICENSE](LICENSE). Bundled components retain their original licenses in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<div align="center">
  <br>
  <strong>Built by <a href="https://github.com/aamir-dev7">Minato Dev7</a></strong><br>
  <a href="https://github.com/aamir-dev7">GitHub</a> · <a href="https://www.youtube.com/@Minatodev7">YouTube</a> · <a href="https://discord.gg/wKncq53GpF">Discord</a>
</div>
