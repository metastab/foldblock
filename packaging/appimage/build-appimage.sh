#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)}"
DIST_DIR="${ROOT_DIR}/dist"
STAGE_DIR="$(mktemp -d)"
APPDIR="${STAGE_DIR}/Foldblock.AppDir"
trap 'rm -rf "$STAGE_DIR"' EXIT

export PATH="$HOME/.cargo/bin:$PATH"
export APPIMAGE_EXTRACT_AND_RUN=1

(
  cd crates/storage-gui
  npm ci
  npm run build
)
cargo build --release --locked -p storage-gui

mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/scalable/apps" \
  "${APPDIR}/usr/share/icons/hicolor/128x128/apps" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps" \
  "${APPDIR}/usr/share/icons/hicolor/512x512/apps"

install -Dm755 "target/release/storage-gui" "${APPDIR}/usr/bin/foldblock"
install -Dm644 "data/desktop/org.foldblock.App.desktop" \
  "${APPDIR}/usr/share/applications/org.foldblock.App.desktop"
install -Dm644 "data/desktop/org.foldblock.App.desktop" \
  "${APPDIR}/org.foldblock.App.desktop"
sed -i 's|^Exec=/usr/bin/foldblock|Exec=foldblock|' \
  "${APPDIR}/usr/share/applications/org.foldblock.App.desktop" \
  "${APPDIR}/org.foldblock.App.desktop"

install -Dm644 "data/icons/hicolor/scalable/apps/org.foldblock.App.svg" \
  "${APPDIR}/usr/share/icons/hicolor/scalable/apps/org.foldblock.App.svg"
install -Dm644 "data/icons/hicolor/scalable/apps/org.foldblock.App.svg" \
  "${APPDIR}/org.foldblock.App.svg"
install -Dm644 "data/icons/hicolor/128x128/apps/org.foldblock.App.png" \
  "${APPDIR}/usr/share/icons/hicolor/128x128/apps/org.foldblock.App.png"
install -Dm644 "data/icons/hicolor/256x256/apps/org.foldblock.App.png" \
  "${APPDIR}/usr/share/icons/hicolor/256x256/apps/org.foldblock.App.png"
install -Dm644 "data/icons/hicolor/512x512/apps/org.foldblock.App.png" \
  "${APPDIR}/usr/share/icons/hicolor/512x512/apps/org.foldblock.App.png"
install -Dm644 "data/icons/hicolor/256x256/apps/org.foldblock.App.png" \
  "${APPDIR}/.DirIcon"

if command -v linuxdeploy >/dev/null 2>&1; then
  linuxdeploy \
    --appdir "${APPDIR}" \
    --executable "${APPDIR}/usr/bin/foldblock" \
    --desktop-file "${APPDIR}/usr/share/applications/org.foldblock.App.desktop" \
    --icon-file "data/icons/hicolor/256x256/apps/org.foldblock.App.png" \
    --exclude-library "libc.so*" \
    --exclude-library "libm.so*" \
    --exclude-library "libdl.so*" \
    --exclude-library "libpthread.so*" \
    --exclude-library "librt.so*" \
    --exclude-library "libwayland-client.so*" \
    --exclude-library "libwayland-egl.so*" \
    --exclude-library "libwayland-cursor.so*" \
    --exclude-library "libEGL.so*" \
    --exclude-library "libGL.so*" \
    --exclude-library "libGLX.so*" \
    --exclude-library "libGLdispatch.so*" \
    --exclude-library "libdrm.so*" \
    --exclude-library "libgbm.so*"
fi

# Install our custom Wayland/Hyprland AppRun wrapper after linuxdeploy
install -Dm755 "packaging/appimage/AppRun" "${APPDIR}/AppRun"

mkdir -p "$DIST_DIR"
APPIMAGE_NAME="Foldblock-${VERSION}-x86_64.AppImage"
ARCH=x86_64 appimagetool --no-appstream "${APPDIR}" "${DIST_DIR}/${APPIMAGE_NAME}"

(
  cd "$DIST_DIR"
  sha256sum "$APPIMAGE_NAME" > "${APPIMAGE_NAME}.sha256"
)

echo "Built ${DIST_DIR}/${APPIMAGE_NAME}"
