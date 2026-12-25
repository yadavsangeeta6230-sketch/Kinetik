#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-0.1.0}"
ARCH="${2:-amd64}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
BIN_DIR="$ROOT/target/release"
OUT_DIR="$ROOT/dist"
PKG_ROOT="$OUT_DIR/m7wall_${VERSION}_${ARCH}"

rm -rf "$PKG_ROOT"
mkdir -p "$PKG_ROOT/DEBIAN" \
  "$PKG_ROOT/usr/bin" \
  "$PKG_ROOT/usr/share/applications" \
  "$PKG_ROOT/usr/share/doc/m7wall" \
  "$PKG_ROOT/usr/share/m7wall/shaders"

install -m 0755 "$BIN_DIR/m7wall-linux-daemon" "$PKG_ROOT/usr/bin/m7wall-linux-daemon"
install -m 0755 "$BIN_DIR/m7wall-linux-studio" "$PKG_ROOT/usr/bin/m7wall-linux-studio"
install -m 0644 "$SCRIPT_DIR/m7wall.desktop" "$PKG_ROOT/usr/share/applications/m7wall.desktop"
install -m 0644 "$SCRIPT_DIR/gnome-wayland-note.md" "$PKG_ROOT/usr/share/doc/m7wall/gnome-wayland-note.md"
install -m 0644 "$ROOT"/shaders/*.wgsl "$PKG_ROOT/usr/share/m7wall/shaders/"
REPO_ICON="$ROOT/../../assets/brand/m7wall_logo_512.png"
if [ -f "$REPO_ICON" ]; then
  mkdir -p "$PKG_ROOT/usr/share/icons/hicolor/512x512/apps"
  install -m 0644 "$REPO_ICON" "$PKG_ROOT/usr/share/icons/hicolor/512x512/apps/m7wall.png"
fi

INSTALLED_KB="$(du -sk "$PKG_ROOT" | cut -f1)"
cat > "$PKG_ROOT/DEBIAN/control" <<EOF
Package: m7wall
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6 (>= 2.31), libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcb1, libxcb-randr0, libxcb-shape0, libxcb-xfixes0, libxkbcommon0, libxkbcommon-x11-0, libegl1, libgl1, libgtk-3-0t64 | libgtk-3-0, libglib2.0-0t64 | libglib2.0-0
Recommends: ffmpeg, pulseaudio-utils | pipewire-bin, libvulkan1, libfuse2t64 | libfuse2
Maintainer: Minato Dev7
Description: Lightweight live wallpaper studio and daemon for Linux (Wayland & X11)
 Runs animated WGSL/GLSL shaders and hardware-decoded videos behind your desktop
 with audio reactivity and automatic battery/fullscreen pause.
EOF

cat > "$PKG_ROOT/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
exit 0
EOF
chmod 0755 "$PKG_ROOT/DEBIAN/postinst"

dpkg-deb --build --root-owner-group "$PKG_ROOT" "$OUT_DIR/m7wall_${VERSION}_${ARCH}.deb"
rm -rf "$PKG_ROOT"
echo "Built $OUT_DIR/m7wall_${VERSION}_${ARCH}.deb"
