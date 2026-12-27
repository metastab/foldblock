# Foldblock Android v1 — Architectural Decisions

## 1. Strict Platform Isolation & Zero-Regression Boundaries
- **Android Rust backend** lives in sibling modules under `crates/storage-core/src/platform/android.rs` and `crates/storage-core/src/analyzer/android.rs`, compiled strictly via `#[cfg(target_os = "android")]` (pure path-pruning and walker unit tests are also enabled under `#[cfg(test)]`).
- **Linux and Windows backends** (`/proc`, `lsblk`, `zbus`, Btrfs, Snapper, `pacman`, `windows_scan.rs`, `NtDirectDir`, `windows_mft.rs`) were left untouched.
- **No shared `FsNode` schema breakage:** Rather than adding an Android-only field to `FsNode` (which would require edits to `windows_common.rs` and `windows_mft.rs`), restricted placeholder directories set `FsNode::is_system = true` and are recorded in `ScanReport::skipped_paths`. The Android UI treats `node.is_system || isRestrictedAndroidPath(node.path, skippedPaths)` as a calm `Restricted` badge with `—` for size.
- **Zero dependency leaks:** `rustix` is declared under `[target.'cfg(target_os = "android")'.dependencies]` inside `crates/storage-core/Cargo.toml` (no `jni`, `ndk`, or heavy Android wrapper crates added to global `[dependencies]`). `jwalk` and `trash` are gated out of Android builds via `[target.'cfg(not(target_os = "android"))'.dependencies]`.
- **Isolated GUI binary:** `storagectl`, `storaged-user`, and `storaged-helper` are excluded from Android builds. `crates/storage-gui/src-tauri` exposes a `lib.rs` (`storage_gui_lib`) entry point with `#[cfg_attr(mobile, tauri::mobile_entry_point)]` while preserving `main.rs` unchanged for desktop targets.

## 2. Public Shared Storage Scope & Honest Breakdown
- Declares `MANAGE_EXTERNAL_STORAGE` (sideloaded APK distribution) plus legacy `READ_EXTERNAL_STORAGE` (`maxSdkVersion="32"`) and `WRITE_EXTERNAL_STORAGE` (`maxSdkVersion="29"`).
- On launch, `AndroidPermissionGate` checks `Environment.isExternalStorageManager()` and re-checks on app foreground (`visibilitychange`). When denied, the app stays peacefully on the onboarding screen with no crash or loop.
- Primary scan root is `/storage/emulated/0`. Hard-skipped before calling `read_dir` (avoiding wasted `EACCES` syscalls):
  - `/storage/emulated/0/Android/data`, `/storage/emulated/0/Android/obb` (plus `/sdcard/` aliases)
  - `/data`, `/proc`, `/sys`, `/system`, `/vendor`
- **No modal root popups:** A passive compact header strip (`Public storage only · Android/data & system files require root`) appears on Overview and Analyzer, paired with a single static explanation card in Settings.
- **Partition gap transparency:** Volume totals come from `StatFs` / `StorageManager` via the Kotlin bridge. `Overview` renders a segmented bar showing **Scanned (Public Storage)**, **Apps / System / Restricted** (`max(0, usedBytes - scannedBytes)` prefixed with `~`), and **Free**. `Analyzer` offers a `Scanned Size` / `Gap Breakdown` toggle without pretending restricted folders have known sizes.
- **External storage stub:** Secondary SD/USB OTG volumes detected via `StorageManager.storageVolumes` / `getExternalFilesDirs(null)` render as read-only indicator cards labeled `Scanning not supported in v1`.

## 3. Walker & Cancellation
- Uses a bounded iterative POSIX walker (`MAX_SCAN_DEPTH = 64`, `MAX_SCAN_NODES = 250_000`) to avoid call-stack overflow and memory spikes behind Android FUSE/`sdcardfs`.
- Reuses existing `ScanReport`, `FsNode`, and `ScanProgressCounters` with existing 150 ms throttled `analyze-progress` IPC events.
- Cancels cleanly on user Stop or `document.visibilityState === "hidden"`.

## 4. Kotlin / Tauri v2 Bridge
- Uses an inline Tauri v2 Android plugin (`crates/storage-gui/src-tauri/src/android_plugin.rs` + `FoldblockBridgePlugin.kt`) under package `org.foldblock.App` — zero third-party wrapper crates.
- Commands exposed: `hasAllFilesAccess`, `requestAllFilesAccess`, `getStorageSummary`, `openFile`, and `shareFile` (using `FileProvider` `content://` URIs with restricted-path blocking on both Rust and Kotlin sides).
- Hardware/gesture back button routes through `OnBackPressedCallback` into `window.__FOLDBLOCK_ON_BACK__()` so overlays and Analyzer breadcrumbs unwind before leaving the app.
- Targets Android SDK 36 (`minSdk = 24`, `targetSdk = 36`, `compileSdk = 36`) and NDK r27c (`27.2.12479018`).

## 5. Mobile-First UI Isolation
- All Android views live under `crates/storage-gui/src/android/` and are rendered via a short-circuit in `App.tsx` when `platform === "android"`.
- Desktop views (`NavRail`, `TopSearchBar`, `OverviewView`, `DevicesView`, `BtrfsView`, `AnalyzerView`, `AppsView`, `ThemeModal`) remain visually and functionally unchanged. `CleanupView.tsx` only gained four exhaustive label entries for Android's `CleanupTargetKind` variants.
- Uses a 4-tab bottom navigation bar (`Overview`, `Analyzer`, `Cleanup`, `Settings`), hides desktop tabs (`Btrfs`, `Devices`, `Apps`), replaces tables with single-column touch cards, and uses tap/long-press bottom sheets (`Open`, `Share`, `Details`, `Delete`).
- Safe public Android cleanup targets: `DCIM/.thumbnails`, `Pictures/.thumbnails`, `Movies/.thumbnails`, empty non-standard public folders (low risk, auto-selectable), `.Trash` and `Download` (explicitly marked review-first and never auto-selected).

## 6. Release Version Bump (`v0.3.0` -> `v0.4.0`)
- Per explicit user instruction ("Update the release files to upgrade the tag and overall foldblock version"), version files are bumped in a separate release step after running the spec's zero-diff verification on `packaging/`, `crates/storaged-user/`, and `crates/storaged-helper/`.
- Only `pkgver=0.4.0` is updated in `packaging/PKGBUILD`, matching historical release commits (`9c8a91b`, `b090773`, `df2312e`), alongside `Cargo.toml`, `Cargo.lock`, `crates/storage-gui/package.json`, `crates/storage-gui/package-lock.json`, `crates/storage-gui/src-tauri/tauri.conf.json`, `.github/workflows/release.yml` (adding `build-android-apk` outputting `Foldblock-android-<version>-arm64.apk` + `.sha256`), and `README.md`.
- Note on Linux `overlayfs` test environments: `analyzer.rs` tests with `one_file_system: true` fail inside container `overlayfs` mounts because directory `st_dev` (23) differs from newly written file `st_dev` (24). Existing Linux `analyzer.rs` logic was intentionally preserved unchanged to honor zero-regression isolation; these tests pass on standard `ext4`/`btrfs` hosts (including CI `ubuntu-22.04`).
