#!/usr/bin/env bash
set -euo pipefail

# Syncs Windows (.exe), Linux (.deb + .AppImage), and Android (app-release.apk)
# assets onto the current GitHub Latest release (v*), regenerating a unified
# SHA256SUMS.txt without disturbing platform-specific pre-release tags used by
# the Linux and Android in-app updaters.

REPO="${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set}"
TARGET_TAG="${1:-}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

if [[ -z "$TARGET_TAG" ]]; then
  TARGET_TAG="$(gh release view --repo "$REPO" --json tagName --jq '.tagName')"
fi
if [[ -z "$TARGET_TAG" || "$TARGET_TAG" != v* ]]; then
  echo "::warning::Skipping Latest bundle sync: target tag '$TARGET_TAG' is not a v* release."
  exit 0
fi

mkdir -p "$WORK/bundle"

# 1. Windows installer: use local artifact/ when provided, else fetch from TARGET_TAG.
if [[ -n "${WIN_ARTIFACT_DIR:-}" && -f "${WIN_ARTIFACT_DIR}/M7Wallpaper-Setup.exe" ]]; then
  cp "${WIN_ARTIFACT_DIR}/M7Wallpaper-Setup.exe" "$WORK/bundle/"
else
  gh release download "$TARGET_TAG" --repo "$REPO" -p "M7Wallpaper-Setup.exe" -D "$WORK/bundle" || true
fi

# 2. Linux packages: use local dist/ when provided, else fetch latest linux-v* tag.
LINUX_TAG="${LINUX_TAG:-}"
if [[ -z "$LINUX_TAG" ]]; then
  LINUX_TAG="$(gh release list --repo "$REPO" --limit 30 --json tagName --jq '[.[] | select(.tagName | startswith("linux-v"))][0].tagName // empty')"
fi
if [[ -n "${LINUX_DIST_DIR:-}" && -d "${LINUX_DIST_DIR}" ]]; then
  cp "${LINUX_DIST_DIR}"/*.AppImage "${LINUX_DIST_DIR}"/*.deb "$WORK/bundle/" 2>/dev/null || true
elif [[ -n "$LINUX_TAG" ]]; then
  gh release download "$LINUX_TAG" --repo "$REPO" -p "*.AppImage" -p "*.deb" -D "$WORK/bundle" || true
fi

# 3. Android release APK: use local dist/ when provided, else fetch latest android-v* tag.
ANDROID_TAG="${ANDROID_TAG:-}"
if [[ -z "$ANDROID_TAG" ]]; then
  ANDROID_TAG="$(gh release list --repo "$REPO" --limit 30 --json tagName --jq '[.[] | select(.tagName | startswith("android-v"))][0].tagName // empty')"
fi
if [[ -n "${ANDROID_DIST_DIR:-}" && -f "${ANDROID_DIST_DIR}/app-release.apk" ]]; then
  cp "${ANDROID_DIST_DIR}/app-release.apk" "$WORK/bundle/"
elif [[ -n "$ANDROID_TAG" ]]; then
  gh release download "$ANDROID_TAG" --repo "$REPO" -p "app-release.apk" -D "$WORK/bundle" || true
fi

# Verify we have at least one file to publish.
shopt -s nullglob
FILES=( "$WORK/bundle"/* )
if [[ "${#FILES[@]}" -eq 0 ]]; then
  echo "::warning::No release assets found to sync onto $TARGET_TAG"
  exit 0
fi

# Remove superseded Linux versioned assets from TARGET_TAG before uploading new ones.
OLD_ASSETS="$(gh release view "$TARGET_TAG" --repo "$REPO" --json assets --jq '.assets[].name')"
while IFS= read -r name; do
  [[ -z "$name" ]] && continue
  if [[ "$name" == M7Wallpaper-*.AppImage || "$name" == m7wall_*_amd64.deb ]]; then
    if [[ ! -f "$WORK/bundle/$name" ]]; then
      gh release delete-asset "$TARGET_TAG" "$name" --repo "$REPO" --yes || true
    fi
  fi
done <<< "$OLD_ASSETS"

# Build unified SHA256SUMS.txt covering every bundled file with bare basenames.
(
  cd "$WORK/bundle"
  sha256sum ./* | sed 's| \./| |' > "$WORK/SHA256SUMS.txt"
)
cp "$WORK/SHA256SUMS.txt" "$WORK/bundle/SHA256SUMS.txt"

gh release upload "$TARGET_TAG" --repo "$REPO" --clobber "$WORK/bundle"/*

WIN_LINE="| **Windows 10/11 (x64)** | \`M7Wallpaper-Setup.exe\` | \`${TARGET_TAG}\` |"
LINUX_DEB="$(cd "$WORK/bundle" && ls m7wall_*_amd64.deb 2>/dev/null | head -n1 || true)"
LINUX_APPIMAGE="$(cd "$WORK/bundle" && ls M7Wallpaper-*-x86_64.AppImage 2>/dev/null | head -n1 || true)"
ANDROID_APK="$(cd "$WORK/bundle" && ls app-release.apk 2>/dev/null | head -n1 || true)"

cat > "$WORK/notes.md" <<EOF
## M7Wallpaper — All Platforms (Latest)

| Platform | Download | Version |
| :--- | :--- | :--- |
${WIN_LINE}
${LINUX_DEB:+| **Linux (Ubuntu/Debian/Mint/Pop!_OS)** | \`${LINUX_DEB}\` | \`${LINUX_TAG:-linux}\` |}
${LINUX_APPIMAGE:+| **Linux (All Distros / Arch / Fedora)** | \`${LINUX_APPIMAGE}\` | \`${LINUX_TAG:-linux}\` |}
${ANDROID_APK:+| **Android (8.0+)** | \`${ANDROID_APK}\` | \`${ANDROID_TAG:-android}\` |}

All files are SHA-256 verified in \`SHA256SUMS.txt\`.

### Notes
- **Linux**: Install \`ffmpeg\` for video wallpapers (\`sudo apt install ffmpeg\`). For AppImage without \`libfuse2\`, run with \`--appimage-extract-and-run\`.
- **Android / Linux in-app updaters**: Platform tags (\`${LINUX_TAG:-linux-v*}\`, \`${ANDROID_TAG:-android-v*}\`) remain published separately so auto-update continues working seamlessly.
EOF

gh release edit "$TARGET_TAG" --repo "$REPO" \
  --title "M7Wallpaper ${TARGET_TAG} (Windows + Linux + Android)" \
  --notes-file "$WORK/notes.md" \
  --draft=false
