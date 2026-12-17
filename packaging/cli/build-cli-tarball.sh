#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT_DIR"

VERSION="${1:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n1)}"
STAGE_NAME="foldblock-cli-${VERSION}"
DIST_DIR="${ROOT_DIR}/dist"
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked -p storagectl -p storaged-user -p storaged-helper

for bin in storagectl storaged-user storaged-helper; do
  strip "target/release/${bin}"
done

PKG_ROOT="${STAGE_DIR}/${STAGE_NAME}"
mkdir -p \
  "${PKG_ROOT}/bin" \
  "${PKG_ROOT}/share/systemd" \
  "${PKG_ROOT}/share/dbus" \
  "${PKG_ROOT}/share/polkit"

install -Dm755 "target/release/storagectl" "${PKG_ROOT}/bin/storagectl"
ln -s storagectl "${PKG_ROOT}/bin/foldblock-cli"
ln -s storagectl "${PKG_ROOT}/bin/foldblock-tui"
install -Dm755 "target/release/storaged-user" "${PKG_ROOT}/bin/storaged-user"
install -Dm755 "target/release/storaged-helper" "${PKG_ROOT}/bin/storaged-helper"

install -Dm644 "data/systemd/storaged-user.service" "${PKG_ROOT}/share/systemd/storaged-user.service"
install -Dm644 "data/systemd/storaged-helper.service" "${PKG_ROOT}/share/systemd/storaged-helper.service"
install -Dm644 "data/dbus/org.storagemgr.Helper1.service" "${PKG_ROOT}/share/dbus/org.storagemgr.Helper1.service"
install -Dm644 "data/dbus/org.storagemgr.conf" "${PKG_ROOT}/share/dbus/org.storagemgr.conf"
install -Dm644 "data/polkit/org.storagemgr.policy" "${PKG_ROOT}/share/polkit/org.storagemgr.policy"

cat > "${PKG_ROOT}/README.txt" <<EOF
Foldblock CLI / TUI (${VERSION}) — Lightweight Portable Bundle (Zero GUI Dependencies)
======================================================================================

Quick User Install (~/.local/bin — recommended on systemd >= 262 / CachyOS / Arch):
  install -Dm755 bin/storagectl    ~/.local/bin/storagectl
  ln -sf storagectl                ~/.local/bin/foldblock-cli
  ln -sf storagectl                ~/.local/bin/foldblock-tui

System-Wide Install (/usr/local/bin):
  sudo install -Dm755 bin/storagectl /usr/local/bin/foldblock-cli
  sudo ln -sf foldblock-cli /usr/local/bin/foldblock-tui

Optional Telemetry Daemon & Privileged D-Bus Helper:
  - Copy bin/storaged-user and bin/storaged-helper to /usr/lib/foldblock/
  - Install share/systemd/*.service to /usr/lib/systemd/{user,system}/
  - Install share/dbus/* and share/polkit/* to /usr/share/{dbus-1,polkit-1}/
  - Run: sudo systemctl reload dbus && systemctl --user enable --now storaged-user.service

Run the interactive TUI:
  foldblock-tui          (or: foldblock-cli tui)
EOF

mkdir -p "$DIST_DIR"
TAR_NAME="${STAGE_NAME}-linux-x86_64.tar.gz"
tar -C "$STAGE_DIR" -czf "${DIST_DIR}/${TAR_NAME}" "$STAGE_NAME"

(
  cd "$DIST_DIR"
  sha256sum "$TAR_NAME" > "${TAR_NAME}.sha256"
)

echo "Built ${DIST_DIR}/${TAR_NAME}"
