<div align="center">
  <img src="data/icons/hicolor/scalable/apps/org.foldblock.App.svg" width="84" height="84" alt="Foldblock logo" />
  <h1>Foldblock</h1>
  <p>
    <strong>A modern Material 3 disk analyzer, cleanup utility, Btrfs/Snapper manager, and app remover for Linux.</strong><br />
    Available as a native desktop GUI, an interactive terminal UI (<code>foldblock-tui</code>), and a fast CLI (<code>foldblock-cli</code>).
  </p>

  <p>
    <a href="https://github.com/metastab/foldblock/releases/latest">
      <img src="https://img.shields.io/github/v/release/metastab/foldblock?style=for-the-badge&label=Latest%20Release&color=6750A4" alt="Latest Release" />
    </a>
    <a href="https://github.com/metastab/foldblock/issues">
      <img src="https://img.shields.io/github/issues/metastab/foldblock?style=for-the-badge&label=Issues&color=E86B58" alt="GitHub Issues" />
    </a>
    <img src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-2E7D32?style=for-the-badge" alt="License MIT / Apache-2.0" />
  </p>
</div>

---

## <img src="data/icons/readme/tech.svg" width="24" height="24" align="absmiddle" alt="" /> Technologies Used

<p align="center">
  <img src="https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white" alt="Rust" />
  <img src="https://img.shields.io/badge/Tauri_v2-24C8D8?style=for-the-badge&logo=tauri&logoColor=white" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/React_19-20232A?style=for-the-badge&logo=react&logoColor=61DAFB" alt="React 19" />
  <img src="https://img.shields.io/badge/TypeScript-3178C6?style=for-the-badge&logo=typescript&logoColor=white" alt="TypeScript" />
  <img src="https://img.shields.io/badge/Tailwind_CSS-0F172A?style=for-the-badge&logo=tailwindcss&logoColor=38BDF8" alt="Tailwind CSS" />
  <img src="https://img.shields.io/badge/Vite-646CFF?style=for-the-badge&logo=vite&logoColor=white" alt="Vite" />
  <img src="https://img.shields.io/badge/Material_3-757575?style=for-the-badge&logo=materialdesign&logoColor=white" alt="Material Design 3" />
  <img src="https://img.shields.io/badge/Framer_Motion-0055FF?style=for-the-badge&logo=framer&logoColor=white" alt="Framer Motion" />
  <img src="https://img.shields.io/badge/Arch_%2F_CachyOS-1793D1?style=for-the-badge&logo=archlinux&logoColor=white" alt="Arch / CachyOS" />
  <img src="https://img.shields.io/badge/Hyprland-58E1FF?style=for-the-badge&logo=hyprland&logoColor=000000" alt="Hyprland" />
  <img src="https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&logo=linux&logoColor=000000" alt="Linux" />
  <img src="https://img.shields.io/badge/systemd-201A26?style=for-the-badge&logo=systemd&logoColor=white" alt="systemd" />
</p>

## <img src="data/icons/readme/features.svg" width="24" height="24" align="absmiddle" alt="" /> What It Includes

- **Overview:** Mounted filesystem health, space left, inode telemetry, and quick jump to disk analysis.
- **Devices:** Drive hierarchy, SMART/NVMe health, SSD TRIM check, and mount/unlock/eject controls.
- **Btrfs & Snapper:** Subvolumes, compression stats, snapshots, and scrub/balance actions.
- **Cleanup:** Safe preview & cleanup for package caches, logs, shader caches, and queued build folders.
- **Analyzer:** Interactive folder treemap & table with fast sorting, extension breakdown, open/reveal actions, and safe delete/trash.
- **Apps:** Inspect installed apps (Pacman, AUR, Flatpak, local `.desktop`) with cache, user data, and complete uninstall controls.
- **Adaptive Theme:** Syncs colors automatically with your wallpaper (Caelestia / Matugen / pywal) or custom accent presets.

---

## <img src="data/icons/readme/download.svg" width="24" height="24" align="absmiddle" alt="" /> What to Download

