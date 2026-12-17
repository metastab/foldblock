# Foldblock — Arch/CachyOS + Hyprland Storage Manager

`Foldblock` (`foldblock` GUI, `foldblock-tui` TUI, and `storagectl` CLI) is a privilege-separated storage management suite built for Arch Linux / **CachyOS** and **Hyprland**.

## Architecture

1. **`storagectl` / `foldblock-cli` / `foldblock-tui`** (`~/.local/bin/storagectl` + `foldblock-tui`, or `/usr/bin/foldblock-cli` + `/usr/bin/foldblock-tui` via `PKGBUILD` to avoid colliding with `systemd >= 262`'s `/usr/bin/storagectl`): Unprivileged CLI (`--json`, `--format waybar`, `--no-daemon`, `--ask-auth`), event watcher (`watch`), and keyboard-first `ratatui` TUI (`foldblock-tui` or `storagectl tui`).
2. **`storaged-user`** (`/usr/lib/foldblock/storaged-user`): Unprivileged `systemd --user` daemon listening on `$XDG_RUNTIME_DIR/storage-mgr.sock` (`0600`). Caches mount/device state for `< 50ms` Waybar reads and sends desktop alerts via `org.freedesktop.Notifications` with a 15-minute per-mount cooldown.
3. **`storaged-helper`** (`/usr/lib/foldblock/storaged-helper`): Idle-exiting (120s) D-Bus-activated root helper (`org.storagemgr.Helper1`) gated by **Polkit** (`Header::sender()` bus name verification). Executes only allowlisted binaries without a shell (`/usr/bin/btrfs`, `/usr/bin/snapper`, `/usr/bin/paccache`, `/usr/bin/journalctl`, `/usr/bin/smartctl`, `/usr/bin/compsize`).
4. **`foldblock`** (`/usr/bin/foldblock`, desktop ID `org.foldblock.App`): Standalone Material 3 Expressive Tauri v2 desktop GUI. Works natively with `storaged-user`/`storaged-helper`, or transparently in standalone AppImage mode with `storage-core` direct reads, UDisks2, and `pkexec` fallback.

## Building & Testing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --workspace --release
```

## Separate Release Tracks & Installation

Foldblock ships two **independent tracks** so terminal-only hosts do not pull WebKitGTK/GTK, while desktop users get either a native package or a portable AppImage:

### Track 1: CLI / TUI (Lightweight — Zero GUI Dependencies)

- **Arch / CachyOS split package (`foldblock-cli`)**:
  ```bash
  cd packaging
  makepkg -s
  sudo pacman -U foldblock-cli-*.pkg.tar.zst
  ```
  Installs `/usr/bin/foldblock-cli`, `/usr/bin/foldblock-tui`, `/usr/lib/foldblock/storaged-{user,helper}`, systemd units, D-Bus service config, and Polkit rules with only `udisks2` + `polkit` runtime dependencies.

- **Portable Linux Tarball (`foldblock-cli-<version>-linux-x86_64.tar.gz`)** (Arch, CachyOS, Fedora, Ubuntu, Debian, Mint):
  ```bash
  # Build locally (Node.js not required)
  ./packaging/cli/build-cli-tarball.sh

  # Or unpack a release tarball into ~/.local/bin
  tar -xzf foldblock-cli-0.1.0-linux-x86_64.tar.gz
  install -Dm755 foldblock-cli-0.1.0/bin/storagectl ~/.local/bin/storagectl
  ln -sf storagectl ~/.local/bin/foldblock-cli
  ln -sf storagectl ~/.local/bin/foldblock-tui
  ```

### Track 2: Standalone Desktop GUI (`Foldblock`)

- **Arch / CachyOS split package (`foldblock`)** (depends on `foldblock-cli`, adds `/usr/bin/foldblock`, `.desktop` entry `org.foldblock.App`, and Treemap Squircle icons):
  ```bash
  sudo pacman -U packaging/foldblock-0.1.0-*.pkg.tar.zst
  ```

- **Portable Cross-Distro AppImage (`Foldblock-<version>-x86_64.AppImage`)** (Ubuntu 22.04 `glibc` baseline with Wayland/Hyprland `AppRun`):
  ```bash
  # Build reproducibly inside Ubuntu 22.04 container
  docker build -t foldblock-appimage-builder -f packaging/appimage/Dockerfile .
  docker run --rm -v "$PWD:/work" -w /work foldblock-appimage-builder bash packaging/appimage/build-appimage.sh

  # Run directly (works standalone even without storaged-user / Helper1)
  chmod +x dist/Foldblock-0.1.0-x86_64.AppImage
  ./dist/Foldblock-0.1.0-x86_64.AppImage
  ```

Enable the user telemetry daemon (native install):

```bash
sudo systemctl reload dbus
systemctl --user daemon-reload
systemctl --user enable --now storaged-user.service
```

### Hyprland & Polkit Agent

Privileged operations (`btrfs`, `snap`, `smart`, `clean apply` for root targets) require a Polkit authentication agent in your Wayland session. In `~/.config/hypr/hyprland.conf`:

```ini
exec-once = systemctl --user start hyprpolkitagent
bind = $mainMod, D, exec, /usr/share/doc/foldblock-cli/examples/hyprland-picker.sh
```

### Waybar Setup

Merge `examples/waybar.json` into `~/.config/waybar/config.jsonc`:

```jsonc
"custom/storage": {
  "exec": "storagectl status --format waybar",
  "return-type": "json",
  "interval": 10,
  "tooltip": true,
  "on-click": "kitty -e foldblock-tui"
}
```

Style classes emitted by `--format waybar`: `ok`, `warning`, `critical`, `busy`.

## Key Commands

```bash
# Fast status & Waybar JSON
storagectl status
storagectl status --json
storagectl status --format waybar

# Block devices, UDisks2 & SMART
storagectl device list
storagectl device list --removable --json
storagectl device smart /dev/nvme0n1
storagectl device mount /dev/sdb1
storagectl device unlock <uuid> --keyfile /path/to/key
storagectl device eject /dev/sdb1

# CachyOS Btrfs & Snapper
storagectl btrfs usage --mount /
storagectl btrfs subvolumes --mount /
storagectl btrfs scrub start --mount /
storagectl snap list --config root
storagectl snap create --config root --description "before-update"

# Plan-then-Commit Cache & Journal Cleanup
storagectl clean scan --targets pacman,aur,journal,shaders --keep 3
storagectl clean apply --plan <sha256-digest> --yes

# WinDirStat-style Disk Analyzer (CLI + TUI)
storagectl analyze /home
storagectl analyze /home --type files --flat --top 20
storagectl analyze /home --by-ext --top 15
storagectl analyze /home --tui

# Installed Applications Inspector & Remover (CLI + [6] Apps TUI)
storagectl app list
storagectl app info firefox
storagectl app clean-cache firefox --yes
storagectl app clean-storage firefox --yes
storagectl app remove <app> --yes
storagectl app tui

# Event stream, TUI & GUI
storagectl watch
foldblock-tui          # or: storagectl tui
foldblock              # or: storagectl gui
```

## Desktop GUI (`Foldblock` / `storage-gui`)

`Foldblock` (`crates/storage-gui`) provides a **Material 3 Expressive** desktop application built with **Tauri v2**, React, Vite, Framer Motion, and `@material/material-color-utilities`:

- **Dynamic Tonal Palette**: Dark surface hierarchy generated from mood presets (`Slate Periwinkle`, `Burgundy Coral`, `Emerald Moss`, `Amber Clay`), custom hex seeds, or desktop wallpaper schemes (Caelestia, Matugen, pywal).
- **Live Storage Views**:
  - `Overview`: Mount capacity gauges, inode telemetry, alerts, and quick jump to Disk Analyzer.
  - `Devices`: Block device hardware hierarchy, sysfs SSD/TRIM/scheduler/temperature, SMART health via Polkit (guarded on virtual `zram`/`loop` devices), UDisks2 mount/unlock/lock/eject, and protected system mount locks.
  - `Btrfs`: Subvolume list, compression efficiency, Snapper snapshot create/delete, scrub/balance jobs (or clean summary on ext4/XFS systems).
  - `Cleanup`: Live target scanner, queued build artifacts from Analyzer, risk tiers, queue drawer, and wavy progress execution.
  - `Analyzer`: Mount picker, tracked-file % scan progress, pinned Hidden & System Items block (Table & Treemap parity), `Open with` desktop launcher, `Reveal in File Manager`, `Open Terminal Here`, scoped `This folder | Full mount` extension filters, multi-select bulk actions, keyboard shortcuts (`j/k`, `Enter/l`, `Backspace/h`, `o`, `c`, `Ctrl+H`, `Delete`, `1-6`), undoable Trash, and checked Permanent Delete.
  - `Apps`: Scoped app browser (`GUI`, `Explicit`, `All`, `AUR`, `Local`) with stacked `System + Storage + Cache` bars and cache/storage/uninstall actions.

```bash
# Build frontend assets first (required by Tauri embed)
cd crates/storage-gui
npm install
npm run build

# Build and run the desktop binary
cd ../..
cargo build --release -p storage-gui
```

See [examples/hyprland-gui.conf](examples/hyprland-gui.conf) for Hyprland floating rules and hotkey configuration.

## Exit Codes

- `0`: Success
- `1`: General runtime / I/O error
- `2`: Invalid CLI arguments or validation failure (including unsupported filesystem capabilities)
- `3`: Polkit authorization denied, cancelled, or no Polkit agent running
- `4`: Safety guardrail blocked operation (protected system mount or expired/invalid plan digest)
- `5`: Target device is busy (with blocking processes when readable from `/proc/*/fd`)
