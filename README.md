<div align="center">
  <img src="data/icons/hicolor/scalable/apps/org.foldblock.App.svg" width="84" height="84" alt="Foldblock logo" />
  <h1>Foldblock</h1>
  <p>
    <strong>A modern Material 3 disk analyzer, cleanup utility, drive telemetry inspector, and app remover for Linux, Windows, and Android.</strong><br />
    Available as a native desktop GUI, an isolated Android APK (public shared storage), an interactive terminal UI (<code>foldblock-tui</code>), and a fast CLI (<code>foldblock-cli</code>).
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
  <img src="https://img.shields.io/badge/Windows_10%2F11-0078D4?style=for-the-badge&logo=data%3Aimage%2Fsvg%2Bxml%3Bbase64%2CPHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0id2hpdGUiPjxwYXRoIGQ9Ik0zIDQuNSAxMS4yIDMuM3Y4LjJIM1Y0LjV6bTkuMi0xLjNMMjEgMnY5LjVoLTguOFYzLjJ6TTMgMTIuNWg4LjJ2OC4yTDMgMTkuNXYtN3ptOS4yIDBIMjFWMjJsLTguOC0xLjJ2LTguM3oiLz48L3N2Zz4%3D" alt="Windows 10/11" />
  <img src="https://img.shields.io/badge/Android_11+-3DDC84?style=for-the-badge&logo=android&logoColor=000000" alt="Android 11+" />
  <img src="https://img.shields.io/badge/systemd-201A26?style=for-the-badge&logo=systemd&logoColor=white" alt="systemd" />
</p>

## <img src="data/icons/readme/features.svg" width="24" height="24" align="absmiddle" alt="" /> What It Includes

- **Overview:** Mounted filesystem health, space left, inode telemetry, and quick jump to disk analysis (on Android: honest **Scanned** vs **Apps / System / Restricted** partition gap bar + read-only external storage detection).
- **Devices:** Drive hierarchy, SMART/NVMe health, SSD TRIM check, mount/unlock controls *(Linux)*, and safe eject.
- **Btrfs & Snapper *(Linux)*:** Subvolumes, compression stats, snapshots, and scrub/balance actions.
- **Cleanup:** Safe preview & cleanup for package caches, logs, shader caches, Windows Temp / Recycle Bin, public Android thumbnail caches / empty folders, and dev/build folders.
- **Analyzer:** Interactive folder treemap & table (touch cards + action bottom sheets on Android) with fast sorting, extension breakdown, open/share/reveal actions, and safe Trash / Recycle Bin or permanent delete.
- **Apps *(Desktop)*:** Inspect installed apps (Pacman, AUR, Flatpak, local `.desktop` on Linux; Registry & AppData programs on Windows) with cache, user data, and complete uninstall controls.
- **Adaptive Theme & Updates:** Syncs colors automatically with your desktop accent/wallpaper (Caelestia / Matugen / pywal on Linux, Windows Accent on Windows) or custom presets, with a built-in GitHub release checker.

---

## <img src="data/icons/readme/download.svg" width="24" height="24" align="absmiddle" alt="" /> What to Download

Head to the **[Latest Release](https://github.com/metastab/foldblock/releases/latest)** page and pick the option that matches your system:

| What you want | File to download | Best for |
|---|---|---|
| **Desktop App (Windows 10 / 11)** | `Foldblock-<ver>-x64-setup.exe` or `.msi` | Native Windows installer (no admin required for setup `.exe`) |
| **Desktop App (Arch / CachyOS)** | `foldblock-<ver>-x86_64.pkg.tar.zst` | Single-file Arch install (GUI + CLI + TUI + daemons) |
| **Desktop App (Any Linux Distro)** | `Foldblock-<ver>-x86_64.AppImage` | Quickest way to try without installing |
| **Android App (Sideload APK, ARM64)** | `Foldblock-android-<ver>-arm64.apk` | Isolated mobile GUI for public shared storage (no root required) |
| **Terminal Only (Windows 10 / 11)** | `foldblock-cli-<ver>-windows-x86_64.zip` | Portable Windows `foldblock-cli.exe` & `foldblock-tui.exe` |
| **Terminal Only (Arch / CachyOS)** | `foldblock-cli-<ver>-x86_64.pkg.tar.zst` | Lightweight CLI & TUI with no GUI dependencies |
| **Terminal Only (Any Linux Distro)** | `foldblock-cli-<ver>-linux-x86_64.tar.gz` | Portable CLI & TUI bundle (`glibc >= 2.35`) |

> **Tip:** Verify downloads with `sha256sum -c SHA256SUMS` (or `Get-FileHash -Algorithm SHA256` on Windows).

---

## <img src="data/icons/readme/run.svg" width="24" height="24" align="absmiddle" alt="" /> How to Run

### Option 1: Windows 10 / 11

- **Desktop GUI:** Run `Foldblock-<ver>-x64-setup.exe` (or `Foldblock-<ver>-x64.msi`) and launch **Foldblock** from the Start Menu.
- **Terminal CLI / TUI:** Extract `foldblock-cli-<ver>-windows-x86_64.zip` and run:
  ```powershell
  .\foldblock-tui.exe   # Interactive Terminal UI
  .\foldblock-cli.exe   # CLI commands (--help for options)
  ```

### Option 2: Android (Sideloaded APK, v1 Public Shared Storage)

- Install `Foldblock-android-<ver>-arm64.apk` on Android 11+ (`arm64-v8a`).
- On first launch, grant **All files access** (`MANAGE_EXTERNAL_STORAGE`) when prompted so Foldblock can analyze `/storage/emulated/0`.
- Restricted folders (`Android/data`, `Android/obb`, `/data`, `/system`, `/vendor`) are hard-skipped without root and shown calmly as **Restricted**.

---

### Option 3: Portable AppImage (Any Linux Distro)

```bash
chmod +x Foldblock-*.AppImage
./Foldblock-*.AppImage
```

That's it — no installation or extra setup required.

---

### Option 4: Arch Linux / CachyOS (Recommended on Arch)

Download `foldblock-<ver>-x86_64.pkg.tar.zst` (standalone — includes the GUI, CLI, TUI, and daemons) and install it with one command:

```bash
sudo pacman -U foldblock-[0-9]*.pkg.tar.zst
```

*(If upgrading from `v0.1.1` or earlier where `foldblock-cli` was installed separately, confirm replacing `foldblock-cli` when `pacman` prompts.)*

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

### Option 5: Terminal-Only CLI & TUI (Linux)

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

- **Checking for Updates:** Foldblock caches update checks for 24 hours and notifies you inside the app and TUI footer when a newer release is available. You can trigger a check manually from **Theme → Check for updates** or via `foldblock-cli update --check --open` (set `FOLDBLOCK_NO_UPDATE_CHECK=1` to disable).
- **Password Prompts (Linux):** Privileged actions (such as uninstalling system packages, SMART checks, or Btrfs maintenance) use your desktop Polkit agent if one is active (e.g. `hyprpolkitagent` or `plasma-polkit-agent`). If your desktop does not have a Polkit agent running, Foldblock automatically displays an in-app password dialog.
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
1. **Release version & install method** (e.g. `v0.2.0` `.pkg.tar.zst`, `.AppImage`, Windows `.exe`/`.msi`, CLI `.tar.gz`/`.zip`, or local build)
2. **OS / Distro & desktop** (e.g. Windows 11, CachyOS + Hyprland, Arch + KDE Plasma, Ubuntu + GNOME)
3. **Steps to reproduce** and what happened vs. what you expected
4. **Screenshot or error output** (any toast message in the app or terminal output when launched from a terminal)
