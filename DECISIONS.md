# Autonomous Design Decisions (`storage-mgr`)

This document records implementation choices made autonomously where minor details were left open in the specification.

1. **Workspace Edition & MSRV**:
   - Used Rust edition `2021` with `rust-version = "1.80"` as permitted (`2021` or `2024`, MSRV `1.80+`) for maximum compatibility across Arch/CachyOS toolchains.

2. **Installed Binary Paths (`systemd 262` Conflict Avoidance)**:
   - The Cargo CLI crate and unprivileged local binary remain named `storagectl` (for direct builds and `~/.local/bin/storagectl`).
   - Because `systemd >= 262` on Arch/CachyOS ships its own `/usr/bin/storagectl` and bash/zsh completions, `packaging/PKGBUILD` installs the system-wide CLI binary as `/usr/bin/storagemgr` (with matching `/usr/share/.../storagemgr` completions) so `pacman -U` installs with zero file conflicts.
   - Background daemons `storaged-user` and `storaged-helper` install to `/usr/lib/storagemgr/storaged-user` and `/usr/lib/storagemgr/storaged-helper` respectively, referenced consistently by `data/systemd/*.service`, `data/dbus/org.storagemgr.Helper1.service`, and `packaging/PKGBUILD`.

3. **Mount Capacity & Boot Mount Thresholds**:
   - `/boot` and `/efi` use the boot/kernel space thresholds (warning `< 15%` or `< 200 MiB` free; critical `< 5%` or `< 80 MiB` free).
   - Low-storage alerts and desktop notifications are suppressed specifically for `/boot/efi` (typical small FAT32 EFI System Partition), while `is_boot_mount` and `is_system_protected` remain `true` so destructive operations stay blocked.
   - General mounts use `< 15%` free (warning) and `< 5%` free (critical).
   - Virtual/pseudo kernel filesystems (`proc`, `sysfs`, `tmpfs`, `devtmpfs`, `efivarfs`, `squashfs`, `overlay`, AppImage FUSE mounts, etc.) are filtered out from primary storage mount lists.

4. **Plan-then-Commit Execution Split**:
   - Cleanup plans (`ActionPlan`) are serialized deterministically and hashed with SHA-256 (`plan_digest`). Plans default to a 10-minute (`600s`) TTL and are capped at a hard maximum of `3600s` inside `storaged-helper` to prevent forged long-lived plans.
   - Plans are stored locally under `$XDG_RUNTIME_DIR/storage-mgr/plans/<digest>.json` with `0600` permissions.
   - When `storagectl clean apply --plan <digest>` runs without `--yes` in a non-TTY context, it fails with exit code `2` rather than prompting or proceeding unsafely.
   - Root-owned cleanup targets (`pacman` via `paccache -rk<n>` and `journal` via `journalctl --vacuum-size=64M`) are verified and executed by `storaged-helper` as `root`; user-owned cache targets (`aur`, `shaders` inside `$XDG_CACHE_HOME` / `$HOME`) are skipped by `storaged-helper` and cleaned unprivileged by `storagectl` after canonical path containment checks.

5. **Polkit No-Agent Detection**:
   - `storaged-helper` queries `org.freedesktop.PolicyKit1.Authority.CheckAuthorization` using the D-Bus `Header::sender()` unique bus name (never caller PIDs).
   - When `interactive = true` and Polkit returns `is_authorized = false` with `is_challenge = true` (and without `polkit.dismissed = "true"`), or reports missing authentication agent, `storaged-helper` returns `org.storagemgr.Error.NoPolkitAgent`, allowing `storagectl` to exit with code `3` and print a Hyprland `hyprpolkitagent` startup hint.

6. **Waybar Latency Optimization**:
   - `storagectl status --format waybar` attempts a non-blocking Unix socket query to `storaged-user` with a `35ms` timeout before falling back to direct unprivileged `/proc/self/mountinfo` + `statvfs` + `lsblk` reads, ensuring `< 50ms` responsiveness and zero Polkit prompts.

7. **Reserved Destructive Guardrail**:
   - `storaged-helper` includes `PreflightDestructive` (gated by `org.storagemgr.device.destructive`) and `ensure_not_protected_for_destructive_op` to reject destructive actions on active `/`, `/boot`, `/efi`, `/boot/efi`, or active swap devices in `/proc/swaps`.

8. **IPC Framing**:
   - `storaged-user` uses newline-delimited JSON (NDJSON) over `$XDG_RUNTIME_DIR/storage-mgr.sock` (`0600`), supporting one-shot queries (`GetSnapshot`, `GetWaybarStatus`, `RefreshNow`, `ScanCleanup`) and streaming event subscriptions (`SubscribeEvents`).