Head to the **[Latest Release](https://github.com/metastab/foldblock/releases/latest)** page and pick the option that matches your system:

| What you want | File(s) to download | Best for |
|---|---|---|
| **Desktop App (Arch / CachyOS)** | **Both** `foldblock-<ver>-x86_64.pkg.tar.zst` **and** `foldblock-cli-<ver>-x86_64.pkg.tar.zst` | Native Arch package install (`pacman -U`) |
| **Desktop App (Any Linux Distro)** | `Foldblock-<ver>-x86_64.AppImage` | Quickest way to try without installing |
| **Terminal Only (Arch / CachyOS)** | `foldblock-cli-<ver>-x86_64.pkg.tar.zst` | Lightweight CLI & TUI with no GUI dependencies |
| **Terminal Only (Any Linux Distro)** | `foldblock-cli-<ver>-linux-x86_64.tar.gz` | Portable CLI & TUI bundle (`glibc >= 2.35`) |

> **Note:** You can ignore `foldblock-debug-*.pkg.tar.zst` unless you are capturing debug symbols for a bug report. You can verify any download with `sha256sum -c SHA256SUMS`.

---

## <img src="data/icons/readme/run.svg" width="24" height="24" align="absmiddle" alt="" /> How to Run

### Option 1: Portable AppImage (Any Linux Distro)

```bash
chmod +x Foldblock-*.AppImage
./Foldblock-*.AppImage
```

That's it — no installation or extra setup required.

---

### Option 2: Arch Linux / CachyOS (Recommended)

Download **both** `.pkg.tar.zst` files (`foldblock` depends on `foldblock-cli`), then install them together:

```bash
sudo pacman -U foldblock-cli-[0-9]*.pkg.tar.zst foldblock-[0-9]*.pkg.tar.zst
```

Run once after installing to reload D-Bus and start background telemetry:

```bash
sudo systemctl reload dbus
systemctl --user daemon-reload
systemctl --user enable --now storaged-user.service
```

**Run it:**
- Open **Foldblock** from your application launcher, or run:
  ```bash
  foldblock       # Material 3 Desktop GUI
  foldblock-tui   # Keyboard-first Terminal UI
  foldblock-cli   # CLI commands (--help for options)
  ```

---

### Option 3: Terminal-Only CLI & TUI

**On Arch / CachyOS:**
```bash
sudo pacman -U foldblock-cli-[0-9]*.pkg.tar.zst
foldblock-tui
```

**On Ubuntu / Fedora / Other Linux:**
```bash
tar -xzf foldblock-cli-*-linux-x86_64.tar.gz
install -Dm755 foldblock-cli-*/bin/storagectl ~/.local/bin/foldblock-cli
ln -sf foldblock-cli ~/.local/bin/foldblock-tui
foldblock-tui
```

---

## <img src="data/icons/readme/tips.svg" width="24" height="24" align="absmiddle" alt="" /> Good to Know

- **Password Prompts:** Privileged actions (such as uninstalling system packages, SMART checks, or Btrfs maintenance) use your desktop Polkit agent if one is active (e.g. `hyprpolkitagent` or `plasma-polkit-agent`). If your desktop does not have a Polkit agent running, Foldblock automatically displays an in-app password dialog.
- **Hyprland & Waybar:** Ready-to-use snippets are included in [examples/hyprland-gui.conf](examples/hyprland-gui.conf), [examples/hyprland-picker.sh](examples/hyprland-picker.sh), and [examples/waybar.json](examples/waybar.json).

<details>
<summary><strong>Building from Source (Optional)</strong></summary>

```bash
# Build frontend
cd crates/storage-gui
npm install && npm run build
cd ../..

# Test & build workspace binaries
cargo test --workspace --locked
cargo build --workspace --release
```

</details>

---

## <img src="data/icons/readme/bugs.svg" width="24" height="24" align="absmiddle" alt="" /> Reporting Bugs

Found a bug or hit an issue on your system? Please **[open an issue](https://github.com/metastab/foldblock/issues/new)** after quickly checking existing issues.

Including these details helps get it fixed fast:
1. **Release version & install method** (e.g. `v0.1.1` `.pkg.tar.zst`, `.AppImage`, CLI tarball, or local build)
2. **Distro & desktop / compositor** (e.g. CachyOS + Hyprland, Arch + KDE Plasma, Ubuntu + GNOME)
3. **Steps to reproduce** and what happened vs. what you expected
4. **Screenshot or error output** (any toast message in the app or terminal output when launched from a terminal)