9. **Desktop GUI Stack (`storage-gui` via Tauri v2 + React + Material 3 Expressive)**:
   - Implemented the graphical desktop companion as `crates/storage-gui` using Tauri v2 (native system WebKitGTK-4.1 webview) + React + TypeScript + Vite + Tailwind CSS + Framer Motion + `@material/material-color-utilities`.
   - Window chrome is frameless (`decorations: false`, `transparent: false`, `1240x820`, min `960x640`, title `Storage Manager`, id `org.storagemgr.Gui`) with a top drag region and tonal window controls matching tiling/floating Hyprland desktops cleanly.
   - All privileged root operations remain strictly inside `storaged-helper` (Polkit-gated over system D-Bus) and UDisks2; the GUI backend spawns zero shell scripts or unvalidated external commands.

10. **Wallpaper & Expressive Color Seed Integration**:
    - `storage-gui` defaults to a dark Slate Periwinkle (`#5B82C4`) `SchemeTonalSpot` palette computed via HCT and exposes mood presets plus a `"Sync from Desktop"` trigger (`read_system_theme_seed`) that inspects `~/.local/state/caelestia/scheme.json`, `~/.config/matugen/...`, and `~/.cache/wal/colors.json`.
    - Expressive wavy linear/circular progress rings and morphing loaders throttle or freeze cleanly whenever `prefers-reduced-motion: reduce` matches or the user selects `"Reduced"` in the Theme & Motion modal.

11. **Analyzer Hidden Grouping, Safe Launcher & On-Demand Metadata**:
    - Dotfiles, freedesktop `.hidden` siblings, and mount-root OS directories (`lost+found`, `proc`, `sys`, `dev`, `run`, `boot`, `srv`, `snap`) collapse into a single pinned **Hidden & System Items** card at the top of Analyzer (and a dedicated tile in Treemap view) without suppressing disk usage visibility; active search pierces the collapsed group automatically.
    - Rich UNIX permissions (`mode`, symlink target) and sibling `.hidden` lists are read on-demand when inspecting a directory or selecting an entry rather than bloating every `FsNode` in the 350k-entry in-memory scan tree.
    - **`Open with`**, **`Reveal in File Manager`**, and **`Open Terminal Here`** execute cleanly without shell interpolation (`gio launch` / `gtk-launch`, `org.freedesktop.FileManager1.ShowItems`, `$TERMINAL` fallback, and detached `process_group(0)` spawning).
    - **Move to Trash** supports an **Undo** snackbar backed by `trash::os_limited::{list, restore_all}`, while **Delete Permanently** requires explicit confirmation and protects system roots, active mounts, and `$HOME` top-level directories.

12. **Dynamic vs. Custom Persistent Theme & Extension Open-With Memory**:
    - Theme preferences default to **Dynamic** mode (`storagemgr.gui.theme.v2`), reading desktop scheme files (`~/.local/state/caelestia/scheme.json`, pywal, matugen) on startup and every `4s`, while Mood Presets and custom colors switch to **Custom Persistent** mode until switched back to Dynamic.
    - `Open with` persists the last-used handler (desktop app, custom command, Reveal, or Terminal) keyed by file extension (or folder/MIME) in `localStorage` and pins it at the top of the picker and Inspector quick actions.

13. **Split Track Packaging & Standalone AppImage Portability**:
    - `packaging/PKGBUILD` is structured as an Arch split package (`pkgbase=foldblock`, `pkgname=('foldblock-cli' 'foldblock')`) so headless/terminal users can install `foldblock-cli` with zero GTK/WebKitGTK dependencies while desktop users add `foldblock` (`Foldblock` GUI, `org.foldblock.App.desktop`, and scalable/rasterized Treemap Squircle icons).
    - Because `systemd >= 262` on CachyOS/Arch (`262.2-1` verified on host) owns `/usr/bin/storagectl` and its shell completions, `package_foldblock-cli()` installs the system CLI binary as `/usr/bin/foldblock-cli` (with `/usr/bin/foldblock-tui` and `/usr/bin/storagemgr` symlinks, and `provides`/`conflicts`/`replaces=('storagemgr')`), while the portable CLI tarball (`packaging/cli/build-cli-tarball.sh`) keeps `bin/storagectl`, `bin/foldblock-cli -> storagectl`, and `bin/foldblock-tui -> storagectl` for conflict-free extraction under `~/.local/bin` or `/usr/local/bin`.
    - System daemon paths moved cleanly to `/usr/lib/foldblock/storaged-{user,helper}` across `data/systemd/*.service`, `data/dbus/org.storagemgr.Helper1.service`, and `packaging/PKGBUILD`; Tauri desktop app identifier aligned to `org.foldblock.App` (`StartupWMClass=org.foldblock.App`).
    - When `storage-gui` runs standalone (e.g., via `APPIMAGE` without `storaged-user` or `org.storagemgr.Helper1` installed), overview and cleanup scans fall back transparently to `storage-core`, UDisks2 actions stay native, and privileged host commands (`smartctl`, `paccache`, `journalctl --vacuum-size=64M`, `pacman`, `btrfs`, `snapper`) fall back to allowlisted `pkexec` invocations with calm UI notices when optional host packages are absent.

14. **Native Windows 10/11 (`x86_64-pc-windows-msvc`) Port & Strict Zero-Bloat Linux Isolation**:
    - Every platform-specific Windows dependency (`windows-sys 0.59` with only `Win32_Foundation`, `Win32_Storage_FileSystem`, `Win32_System_IO`, `Win32_System_Registry`, `Win32_UI_Shell`) is gated strictly under `[target.'cfg(target_os = "windows")'.dependencies]`, while Linux-only crates (`rustix`, `zbus`, `libc`) are gated under `[target.'cfg(target_os = "linux")'.dependencies]`. No cross-platform abstraction crates (such as `sysinfo`) were added.
    - Existing Linux modules and daemons (`packaging/*`, `crates/storaged-user`, `crates/storaged-helper`) remain untouched; Windows implementations live in `#[cfg(target_os = "windows")]` sibling modules (`crates/storage-core/src/windows.rs`, plus `#[cfg(target_os = "windows")]` handlers in `storagectl` and `storage-gui`).
    - **Storage & Devices**: Windows fixed/removable volumes (`GetLogicalDriveStringsW`, `GetDriveTypeW`, `GetDiskFreeSpaceExW`, `GetVolumeInformationW`), physical disk/partition topology (`Get-PhysicalDisk` / `Get-Partition` / `Get-Volume` via `CREATE_NO_WINDOW`), SMART telemetry (`Get-StorageReliabilityCounter`), and removable drive eject (`Shell.Application` Eject verb) operate natively; Linux `storagectl` D-Bus / `UnixStream` paths are gated out cleanly on Windows with local `build_local_snapshot` fallback.
    - **Analyzer & Desktop Integration**: `std::fs::canonicalize` results strip the `\\?\` verbatim UNC prefix before UI display, Explorer reveal (`explorer.exe /select,"..."`), or `ShellExecuteExW`; Windows allocated cluster sizes use `GetCompressedFileSizeW` and junction/reparse point loop protection checks `FILE_ATTRIBUTE_REPARSE_POINT` (`0x400`) and volume root matching; Windows hidden/system entries (`FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`, `$Recycle.Bin`, `pagefile.sys`, `hiberfil.sys`, `swapfile.sys`, `System Volume Information`) group under **Hidden & System Items**.
    - **Cleanup, Apps, Theme & UI**: Windows cleanup scans `%TEMP%`, `C:\Windows\Temp` (when writable), Recycle Bin (`SHQueryRecycleBinW` / `SHEmptyRecycleBinW`), `%LOCALAPPDATA%` DirectX/NVIDIA/AMD shader caches, and developer caches (`Cargo`, `npm`, `pip`, `NuGet`, `uv`); installed apps read HKLM/HKCU `Uninstall` registry keys + `%LOCALAPPDATA%`/`%APPDATA%` folders and run `QuietUninstallString`/`UninstallString` or `msiexec /x`; dynamic theming reads `HKCU\Software\Microsoft\Windows\DWM\AccentColor` (`0xAABBGGRR` -> `#RRGGBB`); and the React UI hides Linux-only Btrfs navigation and LUKS/mount buttons when `get_platform() === "windows"`.
    - **Windows Release Packaging**: Added `build-windows-gui` (NSIS `.exe` installer + WiX `.msi` using `icons/icon.ico` generated from `org.foldblock.App.svg`) and `build-windows-cli` (`storagectl.exe`, `foldblock-cli.exe`, `foldblock-tui.exe` zip) jobs to `.github/workflows/release.yml`.

15. **Non-Blocking GitHub Release Update Checker (`storage-core::update_check`)**:
    - Implemented shared update checking in `crates/storage-core/src/update_check.rs` targeting `https://api.github.com/repos/metastab/foldblock/releases/latest` with a 5s timeout, `User-Agent: foldblock/<version>`, `v`/`V` prefix stripping, `major.minor.patch` semver comparison against `env!("CARGO_PKG_VERSION")`, 24-hour (`86_400`s) disk caching (`$XDG_CONFIG_HOME/foldblock/update_check.json` on Linux, `%APPDATA%\foldblock\update_check.json` on Windows), and `FOLDBLOCK_NO_UPDATE_CHECK=1|true|yes` opt-out.
    - Used `curl` (with `CREATE_NO_WINDOW` and `powershell.exe Invoke-RestMethod` fallback on Windows) plus existing `serde_json` so `storage-core`, `storaged-user`, `storaged-helper`, and `storagectl` add zero extra TLS/HTTP Rust crate dependencies. Offline/rate-limited failures resolve calmly as `UpdateCheckStatus::Offline`.
    - Added `storagectl update [--check] [--open] [--format <human|json>]` and a non-blocking TUI footer hint (`vX.Y.Z available · storagectl update --open`) when cached updates exist, without polluting `status --format json` or `status --format waybar`.
    - Wired `tauri-plugin-opener` (`opener:allow-open-url`) and strict URL prefix validation (`https://github.com/metastab/foldblock/releases/`) in `storage-gui`, surfacing a **Foldblock vX.Y.Z** status & **Check for updates** control in `ThemeModal` plus a subtle `Update vX.Y.Z available` header pill when a newer release exists.
