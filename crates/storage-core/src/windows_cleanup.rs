use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::cleanup::{directory_size_bytes, CleanupScanEnv};
use crate::error::{Result, StorageError};
use crate::model::{CleanupActionMode, CleanupItem, CleanupTargetKind, RiskTier};
use crate::windows::strip_windows_verbatim_prefix;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Minimum size for auto-discovered exact cache/crash folder names (`user_decides`).
const HEURISTIC_EXACT_MIN_BYTES: u64 = 5 * 1024 * 1024;
/// Minimum size for fuzzy name matches (`*cache*`, `*log*`, `*tmp*`, `*crash*`, `*dump*`).
const HEURISTIC_FUZZY_MIN_BYTES: u64 = 10 * 1024 * 1024;
/// Updaters modified within this window are flagged for user review rather than auto-selected.
const RECENT_UPDATER_SECS: u64 = 48 * 3600;
/// Maximum recursion depth inside `%LOCALAPPDATA%` / `%APPDATA%` for heuristic discovery.
const HEURISTIC_MAX_DEPTH: usize = 3;

#[derive(Debug, Clone)]
pub struct WindowsCleanupEnv {
    pub local_appdata: Option<PathBuf>,
    pub roaming_appdata: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
    pub temp_dir: PathBuf,
    pub windows_dir: PathBuf,
    pub program_files_x86: Option<PathBuf>,
    pub running_processes: HashSet<String>,
    pub now: SystemTime,
}

impl WindowsCleanupEnv {
    pub fn from_process_env() -> Self {
        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let roaming_appdata = std::env::var_os("APPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let user_profile = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let temp_dir = std::env::temp_dir();
        let windows_dir = std::env::var_os("SystemRoot")
            .or_else(|| std::env::var_os("WINDIR"))
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let program_files_x86 = std::env::var_os("ProgramFiles(x86)")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                let p = PathBuf::from(r"C:\Program Files (x86)");
                p.is_dir().then_some(p)
            });

        Self {
            local_appdata,
            roaming_appdata,
            user_profile,
            temp_dir,
            windows_dir,
            program_files_x86,
            running_processes: list_running_process_stems(),
            now: SystemTime::now(),
        }
    }

    fn is_process_running(&self, candidates: &[&str]) -> bool {
        candidates.iter().any(|c| {
            let norm = normalize_proc_token(c);
            !norm.is_empty()
                && self
                    .running_processes
                    .iter()
                    .any(|p| p == &norm || (norm.len() >= 5 && p.contains(&norm)))
        })
    }
}

fn normalize_proc_token(raw: &str) -> String {
    raw.trim()
        .to_ascii_lowercase()
        .strip_suffix(".exe")
        .unwrap_or(&raw.trim().to_ascii_lowercase())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

#[cfg(target_os = "windows")]
fn list_running_process_stems() -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(out) = std::process::Command::new("tasklist.exe")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return set;
    };
    if !out.status.success() {
        return set;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('"') {
            if let Some(end) = rest.find('"') {
                let exe = &rest[..end];
                let norm = normalize_proc_token(exe);
                if !norm.is_empty() {
                    set.insert(norm);
                }
            }
        }
    }
    set
}

#[cfg(not(target_os = "windows"))]
fn list_running_process_stems() -> HashSet<String> {
    HashSet::new()
}

/// Normalizes a Windows path string for case-insensitive prefix/dedup comparisons.
fn norm_key(path: &Path) -> String {
    strip_windows_verbatim_prefix(path)
        .to_string_lossy()
        .replace('/', r"\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn is_path_equal_or_under(path: &str, ancestor: &str) -> bool {
    if path == ancestor {
        return true;
    }
    path.len() > ancestor.len()
        && path.starts_with(ancestor)
        && path.as_bytes()[ancestor.len()] == b'\\'
}

/// Canonicalizes a path when it exists (expanding Windows 8.3 short names like `RUNNER~1`
/// to `runneradmin`), otherwise falls back to stripping the verbatim prefix.
fn canonical_or_clean(path: &Path) -> PathBuf {
    std::fs::canonicalize(path)
        .map(|p| strip_windows_verbatim_prefix(&p))
        .unwrap_or_else(|_| strip_windows_verbatim_prefix(path))
}

fn is_strictly_under(path: &Path, root: &Path) -> bool {
    let p = norm_key(&canonical_or_clean(path));
    let r = norm_key(&canonical_or_clean(root));
    !r.is_empty() && p.len() > r.len() && p.starts_with(&r) && p.as_bytes()[r.len()] == b'\\'
}

/// Hard-blocked path fragments that must never be offered or cleaned as cache.
fn is_explicitly_excluded_path(path: &Path) -> bool {
    let k = norm_key(path);
    // Non-cache installed app/extension/template folders noted in guide
    let blocked_substrings = [
        r"\winget\packages",
        r"\godot\export_templates",
        r"\steam\steamapps",
        r"\docker\wsl",
        r"\node_modules",
        r"\.git",
        r"\cookies",
        r"\login data",
        r"\bookmarks",
        r"\history",
        r"\local storage",
        r"\indexeddb",
        r"\web data",
        r"\sync data",
        r"\sessions",
        r"\preferences",
        r"\programdata\package cache",
        r"\package cache",
        r"\windows\prefetch",
    ];
    if blocked_substrings.iter().any(|s| k.contains(s)) {
        return true;
    }
    // Blender installed extensions: ...\Blender Foundation\Blender\<ver>\extensions
    if k.contains(r"\blender foundation\blender\") && k.contains(r"\extensions") {
        return true;
    }
    // Browser Extensions folder (not VS Code CachedExtensionVSIXs)
    if k.contains(r"\user data\") && (k.ends_with(r"\extensions") || k.contains(r"\extensions\")) {
        return true;
    }
    false
}

/// Simple wildcard matcher supporting `*` (used for `thumbcache_*.db`, `*.nupkg`, `webcache*`).
pub fn matches_simple_glob(pattern: &str, name: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let n = name.to_ascii_lowercase();
    if !p.contains('*') {
        return p == n;
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 {
            if !n.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if idx == parts.len() - 1 {
            if !n[pos..].ends_with(part) {
                return false;
            }
            return true;
        } else if let Some(found) = n[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    true
}

/// Never delete Squirrel metadata files even if a filter somehow matched them.
fn is_protected_squirrel_file(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower == "releases" || lower == ".betaid" || lower == "update.exe"
}

fn matching_files_size_bytes(dir: &Path, pattern: &str) -> (u64, usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    let mut total = 0u64;
    let mut count = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.is_symlink() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if is_protected_squirrel_file(name) {
            continue;
        }
        if matches_simple_glob(pattern, name) {
            total = total.saturating_add(meta.len());
            count += 1;
        }
    }
    (total, count)
}

/// Parses Squirrel folder names like `app-13.2.0` -> `Some((vec![13, 2, 0], "13.2.0"))`.
pub fn parse_squirrel_app_version(dir_name: &str) -> Option<(Vec<u64>, String)> {
    let raw = dir_name
        .strip_prefix("app-")
        .or_else(|| dir_name.strip_prefix("APP-"))?;
    let version_str = raw.trim();
    if version_str.is_empty() {
        return None;
    }
    // Split off pre-release suffix if any (e.g. "1.2.3-beta.1")
    let numeric_part = version_str.split(['-', '+']).next().unwrap_or(version_str);
    let mut nums = Vec::new();
    for seg in numeric_part.split('.') {
        if seg.is_empty() || !seg.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        nums.push(seg.parse::<u64>().ok()?);
    }
    if nums.is_empty() {
        return None;
    }
    Some((nums, version_str.to_string()))
}

fn dir_contains_exe(dir: &Path) -> Option<String> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_file() && !meta.is_symlink() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.to_ascii_lowercase().ends_with(".exe") {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

fn is_file_recently_modified(path: &Path, now: SystemTime, max_age_secs: u64) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    let Ok(mtime) = meta.modified() else {
        return false;
    };
    match now.duration_since(mtime) {
        Ok(elapsed) => elapsed < Duration::from_secs(max_age_secs),
        Err(_) => true, // future timestamp -> treat as recent
    }
}

struct Scanner {
    items: Vec<CleanupItem>,
    seen_keys: HashSet<String>,
    enabled_targets: HashSet<CleanupTargetKind>,
}

impl Scanner {
    fn new(targets: &[CleanupTargetKind]) -> Self {
        Self {
            items: Vec::new(),
            seen_keys: HashSet::new(),
            enabled_targets: targets.iter().copied().collect(),
        }
    }

    fn wants(&self, target: CleanupTargetKind) -> bool {
        self.enabled_targets.contains(&target)
    }

    fn already_claimed(&self, path: &Path) -> bool {
        let k = norm_key(path);
        self.seen_keys
            .iter()
            .any(|seen| is_path_equal_or_under(&k, seen) || is_path_equal_or_under(seen, &k))
    }

    #[allow(clippy::too_many_arguments)]
    fn push_dir(
        &mut self,
        target: CleanupTargetKind,
        path: &Path,
        description: impl Into<String>,
        risk_tier: RiskTier,
        user_decides: bool,
        note: Option<String>,
    ) {
        let clean = strip_windows_verbatim_prefix(path);
        if !clean.is_dir() || is_explicitly_excluded_path(&clean) {
            return;
        }
        let k = norm_key(&clean);
        if self.seen_keys.contains(&k) || self.already_claimed(&clean) {
            return;
        }
        // Always reserve the path even if 0 bytes or target filtered? Only when target enabled and exists.
        if !self.wants(target) {
            return;
        }
        let bytes = directory_size_bytes(&clean);
        if bytes == 0 {
            return;
        }
        self.seen_keys.insert(k);
        self.items.push(CleanupItem {
            target,
            path: clean.display().to_string(),
            description: description.into(),
            reclaimable_bytes: bytes,
            risk_tier,
            command_hint: format!("Clear contents of {}", clean.display()),
            requires_root: false,
            keep_versions: None,
            user_decides,
            note,
            action_mode: CleanupActionMode::ClearDirContents,
            file_filter: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn push_matching_files(
        &mut self,
        target: CleanupTargetKind,
        dir: &Path,
        pattern: &str,
        description: impl Into<String>,
        risk_tier: RiskTier,
        user_decides: bool,
        note: Option<String>,
    ) {
        if !self.wants(target) {
            return;
        }
        let clean_dir = strip_windows_verbatim_prefix(dir);
        if !clean_dir.is_dir() || is_explicitly_excluded_path(&clean_dir) {
            return;
        }
        let display_path = clean_dir.join(pattern);
        let k = norm_key(&display_path);
        if !self.seen_keys.insert(k) {
            return;
        }
        let (bytes, count) = matching_files_size_bytes(&clean_dir, pattern);
        if bytes == 0 || count == 0 {
            return;
        }
        let desc = format!("{} ({count} file(s))", description.into());
        self.items.push(CleanupItem {
            target,
            path: display_path.display().to_string(),
            description: desc,
            reclaimable_bytes: bytes,
            risk_tier,
            command_hint: format!("Delete {pattern} in {}", clean_dir.display()),
            requires_root: false,
            keep_versions: None,
            user_decides,
            note,
            action_mode: CleanupActionMode::RemoveMatchingFiles,
            file_filter: Some(pattern.to_string()),
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn push_single_file(
        &mut self,
        target: CleanupTargetKind,
        file: &Path,
        description: impl Into<String>,
        risk_tier: RiskTier,
        user_decides: bool,
        note: Option<String>,
    ) {
        if !self.wants(target) {
            return;
        }
        let clean = strip_windows_verbatim_prefix(file);
        if is_explicitly_excluded_path(&clean) {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(&clean) else {
            return;
        };
        if !meta.is_file() || meta.is_symlink() || meta.len() == 0 {
            return;
        }
        let k = norm_key(&clean);
        if !self.seen_keys.insert(k) {
            return;
        }
        self.items.push(CleanupItem {
            target,
            path: clean.display().to_string(),
            description: description.into(),
            reclaimable_bytes: meta.len(),
            risk_tier,
            command_hint: format!("Delete {}", clean.display()),
            requires_root: false,
            keep_versions: None,
            user_decides,
            note,
            action_mode: CleanupActionMode::RemoveFile,
            file_filter: None,
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn push_remove_dir(
        &mut self,
        target: CleanupTargetKind,
        dir: &Path,
        description: impl Into<String>,
        risk_tier: RiskTier,
        user_decides: bool,
        note: Option<String>,
    ) {
        if !self.wants(target) {
            return;
        }
        let clean = strip_windows_verbatim_prefix(dir);
        if !clean.is_dir() || is_explicitly_excluded_path(&clean) {
            return;
        }
        let k = norm_key(&clean);
        if self.seen_keys.contains(&k) || self.already_claimed(&clean) {
            return;
        }
        let bytes = directory_size_bytes(&clean);
        if bytes == 0 {
            return;
        }
        self.seen_keys.insert(k);
        self.items.push(CleanupItem {
            target,
            path: clean.display().to_string(),
            description: description.into(),
            reclaimable_bytes: bytes,
            risk_tier,
            command_hint: format!("Remove old folder {}", clean.display()),
            requires_root: false,
            keep_versions: None,
            user_decides,
            note,
            action_mode: CleanupActionMode::RemoveDir,
            file_filter: None,
        });
    }
}

pub fn scan_windows_cleanup_with_env(
    targets: &[CleanupTargetKind],
    wenv: &WindowsCleanupEnv,
    recycle_bin_bytes: u64,
) -> Vec<CleanupItem> {
    let mut scanner = Scanner::new(targets);

    // 1. Recycle Bin
    if scanner.wants(CleanupTargetKind::RecycleBin) && recycle_bin_bytes > 0 {
        scanner.items.push(CleanupItem {
            target: CleanupTargetKind::RecycleBin,
            path: "Recycle Bin".to_string(),
            description: "Empty Windows Recycle Bin".to_string(),
            reclaimable_bytes: recycle_bin_bytes,
            risk_tier: RiskTier::Medium,
            command_hint: "SHEmptyRecycleBinW".to_string(),
            requires_root: false,
            keep_versions: None,
            user_decides: true,
            note: Some("Permanently removes items currently in the Recycle Bin".to_string()),
            action_mode: CleanupActionMode::EmptyRecycleBin,
            file_filter: None,
        });
    }

    // 2. Windows Temp, Crash Dumps, Thumbnails, OS Caches
    scanner.push_dir(
        CleanupTargetKind::Temp,
        &wenv.temp_dir,
        "User Temp (%TEMP%)",
        RiskTier::Low,
        false,
        Some("In-use files are skipped safely".to_string()),
    );
    if let Some(local) = &wenv.local_appdata {
        let local_temp = local.join("Temp");
        if norm_key(&canonical_or_clean(&local_temp))
            != norm_key(&canonical_or_clean(&wenv.temp_dir))
        {
            scanner.push_dir(
                CleanupTargetKind::Temp,
                &local_temp,
                "LocalAppData Temp",
                RiskTier::Low,
                false,
                Some("In-use files are skipped safely".to_string()),
            );
        }
        scanner.push_dir(
            CleanupTargetKind::Temp,
            &local.join("CrashDumps"),
            "Windows Crash Dumps",
            RiskTier::Low,
            false,
            Some("Old .dmp crash dump files".to_string()),
        );
        scanner.push_matching_files(
            CleanupTargetKind::Temp,
            &local.join(r"Microsoft\Windows\Explorer"),
            "thumbcache_*.db",
            "Explorer Thumbnail Cache",
            RiskTier::Low,
            false,
            Some("Rebuilt automatically as you browse folders".to_string()),
        );
        scanner.push_matching_files(
            CleanupTargetKind::Temp,
            &local.join(r"Microsoft\Windows\Explorer"),
            "iconcache_*.db",
            "Explorer Icon Cache",
            RiskTier::Low,
            false,
            Some("Rebuilt automatically by Windows Explorer".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Temp,
            &local.join(r"Microsoft\Windows\INetCache"),
            "Windows INetCache",
            RiskTier::Low,
            false,
            Some("Legacy WinINet web cache".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Temp,
            &local.join(r"Microsoft\Windows\WER"),
            "Windows Error Reporting Queue",
            RiskTier::Low,
            false,
            Some("Submitted/archived crash reports".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Review,
            &local.join(r"Microsoft\Windows\Caches"),
            "Windows Shell Caches",
            RiskTier::Medium,
            true,
            Some("Windows shell metadata cache — let you decide before clearing".to_string()),
        );
    }

    scanner.push_dir(
        CleanupTargetKind::Temp,
        &wenv.windows_dir.join("Temp"),
        r"Windows Temp (C:\Windows\Temp)",
        RiskTier::Low,
        false,
        Some("Some in-use or admin-protected files will be skipped safely".to_string()),
    );
    scanner.push_dir(
        CleanupTargetKind::Review,
        &wenv.windows_dir.join(r"SoftwareDistribution\Download"),
        "Windows Update Download Cache",
        RiskTier::Medium,
        true,
        Some(
            "Already-downloaded Windows Update files — may require Administrator privileges"
                .to_string(),
        ),
    );
    scanner.push_dir(
        CleanupTargetKind::Review,
        &wenv.windows_dir.join("Minidump"),
        "Windows Kernel Minidumps",
        RiskTier::Medium,
        true,
        Some("BSOD crash minidumps — may require Administrator privileges".to_string()),
    );

    // 3. GPU & DirectX Shader Caches
    if let Some(local) = &wenv.local_appdata {
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join("D3DSCache"),
            "DirectX Shader Cache (D3DSCache)",
            RiskTier::Low,
            false,
            Some("Rebuilt automatically by DirectX apps".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"NVIDIA\DXCache"),
            "NVIDIA DXCache",
            RiskTier::Low,
            false,
            Some("DirectX shader cache for NVIDIA GPUs".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"AMD\DxCache"),
            "AMD DxCache",
            RiskTier::Low,
            false,
            Some("DirectX shader cache for AMD GPUs".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"AMD\DxcCache"),
            "AMD DxcCache",
            RiskTier::Low,
            false,
            Some("DirectX shader compiler cache for AMD GPUs".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"Intel\ShaderCache"),
            "Intel Shader Cache",
            RiskTier::Low,
            false,
            Some("Rebuilt automatically by Intel GPU driver".to_string()),
        );
        // Explicitly flagged as user-decides per guide (avoids game shader stutter!)
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"NVIDIA\GLCache"),
            "NVIDIA OpenGL/Vulkan GLCache",
            RiskTier::Medium,
            true,
            Some(
                "May cause brief shader recompilation stutter in games while rebuilding"
                    .to_string(),
            ),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"NVIDIA\OptixCache"),
            "NVIDIA OptiX Cache",
            RiskTier::Medium,
            true,
            Some(
                "Raytracing shader cache — slows first launch/render while rebuilding".to_string(),
            ),
        );
        scanner.push_dir(
            CleanupTargetKind::Shaders,
            &local.join(r"NVIDIA Corporation\NV_Cache"),
            "NVIDIA Legacy NV_Cache",
            RiskTier::Medium,
            true,
            Some("May cause brief shader recompilation stutter in older games".to_string()),
        );
    }

    // 4. Superseded Squirrel app versions, .nupkg caches, and *-updater installers
    if let Some(local) = &wenv.local_appdata {
        scan_squirrel_apps(&mut scanner, local, wenv);
        scan_updater_dirs(&mut scanner, local, wenv);
    }

    // 5. Dev Tool & Package Manager Caches
    scan_dev_caches(&mut scanner, wenv);

    // 6. Browsers (all profiles, strictly cache-only — never cookies/logins/history/IndexedDB)
    scan_browser_caches(&mut scanner, wenv);

    // 7. Game Launchers & Desktop App Caches
    scan_app_caches(&mut scanner, wenv);

    // 8. Deep Heuristic Discovery Scanner ("Let you decide")
    if scanner.wants(CleanupTargetKind::Review) {
        if let Some(local) = &wenv.local_appdata {
            scan_heuristic_root(&mut scanner, local, "LocalAppData");
        }
        if let Some(roaming) = &wenv.roaming_appdata {
            scan_heuristic_root(&mut scanner, roaming, "AppData");
        }
    }

    scanner.items
}

fn scan_squirrel_apps(scanner: &mut Scanner, local: &Path, wenv: &WindowsCleanupEnv) {
    let Ok(entries) = std::fs::read_dir(local) else {
        return;
    };
    for entry in entries.flatten() {
        let app_dir = entry.path();
        if !app_dir.is_dir() || is_explicitly_excluded_path(&app_dir) {
            continue;
        }
        let Some(app_name) = app_dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let has_update_exe = app_dir.join("Update.exe").is_file();
        let packages_dir = app_dir.join("packages");
        let has_packages = packages_dir.is_dir();
        if !has_update_exe && !has_packages {
            continue;
        }

        let mut versions: Vec<(Vec<u64>, String, PathBuf)> = Vec::new();
        if let Ok(sub_entries) = std::fs::read_dir(&app_dir) {
            for sub in sub_entries.flatten() {
                let sub_path = sub.path();
                if !sub_path.is_dir() {
                    continue;
                }
                if let Some(name) = sub_path.file_name().and_then(|n| n.to_str()) {
                    if let Some((parsed, ver_str)) = parse_squirrel_app_version(name) {
                        versions.push((parsed, ver_str, sub_path));
                    }
                }
            }
        }

        // Only consider real Squirrel layouts (either multiple app-* versions or packages/*.nupkg)
        if versions.is_empty() && !has_packages {
            continue;
        }

        versions.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let app_running = wenv.is_process_running(&[app_name]);

        if versions.len() >= 2 {
            let newest = versions.last().unwrap();
            if let Some(newest_exe) = dir_contains_exe(&newest.2) {
                let is_running = app_running || wenv.is_process_running(&[&newest_exe]);
                for (_, old_ver, old_dir) in &versions[..versions.len() - 1] {
                    let (risk, user_decides, note) = if is_running {
                        (
                            RiskTier::Medium,
                            true,
                            format!(
                                "Kept newer app-{} ({newest_exe}), but {app_name} appears to be running — close before removing",
                                newest.1
                            ),
                        )
                    } else {
                        (
                            RiskTier::Low,
                            false,
                            format!(
                                "Superseded Squirrel version — verified newer app-{} ({newest_exe}) exists",
                                newest.1
                            ),
                        )
                    };
                    scanner.push_remove_dir(
                        CleanupTargetKind::Updates,
                        old_dir,
                        format!("{app_name} old version (app-{old_ver})"),
                        risk,
                        user_decides,
                        Some(note),
                    );
                }
            }
        }

        if has_packages {
            // Only offer .nupkg if the newest app version exists (or packages has .nupkg with Update.exe)
            let has_valid_newest = versions
                .last()
                .and_then(|v| dir_contains_exe(&v.2))
                .is_some();
            if has_valid_newest || has_update_exe {
                let (risk, user_decides, note) = if app_running {
                    (
                        RiskTier::Medium,
                        true,
                        "Keeps RELEASES & .betaId intact; app appears to be running".to_string(),
                    )
                } else {
                    (
                        RiskTier::Low,
                        false,
                        "Keeps RELEASES & .betaId so auto-updates continue working".to_string(),
                    )
                };
                scanner.push_matching_files(
                    CleanupTargetKind::Updates,
                    &packages_dir,
                    "*.nupkg",
                    format!("{app_name} Squirrel .nupkg cache"),
                    risk,
                    user_decides,
                    Some(note),
                );
            }
        }
    }
}

fn scan_updater_dirs(scanner: &mut Scanner, local: &Path, wenv: &WindowsCleanupEnv) {
    let Ok(entries) = std::fs::read_dir(local) else {
        return;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || is_explicitly_excluded_path(&dir) {
            continue;
        }
        let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let Some(base_name) = lower.strip_suffix("-updater") else {
            continue;
        };
        if base_name.is_empty() {
            continue;
        }
        let display_base = &name[..base_name.len()];
        let is_running = wenv.is_process_running(&[base_name, &base_name.replace('-', "")]);

        // Direct installers (e.g. arduino-ide-updater\installer.exe)
        if let Ok(files) = std::fs::read_dir(&dir) {
            for f in files.flatten() {
                let p = f.path();
                if p.is_dir() {
                    if p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("pending"))
                    {
                        if let Ok(pending_files) = std::fs::read_dir(&p) {
                            for pf in pending_files.flatten() {
                                let pp = pf.path();
                                let Some(pname) = pp.file_name().and_then(|n| n.to_str()) else {
                                    continue;
                                };
                                let pl = pname.to_ascii_lowercase();
                                if !(pl.ends_with(".exe")
                                    || pl.ends_with(".msi")
                                    || pl.ends_with(".nupkg"))
                                {
                                    continue;
                                }
                                let recent =
                                    is_file_recently_modified(&pp, wenv.now, RECENT_UPDATER_SECS);
                                let note = if is_running && recent {
                                    format!("{display_base} is running and this pending update is recent — let you decide")
                                } else if is_running {
                                    format!("{display_base} appears to be running — review pending update before deleting")
                                } else if recent {
                                    "Recently downloaded pending update (under 48h old) — let you decide".to_string()
                                } else {
                                    "Cached pending updater installer (older than 48h)".to_string()
                                };
                                let review = is_running || recent;
                                scanner.push_single_file(
                                    CleanupTargetKind::Updates,
                                    &pp,
                                    format!("{display_base} Pending Updater ({pname})"),
                                    if review {
                                        RiskTier::Medium
                                    } else {
                                        RiskTier::Low
                                    },
                                    review,
                                    Some(note),
                                );
                            }
                        }
                    }
                    continue;
                }
                let Some(fname) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let fl = fname.to_ascii_lowercase();
                if !(fl.ends_with(".exe") || fl.ends_with(".msi") || fl.ends_with(".nupkg")) {
                    continue;
                }
                let recent = is_file_recently_modified(&p, wenv.now, RECENT_UPDATER_SECS);
                let review = is_running || recent;
                let note = if is_running && recent {
                    format!("{display_base} is running and update is recent — let you decide")
                } else if is_running {
                    format!("{display_base} appears to be running — review updater installer before deleting")
                } else if recent {
                    "Recently downloaded updater installer (under 48h old) — let you decide"
                        .to_string()
                } else {
                    "Cached updater installer (older than 48h)".to_string()
                };
                scanner.push_single_file(
                    CleanupTargetKind::Updates,
                    &p,
                    format!("{display_base} Updater Installer ({fname})"),
                    if review {
                        RiskTier::Medium
                    } else {
                        RiskTier::Low
                    },
                    review,
                    Some(note),
                );
            }
        }
    }
}

fn scan_dev_caches(scanner: &mut Scanner, wenv: &WindowsCleanupEnv) {
    if let Some(local) = &wenv.local_appdata {
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Microsoft\vscode-cpptools\ipch"),
            "VS Code C++ IntelliSense Cache (ipch)",
            RiskTier::Low,
            false,
            Some("Precompiled header cache — VS Code rebuilds it automatically".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Microsoft\TypeScript"),
            "TypeScript Server Cache",
            RiskTier::Low,
            true,
            Some("Rebuilt automatically by editor TypeScript language server".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join("npm-cache"),
            "npm Cache",
            RiskTier::Low,
            false,
            Some("Downloaded npm tarballs — node_modules stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Yarn\Cache"),
            "Yarn Cache",
            RiskTier::Low,
            false,
            Some("Downloaded Yarn packages — node_modules stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join("pnpm-cache"),
            "pnpm Metadata Cache",
            RiskTier::Low,
            false,
            Some("Rebuilt on next pnpm install".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"pnpm\store"),
            "pnpm Package Store",
            RiskTier::Medium,
            true,
            Some(
                "Content-addressable store — clearing forces re-downloads on next install"
                    .to_string(),
            ),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"pip\cache"),
            "Python pip Cache",
            RiskTier::Low,
            false,
            Some("Downloaded Python wheels — installed packages stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"uv\cache"),
            "Python uv Cache",
            RiskTier::Low,
            false,
            Some("Downloaded Python packages — virtualenvs stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join("go-build"),
            "Go Build Cache",
            RiskTier::Low,
            false,
            Some("Rebuilt automatically on next `go build`".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Composer\cache"),
            "PHP Composer Cache",
            RiskTier::Low,
            false,
            Some("Downloaded Composer archives — vendor dirs stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"NuGet\v3-cache"),
            "NuGet v3 Cache",
            RiskTier::Low,
            false,
            Some("NuGet HTTP metadata cache".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"NuGet\http-cache"),
            "NuGet HTTP Cache",
            RiskTier::Low,
            false,
            Some("NuGet HTTP metadata cache".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"node-gyp\Cache"),
            "node-gyp Header Cache",
            RiskTier::Low,
            false,
            Some("Re-downloaded if needed when compiling native Node addons".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join("ms-playwright"),
            "Playwright Browser Cache",
            RiskTier::Medium,
            true,
            Some("Downloaded browser binaries — re-downloading takes time & bandwidth".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Cypress\Cache"),
            "Cypress Binary Cache",
            RiskTier::Medium,
            true,
            Some("Downloaded Cypress binaries — re-downloading takes time".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Unity\cache"),
            "Unity Package & Asset Cache",
            RiskTier::Low,
            false,
            Some("Re-fetched automatically by Unity Hub/Editor".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"UnrealEngine\Common\DerivedDataCache"),
            "Unreal Engine DerivedDataCache",
            RiskTier::Medium,
            true,
            Some("Shader/asset cache — rebuilding can take a long time".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &local.join(r"Docker\log"),
            "Docker Desktop Logs",
            RiskTier::Low,
            false,
            Some("Diagnostic logs only — containers & volumes untouched".to_string()),
        );

        // JetBrains IDE caches & logs
        let jetbrains = local.join("JetBrains");
        if let Ok(entries) = std::fs::read_dir(&jetbrains) {
            for ent in entries.flatten() {
                let prod = ent.path();
                if !prod.is_dir() {
                    continue;
                }
                let Some(name) = prod.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                scanner.push_dir(
                    CleanupTargetKind::DevCache,
                    &prod.join("log"),
                    format!("JetBrains {name} Logs"),
                    RiskTier::Low,
                    false,
                    Some("IDE diagnostic logs".to_string()),
                );
                scanner.push_dir(
                    CleanupTargetKind::DevCache,
                    &prod.join("tmp"),
                    format!("JetBrains {name} Temp"),
                    RiskTier::Low,
                    false,
                    None,
                );
                scanner.push_dir(
                    CleanupTargetKind::DevCache,
                    &prod.join("caches"),
                    format!("JetBrains {name} Index Cache"),
                    RiskTier::Medium,
                    true,
                    Some("IDE indexes rebuild on next project open".to_string()),
                );
            }
        }
    }

    // Roaming: VS Code family & npm-cache
    if let Some(roaming) = &wenv.roaming_appdata {
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &roaming.join("npm-cache"),
            "npm Cache (Roaming)",
            RiskTier::Low,
            false,
            Some("Downloaded npm tarballs — node_modules stay intact".to_string()),
        );

        let editors = [
            ("Code", "VS Code", "code"),
            ("Code - Insiders", "VS Code Insiders", "codeinsiders"),
            ("Cursor", "Cursor", "cursor"),
            ("Windsurf", "Windsurf", "windsurf"),
            ("VSCodium", "VSCodium", "vscodium"),
            ("Antigravity", "Antigravity", "antigravity"),
            ("Antigravity IDE", "Antigravity IDE", "antigravity"),
        ];
        for (folder, label, proc_name) in editors {
            let base = roaming.join(folder);
            if !base.is_dir() {
                continue;
            }
            let running = wenv.is_process_running(&[proc_name]);
            let running_note = if running {
                " (app is running — locked files skipped)"
            } else {
                ""
            };
            scanner.push_dir(
                CleanupTargetKind::DevCache,
                &base.join("CachedExtensionVSIXs"),
                format!("{label} CachedExtensionVSIXs"),
                RiskTier::Low,
                false,
                Some(format!(
                    "Downloaded .vsix installers — installed extensions stay intact{running_note}"
                )),
            );
            scanner.push_dir(
                CleanupTargetKind::DevCache,
                &base.join("CachedData"),
                format!("{label} CachedData"),
                RiskTier::Low,
                false,
                Some(format!(
                    "V8 bytecode cache — rebuilt automatically{running_note}"
                )),
            );
            for (sub, sub_label) in [
                ("Cache", "Cache"),
                ("Code Cache", "Code Cache"),
                ("GPUCache", "GPUCache"),
                ("DawnCache", "DawnCache"),
                ("DawnWebGPUCache", "DawnWebGPUCache"),
                ("Crashpad", "Crashpad"),
                ("logs", "Logs"),
            ] {
                scanner.push_dir(
                    CleanupTargetKind::DevCache,
                    &base.join(sub),
                    format!("{label} {sub_label}"),
                    RiskTier::Low,
                    false,
                    if running {
                        Some("App is running — locked files will be skipped safely".to_string())
                    } else {
                        None
                    },
                );
            }
        }
    }

    // User profile dev caches
    if let Some(home) = &wenv.user_profile {
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &home.join(r".cargo\registry\cache"),
            "Cargo Registry Crate Cache",
            RiskTier::Low,
            false,
            Some("Downloaded .crate archives — installed crates stay intact".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &home.join(r".cargo\registry\src"),
            "Cargo Registry Extracted Sources",
            RiskTier::Medium,
            true,
            Some("Re-extracted automatically from crates.io or cache on next build".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &home.join(r".nuget\packages"),
            "Global NuGet Package Cache",
            RiskTier::Medium,
            true,
            Some("Clearing forces NuGet to re-download packages on next restore".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &home.join(r".gradle\caches"),
            "Gradle Cache",
            RiskTier::Medium,
            true,
            Some("Clearing forces Gradle to re-download dependencies on next build".to_string()),
        );
        scanner.push_dir(
            CleanupTargetKind::DevCache,
            &home.join(r".m2\repository"),
            "Maven Local Repository",
            RiskTier::Medium,
            true,
            Some("Clearing forces Maven to re-download dependencies on next build".to_string()),
        );

        // ~/.cache/<subdir> (surface notable caches & heavy ML caches separately)
        let dot_cache = home.join(".cache");
        if let Ok(entries) = std::fs::read_dir(&dot_cache) {
            for ent in entries.flatten() {
                let p = ent.path();
                if !p.is_dir() {
                    continue;
                }
                let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let lower = name.to_ascii_lowercase();
                let heavy_ml = matches!(
                    lower.as_str(),
                    "huggingface" | "torch" | "whisper" | "ollama" | "ms-playwright" | "puppeteer"
                );
                let safe_known = matches!(
                    lower.as_str(),
                    "node-gyp" | "pip" | "typescript" | "pre-commit" | "fontconfig"
                );
                if safe_known {
                    scanner.push_dir(
                        CleanupTargetKind::DevCache,
                        &p,
                        format!("User .cache ({name})"),
                        RiskTier::Low,
                        false,
                        Some("Rebuilt automatically on next use".to_string()),
                    );
                } else if heavy_ml {
                    scanner.push_dir(
                        CleanupTargetKind::DevCache,
                        &p,
                        format!("User .cache ({name})"),
                        RiskTier::Medium,
                        true,
                        Some("Large downloaded models/binaries — re-downloading takes significant time".to_string()),
                    );
                } else if directory_size_bytes(&p) >= HEURISTIC_EXACT_MIN_BYTES {
                    scanner.push_dir(
                        CleanupTargetKind::Review,
                        &p,
                        format!("User .cache ({name})"),
                        RiskTier::Medium,
                        true,
                        Some("Auto-detected folder inside .cache — let you decide".to_string()),
                    );
                }
            }
        }
    }
}

fn scan_browser_caches(scanner: &mut Scanner, wenv: &WindowsCleanupEnv) {
    let Some(local) = &wenv.local_appdata else {
        return;
    };

    let chromium_browsers: Vec<(&str, PathBuf, &[&str])> = vec![
        (
            "Microsoft Edge",
            local.join(r"Microsoft\Edge\User Data"),
            &["msedge"],
        ),
        (
            "Microsoft Edge Beta",
            local.join(r"Microsoft\Edge Beta\User Data"),
            &["msedge"],
        ),
        (
            "Microsoft Edge Dev",
            local.join(r"Microsoft\Edge Dev\User Data"),
            &["msedge"],
        ),
        (
            "Microsoft Edge Canary",
            local.join(r"Microsoft\Edge SxS\User Data"),
            &["msedge"],
        ),
        (
            "Google Chrome",
            local.join(r"Google\Chrome\User Data"),
            &["chrome"],
        ),
        (
            "Google Chrome Beta",
            local.join(r"Google\Chrome Beta\User Data"),
            &["chrome"],
        ),
        (
            "Google Chrome Dev",
            local.join(r"Google\Chrome Dev\User Data"),
            &["chrome"],
        ),
        (
            "Google Chrome Canary",
            local.join(r"Google\Chrome SxS\User Data"),
            &["chrome"],
        ),
        (
            "Brave",
            local.join(r"BraveSoftware\Brave-Browser\User Data"),
            &["brave"],
        ),
        (
            "Perplexity Comet",
            local.join(r"Perplexity\Comet\User Data"),
            &["comet"],
        ),
        ("Vivaldi", local.join(r"Vivaldi\User Data"), &["vivaldi"]),
        (
            "Helium",
            local.join(r"imput\Helium\User Data"),
            &["helium", "chrome"],
        ),
        (
            "Chromium",
            local.join(r"Chromium\User Data"),
            &["chrome", "chromium"],
        ),
    ];

    for (browser, user_data, procs) in chromium_browsers {
        if !user_data.is_dir() {
            continue;
        }
        let running = wenv.is_process_running(procs);
        let Ok(profiles) = std::fs::read_dir(&user_data) else {
            continue;
        };
        for prof in profiles.flatten() {
            let prof_path = prof.path();
            if !prof_path.is_dir() {
                continue;
            }
            let Some(prof_name) = prof_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let pl = prof_name.to_ascii_lowercase();
            let is_profile = pl == "default"
                || pl.starts_with("profile ")
                || pl == "guest profile"
                || pl == "system profile";
            if !is_profile {
                continue;
            }
            let prof_suffix = if pl == "default" {
                String::new()
            } else {
                format!(" [{prof_name}]")
            };
            scan_chromium_profile(scanner, browser, &prof_suffix, &prof_path, running);
        }
    }

    // Opera / Opera GX store cache directly in LocalAppData\Opera Software\<edition>
    for (label, rel) in [
        ("Opera", r"Opera Software\Opera Stable"),
        ("Opera GX", r"Opera Software\Opera GX Stable"),
    ] {
        let dir = local.join(rel);
        if dir.is_dir() {
            let running = wenv.is_process_running(&["opera"]);
            scan_chromium_profile(scanner, label, "", &dir, running);
        }
    }

    // Arc (Microsoft Store MSIX path)
    let packages = local.join("Packages");
    if let Ok(entries) = std::fs::read_dir(&packages) {
        for ent in entries.flatten() {
            let name = ent.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if name_str
                .to_ascii_lowercase()
                .starts_with("thebrowsercompany.arc_")
            {
                let ud = ent.path().join(r"LocalCache\Local\Arc\User Data\Default");
                if ud.is_dir() {
                    let running = wenv.is_process_running(&["arc"]);
                    scan_chromium_profile(scanner, "Arc", "", &ud, running);
                }
            }
        }
    }

    // Gecko-based browsers (Firefox, Zen, Floorp, LibreWolf, Waterfox)
    let gecko_browsers = [
        ("Firefox", r"Mozilla\Firefox\Profiles", "firefox"),
        ("Zen Browser", r"zen\Profiles", "zen"),
        ("Floorp", r"Floorp\Profiles", "floorp"),
        ("LibreWolf", r"librewolf\Profiles", "librewolf"),
        ("Waterfox", r"Waterfox\Profiles", "waterfox"),
    ];
    for (browser, rel, proc_name) in gecko_browsers {
        let profiles_root = local.join(rel);
        if !profiles_root.is_dir() {
            continue;
        }
        let running = wenv.is_process_running(&[proc_name]);
        let note = Some(if running {
            "Cookies, history & logins untouched — close browser for maximum space".to_string()
        } else {
            "Cookies, history, bookmarks & logins untouched".to_string()
        });
        let Ok(profiles) = std::fs::read_dir(&profiles_root) else {
            continue;
        };
        for prof in profiles.flatten() {
            let pp = prof.path();
            if !pp.is_dir() {
                continue;
            }
            let pname = pp.file_name().and_then(|n| n.to_str()).unwrap_or("profile");
            for (sub, label) in [
                ("cache2", "Cache"),
                ("startupCache", "Startup Cache"),
                ("jumpListCache", "Jump List Cache"),
                ("shader-cache", "Shader Cache"),
            ] {
                scanner.push_dir(
                    CleanupTargetKind::Browser,
                    &pp.join(sub),
                    format!("{browser} [{pname}] {label}"),
                    RiskTier::Low,
                    false,
                    note.clone(),
                );
            }
        }
    }
}

fn scan_chromium_profile(
    scanner: &mut Scanner,
    browser: &str,
    prof_suffix: &str,
    profile_dir: &Path,
    running: bool,
) {
    let base_note = if running {
        "Logins, cookies & history untouched — close browser for maximum reclaimed space"
    } else {
        "Logins, cookies, history, bookmarks & IndexedDB untouched"
    };
    let safe_subs = [
        ("Cache", "Cache"),
        ("Code Cache", "Code Cache"),
        ("GPUCache", "GPUCache"),
        ("DawnWebGPUCache", "DawnWebGPUCache"),
        ("DawnCache", "DawnCache"),
        ("DawnGraphiteCache", "DawnGraphiteCache"),
        ("GrShaderCache", "GrShaderCache"),
        ("ShaderCache", "ShaderCache"),
        ("Media Cache", "Media Cache"),
        (
            r"Service Worker\CacheStorage",
            "Service Worker CacheStorage",
        ),
        (r"Service Worker\ScriptCache", "Service Worker ScriptCache"),
    ];
    for (rel, label) in safe_subs {
        scanner.push_dir(
            CleanupTargetKind::Browser,
            &profile_dir.join(rel),
            format!("{browser}{prof_suffix} {label}"),
            RiskTier::Low,
            false,
            Some(base_note.to_string()),
        );
    }
}

fn scan_app_caches(scanner: &mut Scanner, wenv: &WindowsCleanupEnv) {
    if let Some(local) = &wenv.local_appdata {
        // Epic Games Launcher — dynamic webcache* (handles webcache_4430 and future versions!)
        let epic_saved = local.join(r"EpicGamesLauncher\Saved");
        if epic_saved.is_dir() {
            let epic_running = wenv.is_process_running(&["epicgameslauncher"]);
            if let Ok(entries) = std::fs::read_dir(&epic_saved) {
                for ent in entries.flatten() {
                    let p = ent.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if name.to_ascii_lowercase().starts_with("webcache") {
                        scanner.push_dir(
                            CleanupTargetKind::AppCache,
                            &p,
                            format!("Epic Games Launcher WebCache ({name})"),
                            RiskTier::Low,
                            false,
                            Some(if epic_running {
                                "Launcher is running — locked files skipped safely".to_string()
                            } else {
                                "Rebuilt automatically by Epic Games Launcher".to_string()
                            }),
                        );
                    }
                }
            }
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &epic_saved.join("Crashes"),
                "Epic Games Launcher Crashes",
                RiskTier::Low,
                false,
                None,
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &epic_saved.join("Logs"),
                "Epic Games Launcher Logs",
                RiskTier::Low,
                false,
                None,
            );
        }

        // Roblox
        let roblox = local.join("Roblox");
        if roblox.is_dir() {
            let running = wenv.is_process_running(&["robloxplayerbeta", "robloxstudio"]);
            let note =
                running.then(|| "Roblox is running — locked files skipped safely".to_string());
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &roblox.join("rbx-storage"),
                "Roblox Asset Cache (rbx-storage)",
                RiskTier::Low,
                false,
                note.clone()
                    .or_else(|| Some("Games re-fetch assets on demand".to_string())),
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &roblox.join("logs"),
                "Roblox Logs",
                RiskTier::Low,
                false,
                note.clone(),
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &roblox.join("http"),
                "Roblox HTTP Cache",
                RiskTier::Low,
                false,
                note.clone(),
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &roblox.join("Downloads"),
                "Roblox Downloads Cache",
                RiskTier::Medium,
                true,
                Some("Cached Roblox installers/assets — let you decide".to_string()),
            );
        }

        // Riot Games (LocalAppData)
        let riot_local = local.join(r"Riot Games\Riot Client");
        if riot_local.is_dir() {
            for (sub, label) in [("Logs", "Logs"), ("Crashes", "Crashes"), ("Cache", "Cache")] {
                scanner.push_dir(
                    CleanupTargetKind::AppCache,
                    &riot_local.join(sub),
                    format!("Riot Client {label} (Local)"),
                    RiskTier::Low,
                    false,
                    None,
                );
            }
        }

        // Steam (LocalAppData)
        scanner.push_dir(
            CleanupTargetKind::AppCache,
            &local.join(r"Steam\htmlcache"),
            "Steam HTML Cache",
            RiskTier::Low,
            false,
            Some("Store/community browser cache — games & saves untouched".to_string()),
        );

        // Spotify
        let spotify = local.join("Spotify");
        if spotify.is_dir() {
            for (sub, label) in [
                (r"Browser\Cache", "Browser Cache"),
                (r"Browser\Code Cache", "Browser Code Cache"),
                (r"Browser\GPUCache", "Browser GPUCache"),
            ] {
                scanner.push_dir(
                    CleanupTargetKind::AppCache,
                    &spotify.join(sub),
                    format!("Spotify {label}"),
                    RiskTier::Low,
                    false,
                    None,
                );
            }
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &spotify.join("Data"),
                "Spotify Audio/Offline Cache",
                RiskTier::Medium,
                true,
                Some("Includes streamed & downloaded songs — clearing requires re-downloading offline playlists".to_string()),
            );
        }

        // Battle.net / EA / Ubisoft / Origin / Overwolf / NVIDIA App
        for (rel, label) in [
            (r"Battle.net\Cache", "Battle.net Cache"),
            (r"Battle.net\BrowserCache", "Battle.net Browser Cache"),
            (r"Battle.net\Logs", "Battle.net Logs"),
            (r"Electronic Arts\EA Desktop\Logs", "EA Desktop Logs"),
            (r"Electronic Arts\EA Desktop\Cache", "EA Desktop Cache"),
            (
                r"Electronic Arts\EA Desktop\CefCache",
                "EA Desktop CEF Cache",
            ),
            (r"Ubisoft Game Launcher\cache", "Ubisoft Connect Cache"),
            (r"Ubisoft Game Launcher\logs", "Ubisoft Connect Logs"),
            (r"Ubisoft Game Launcher\crashes", "Ubisoft Connect Crashes"),
            (r"Origin\Logs", "Origin Logs"),
            (r"Origin\Web Cache", "Origin Web Cache"),
            (r"Overwolf\Log", "Overwolf Logs"),
            (r"Overwolf\BrowserCache", "Overwolf Browser Cache"),
            (
                r"NVIDIA Corporation\NVIDIA App\CefCache",
                "NVIDIA App CEF Cache",
            ),
            (
                r"NVIDIA Corporation\GeForceNOW\CefCache",
                "GeForce NOW CEF Cache",
            ),
        ] {
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &local.join(rel),
                label,
                RiskTier::Low,
                false,
                None,
            );
        }

        // New Microsoft Teams (MSIX)
        let packages = local.join("Packages");
        if let Ok(entries) = std::fs::read_dir(&packages) {
            for ent in entries.flatten() {
                let name = ent.file_name();
                let Some(name_str) = name.to_str() else {
                    continue;
                };
                if name_str.to_ascii_lowercase().starts_with("msteams_") {
                    let web = ent
                        .path()
                        .join(r"LocalCache\Microsoft\MSTeams\EBWebView\Default");
                    for sub in [
                        "Cache",
                        "Code Cache",
                        "GPUCache",
                        r"Service Worker\CacheStorage",
                    ] {
                        scanner.push_dir(
                            CleanupTargetKind::AppCache,
                            &web.join(sub),
                            format!("Microsoft Teams {sub}"),
                            RiskTier::Low,
                            false,
                            None,
                        );
                    }
                }
            }
        }
    }

    // Program Files (x86)\Steam safe caches & depotcache (user decides)
    if let Some(pf86) = &wenv.program_files_x86 {
        let steam = pf86.join("Steam");
        if steam.is_dir() {
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &steam.join(r"appcache\httpcache"),
                "Steam HTTP Cache",
                RiskTier::Low,
                false,
                Some("Store/community assets — games untouched".to_string()),
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &steam.join("logs"),
                "Steam Logs",
                RiskTier::Low,
                false,
                None,
            );
            scanner.push_dir(
                CleanupTargetKind::AppCache,
                &steam.join("depotcache"),
                "Steam Depot Download Cache",
                RiskTier::Medium,
                true,
                Some("May contain queued/in-progress download chunks — let you decide".to_string()),
            );
        }
    }

    // Roaming Electron apps
    if let Some(roaming) = &wenv.roaming_appdata {
        let electron_apps: &[(&str, &str, &[&str])] = &[
            (
                "riot-client-ux",
                "Riot Client",
                &["riotclientux", "riotclientservices"],
            ),
            ("discord", "Discord", &["discord"]),
            ("discordptb", "Discord PTB", &["discordptb"]),
            ("discordcanary", "Discord Canary", &["discordcanary"]),
            ("Slack", "Slack", &["slack"]),
            (r"Microsoft\Teams", "Microsoft Teams", &["teams"]),
            ("Insomnia", "Insomnia", &["insomnia"]),
            ("Postman", "Postman", &["postman"]),
            ("Notion", "Notion", &["notion"]),
            ("obsidian", "Obsidian", &["obsidian"]),
            ("Figma", "Figma", &["figma"]),
        ];
        for (rel, label, procs) in electron_apps {
            let base = roaming.join(rel);
            if !base.is_dir() {
                continue;
            }
            let running = wenv.is_process_running(procs);
            let note = running.then(|| format!("{label} is running — locked files skipped safely"));
            for sub in [
                "Cache",
                "Code Cache",
                "GPUCache",
                "DawnCache",
                "DawnWebGPUCache",
                "Crashpad",
                "logs",
                r"Service Worker\CacheStorage",
            ] {
                scanner.push_dir(
                    CleanupTargetKind::AppCache,
                    &base.join(sub),
                    format!("{label} {sub}"),
                    RiskTier::Low,
                    false,
                    note.clone(),
                );
            }
        }

        scanner.push_dir(
            CleanupTargetKind::AppCache,
            &roaming.join(r"Zoom\logs"),
            "Zoom Logs",
            RiskTier::Low,
            false,
            None,
        );
        scanner.push_dir(
            CleanupTargetKind::AppCache,
            &roaming.join(r"Zoom\data\cefcache"),
            "Zoom CEF Cache",
            RiskTier::Low,
            false,
            None,
        );
        scanner.push_dir(
            CleanupTargetKind::AppCache,
            &roaming.join(r"Battle.net\Logs"),
            "Battle.net Logs (Roaming)",
            RiskTier::Low,
            false,
            None,
        );
        scanner.push_dir(
            CleanupTargetKind::AppCache,
            &roaming.join(r"Telegram Desktop\tdata\user_data\cache"),
            "Telegram Media Cache",
            RiskTier::Medium,
            true,
            Some("Cached media files — Telegram re-downloads from cloud as needed".to_string()),
        );
    }
}

/// Deep heuristic scan inside LocalAppData & AppData for cache/log/temp/crash folders
/// not already matched by explicit rules. Everything discovered here is strictly marked
/// `user_decides: true` so the user stays in full control.
fn scan_heuristic_root(scanner: &mut Scanner, root: &Path, root_label: &str) {
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        if depth >= HEURISTIC_MAX_DEPTH {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if !meta.is_dir() || meta.is_symlink() {
                continue;
            }
            #[cfg(target_os = "windows")]
            if crate::windows::windows_is_reparse_point(&meta) {
                continue;
            }
            if is_explicitly_excluded_path(&path) {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = name.to_ascii_lowercase();

            // Skip UWP Packages root (handled explicitly where safe) & system/data dirs
            if depth == 0 && matches!(lower.as_str(), "packages" | "programs" | "microsoft") {
                if lower == "microsoft" {
                    // Still allow inspecting 1 level deeper inside Microsoft for vscode-cpptools / etc.
                    stack.push((path, depth + 1));
                }
                continue;
            }
            if matches!(
                lower.as_str(),
                "extensions"
                    | "export_templates"
                    | "steamapps"
                    | "node_modules"
                    | "local storage"
                    | "indexeddb"
                    | "sessions"
                    | "versions"
            ) {
                continue;
            }

            if scanner.already_claimed(&path) {
                continue;
            }

            let is_exact_cache = matches!(
                lower.as_str(),
                "cache"
                    | "caches"
                    | "code cache"
                    | "gpucache"
                    | "dawncache"
                    | "dawnwebgpucache"
                    | "dawngraphitecache"
                    | "grshadercache"
                    | "shadercache"
                    | "shader cache"
                    | "httpcache"
                    | "webcache"
                    | "browsercache"
                    | "media cache"
                    | "cacheddata"
                    | "cachedextensionvsixs"
                    | "crashdumps"
                    | "crashpad"
                    | "crashes"
                    | "cache_data"
                    | "cachestorage"
            ) || lower.starts_with("webcache_");

            let is_fuzzy_cache = !is_exact_cache
                && (lower.contains("cache")
                    || lower.contains("crash")
                    || lower.ends_with("logs")
                    || lower == "log"
                    || lower == "temp"
                    || lower == "tmp"
                    || lower.ends_with("_tmp")
                    || lower.ends_with("-tmp")
                    || lower.ends_with("dumps")
                    || lower.ends_with("-dump"));

            if is_exact_cache || is_fuzzy_cache {
                let bytes = directory_size_bytes(&path);
                let threshold = if is_exact_cache {
                    HEURISTIC_EXACT_MIN_BYTES
                } else {
                    HEURISTIC_FUZZY_MIN_BYTES
                };
                if bytes >= threshold {
                    let rel = path
                        .strip_prefix(root)
                        .map(|r| r.display().to_string())
                        .unwrap_or_else(|_| name.to_string());
                    let note = if is_exact_cache {
                        format!("Auto-detected cache/crash folder in {root_label} — review before clearing")
                    } else {
                        format!("Auto-detected name match in {root_label} — verify it only holds disposable files")
                    };
                    scanner.push_dir(
                        CleanupTargetKind::Review,
                        &path,
                        format!("Review: {rel}"),
                        RiskTier::Medium,
                        true,
                        Some(note),
                    );
                }
                // Don't descend inside a matched candidate directory
                continue;
            }

            stack.push((path, depth + 1));
        }
    }
}

pub fn windows_allowed_parent_roots(
    env: &CleanupScanEnv,
    wenv: &WindowsCleanupEnv,
) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(p) = &wenv.local_appdata {
        roots.push(p.clone());
    }
    if let Some(p) = &wenv.roaming_appdata {
        roots.push(p.clone());
    }
    if let Some(home) = &wenv.user_profile {
        for sub in [".cargo", ".gradle", ".m2", ".nuget", ".cache"] {
            roots.push(home.join(sub));
        }
    }
    roots.push(wenv.temp_dir.clone());
    roots.push(wenv.windows_dir.join("Temp"));
    roots.push(wenv.windows_dir.join(r"SoftwareDistribution\Download"));
    roots.push(wenv.windows_dir.join("Minidump"));
    if let Some(pf86) = &wenv.program_files_x86 {
        roots.push(pf86.join(r"Steam\appcache\httpcache"));
        roots.push(pf86.join(r"Steam\logs"));
        roots.push(pf86.join(r"Steam\depotcache"));
    }
    // Preserve test compatibility (`env.xdg_cache_home/mesa_shader_cache`)
    roots.push(env.xdg_cache_home.join("mesa_shader_cache"));
    roots
}

fn is_allowed_cleanup_dir(target: &Path, env: &CleanupScanEnv, wenv: &WindowsCleanupEnv) -> bool {
    if is_explicitly_excluded_path(target) {
        return false;
    }
    let canon = strip_windows_verbatim_prefix(target);
    let exact_allowed = [
        Some(wenv.temp_dir.clone()),
        Some(wenv.windows_dir.join("Temp")),
        Some(wenv.windows_dir.join(r"SoftwareDistribution\Download")),
        Some(wenv.windows_dir.join("Minidump")),
        wenv.program_files_x86
            .as_ref()
            .map(|p| p.join(r"Steam\appcache\httpcache")),
        wenv.program_files_x86
            .as_ref()
            .map(|p| p.join(r"Steam\logs")),
        wenv.program_files_x86
            .as_ref()
            .map(|p| p.join(r"Steam\depotcache")),
        Some(env.xdg_cache_home.join("mesa_shader_cache")),
    ];
    let tk = norm_key(&canonical_or_clean(&canon));
    if exact_allowed
        .iter()
        .flatten()
        .any(|r| norm_key(&canonical_or_clean(r)) == tk)
    {
        return true;
    }
    // Strictly inside LocalAppData, AppData, or known dot-dirs (never the root itself!)
    let mut strict_parents: Vec<PathBuf> = Vec::new();
    if let Some(p) = &wenv.local_appdata {
        strict_parents.push(p.clone());
    }
    if let Some(p) = &wenv.roaming_appdata {
        strict_parents.push(p.clone());
    }
    if let Some(home) = &wenv.user_profile {
        for sub in [".cargo", ".gradle", ".m2", ".nuget", ".cache"] {
            strict_parents.push(home.join(sub));
        }
    }
    strict_parents.push(wenv.temp_dir.clone());
    strict_parents.iter().any(|r| is_strictly_under(&canon, r))
}

#[cfg(target_os = "windows")]
pub fn remove_dir_best_effort_win(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if meta.file_type().is_symlink() || crate::windows::windows_is_reparse_point(&meta) {
                let _ = std::fs::remove_dir(&path);
            } else {
                let _ = remove_dir_best_effort_win(&path);
            }
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    std::fs::remove_dir(dir)
}

#[cfg(not(target_os = "windows"))]
pub fn remove_dir_best_effort_win(dir: &Path) -> std::io::Result<()> {
    std::fs::remove_dir_all(dir)
}

/// Executes a single Windows cleanup item with full guardrails.
/// Returns `(freed_bytes, remaining_bytes)`.
pub fn execute_windows_cleanup_item(
    item: &CleanupItem,
    env: &CleanupScanEnv,
    wenv: &WindowsCleanupEnv,
) -> Result<(u64, u64)> {
    match item.action_mode {
        CleanupActionMode::EmptyRecycleBin => {
            #[cfg(target_os = "windows")]
            {
                let freed = crate::windows::empty_windows_recycle_bin()?;
                Ok((freed, 0))
            }
            #[cfg(not(target_os = "windows"))]
            {
                Err(StorageError::GuardrailBlocked(
                    "Recycle Bin cleanup is only supported on Windows".to_string(),
                ))
            }
        }
        CleanupActionMode::RemoveMatchingFiles => {
            let filter = item.file_filter.as_deref().ok_or_else(|| {
                StorageError::GuardrailBlocked(
                    "missing file_filter for pattern cleanup".to_string(),
                )
            })?;
            if filter.is_empty()
                || filter == "*"
                || filter == "*.*"
                || filter.contains(['\\', '/', ':'])
                || filter.contains("..")
            {
                return Err(StorageError::GuardrailBlocked(format!(
                    "unsafe cleanup file pattern: {filter}"
                )));
            }
            let item_path = Path::new(&item.path);
            let dir = item_path.parent().ok_or_else(|| {
                StorageError::GuardrailBlocked(format!("invalid pattern path: {}", item.path))
            })?;
            if !dir.is_dir() {
                return Ok((0, 0));
            }
            let canon_dir = strip_windows_verbatim_prefix(&std::fs::canonicalize(dir)?);
            let Some(local) = &wenv.local_appdata else {
                return Err(StorageError::GuardrailBlocked(
                    "LOCALAPPDATA is unavailable".to_string(),
                ));
            };
            if !is_strictly_under(&canon_dir, local) || is_explicitly_excluded_path(&canon_dir) {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing pattern cleanup outside LOCALAPPDATA: {}",
                    canon_dir.display()
                )));
            }
            let (before, _) = matching_files_size_bytes(&canon_dir, filter);
            if let Ok(entries) = std::fs::read_dir(&canon_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let Ok(meta) = std::fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if !meta.is_file() || meta.is_symlink() {
                        continue;
                    }
                    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                        continue;
                    };
                    if is_protected_squirrel_file(name) {
                        continue;
                    }
                    if matches_simple_glob(filter, name) {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            let (after, _) = matching_files_size_bytes(&canon_dir, filter);
            Ok((before.saturating_sub(after), after))
        }
        CleanupActionMode::RemoveFile => {
            let file_path = Path::new(&item.path);
            if !file_path.exists() {
                return Ok((0, 0));
            }
            let canon = strip_windows_verbatim_prefix(&std::fs::canonicalize(file_path)?);
            let Some(local) = &wenv.local_appdata else {
                return Err(StorageError::GuardrailBlocked(
                    "LOCALAPPDATA is unavailable".to_string(),
                ));
            };
            if !is_strictly_under(&canon, local) || is_explicitly_excluded_path(&canon) {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to delete file outside LOCALAPPDATA: {}",
                    canon.display()
                )));
            }
            // Must reside inside a `*-updater` directory (or `*-updater\pending`)
            let in_updater = canon.ancestors().skip(1).take(2).any(|a| {
                a.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().ends_with("-updater"))
            });
            if !in_updater {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to delete non-updater file: {}",
                    canon.display()
                )));
            }
            let meta = std::fs::symlink_metadata(&canon)?;
            if !meta.is_file() || meta.is_symlink() {
                return Ok((0, 0));
            }
            let before = meta.len();
            let after = match std::fs::remove_file(&canon) {
                Ok(()) => 0,
                Err(_) => before,
            };
            Ok((before.saturating_sub(after), after))
        }
        CleanupActionMode::RemoveDir => {
            let dir_path = Path::new(&item.path);
            if !dir_path.exists() {
                return Ok((0, 0));
            }
            let canon = strip_windows_verbatim_prefix(&std::fs::canonicalize(dir_path)?);
            let Some(local) = &wenv.local_appdata else {
                return Err(StorageError::GuardrailBlocked(
                    "LOCALAPPDATA is unavailable".to_string(),
                ));
            };
            if !is_strictly_under(&canon, local) || is_explicitly_excluded_path(&canon) {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to remove directory outside LOCALAPPDATA: {}",
                    canon.display()
                )));
            }
            let Some(dir_name) = canon.file_name().and_then(|n| n.to_str()) else {
                return Err(StorageError::GuardrailBlocked(
                    "invalid dir name".to_string(),
                ));
            };
            let Some((this_ver, _)) = parse_squirrel_app_version(dir_name) else {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to remove non-Squirrel directory: {}",
                    canon.display()
                )));
            };
            let parent = canon.parent().ok_or_else(|| {
                StorageError::GuardrailBlocked("missing Squirrel app parent".to_string())
            })?;
            // Re-verify a strictly newer version containing an .exe exists right now!
            let has_newer_exe = std::fs::read_dir(parent)
                .ok()
                .map(|entries| {
                    entries.flatten().any(|e| {
                        let p = e.path();
                        if !p.is_dir() {
                            return false;
                        }
                        let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
                            return false;
                        };
                        match parse_squirrel_app_version(name) {
                            Some((v, _)) if v > this_ver => dir_contains_exe(&p).is_some(),
                            _ => false,
                        }
                    })
                })
                .unwrap_or(false);
            if !has_newer_exe {
                return Err(StorageError::GuardrailBlocked(format!(
                    "no newer Squirrel app executable found next to {}; aborting",
                    canon.display()
                )));
            }
            let before = directory_size_bytes(&canon);
            let _ = remove_dir_best_effort_win(&canon);
            let after = if canon.exists() {
                directory_size_bytes(&canon)
            } else {
                0
            };
            Ok((before.saturating_sub(after), after))
        }
        CleanupActionMode::ClearDirContents => {
            let dir_path = Path::new(&item.path);
            if !dir_path.exists() {
                return Ok((0, 0));
            }
            let canon = strip_windows_verbatim_prefix(&std::fs::canonicalize(dir_path)?);
            if !is_allowed_cleanup_dir(&canon, env, wenv) {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to clean non-allowlisted cleanup path: {}",
                    canon.display()
                )));
            }
            let before = directory_size_bytes(&canon);
            if let Ok(entries) = std::fs::read_dir(&canon) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let Ok(meta) = std::fs::symlink_metadata(&p) else {
                        continue;
                    };
                    if meta.is_dir() && !meta.is_symlink() {
                        #[cfg(target_os = "windows")]
                        if crate::windows::windows_is_reparse_point(&meta) {
                            let _ = std::fs::remove_dir(&p);
                            continue;
                        }
                        let _ = remove_dir_best_effort_win(&p);
                    } else {
                        let _ = std::fs::remove_file(&p);
                    }
                }
            }
            let after = directory_size_bytes(&canon);
            Ok((before.saturating_sub(after), after))
        }
        CleanupActionMode::ExternalCommand => Err(StorageError::GuardrailBlocked(
            "external command cleanup targets are not supported on Windows".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_squirrel_versions_and_globs() {
        assert_eq!(
            parse_squirrel_app_version("app-13.2.0").unwrap().0,
            vec![13, 2, 0]
        );
        assert_eq!(
            parse_squirrel_app_version("app-12.4.0").unwrap().0,
            vec![12, 4, 0]
        );
        assert!(
            parse_squirrel_app_version("app-13.2.0").unwrap().0
                > parse_squirrel_app_version("app-12.4.0").unwrap().0
        );
        assert!(parse_squirrel_app_version("packages").is_none());

        assert!(matches_simple_glob("thumbcache_*.db", "thumbcache_96.db"));
        assert!(!matches_simple_glob("thumbcache_*.db", "iconcache_96.db"));
        assert!(matches_simple_glob("*.nupkg", "Insomnia-13.2.0-full.nupkg"));
        assert!(!matches_simple_glob("*.nupkg", "RELEASES"));
    }

    #[test]
    fn scans_squirrel_browsers_updaters_and_review_items_safely() {
        let tmp = tempfile::tempdir().unwrap();
        let local = tmp.path().join("Local");
        let roaming = tmp.path().join("Roaming");
        let home = tmp.path().join("Home");
        let temp = local.join("Temp");
        let win = tmp.path().join("Windows");

        // Squirrel app (Insomnia): old + new + RELEASES + .nupkg
        let ins = local.join("insomnia");
        std::fs::create_dir_all(ins.join("app-12.4.0")).unwrap();
        std::fs::write(ins.join("app-12.4.0/old.dll"), vec![1u8; 4096]).unwrap();
        std::fs::create_dir_all(ins.join("app-13.2.0")).unwrap();
        std::fs::write(ins.join("app-13.2.0/Insomnia.exe"), vec![2u8; 1024]).unwrap();
        std::fs::create_dir_all(ins.join("packages")).unwrap();
        std::fs::write(ins.join("packages/RELEASES"), b"keep me").unwrap();
        std::fs::write(ins.join("packages/.betaId"), b"keep id").unwrap();
        std::fs::write(
            ins.join("packages/Insomnia-13.2.0-full.nupkg"),
            vec![3u8; 2048],
        )
        .unwrap();

        // Browser cache + Cookies (Cookies must never be listed)
        let edge_def = local.join(r"Microsoft\Edge\User Data\Default");
        std::fs::create_dir_all(edge_def.join("Cache")).unwrap();
        std::fs::write(edge_def.join("Cache/data_0"), vec![4u8; 1024]).unwrap();
        std::fs::create_dir_all(edge_def.join("Network")).unwrap();
        std::fs::write(edge_def.join("Network/Cookies"), vec![5u8; 512]).unwrap();

        // Excluded non-cache paths
        std::fs::create_dir_all(local.join(r"WinGet\Packages\SomeApp\Cache")).unwrap();
        std::fs::write(
            local.join(r"WinGet\Packages\SomeApp\Cache\x.bin"),
            vec![6u8; 1024],
        )
        .unwrap();

        // Epic dynamic webcache
        std::fs::create_dir_all(local.join(r"EpicGamesLauncher\Saved\webcache_9999")).unwrap();
        std::fs::write(
            local.join(r"EpicGamesLauncher\Saved\webcache_9999\a.bin"),
            vec![7u8; 1024],
        )
        .unwrap();

        // Temp + Explorer thumbcache
        std::fs::create_dir_all(&temp).unwrap();
        std::fs::write(temp.join("a.tmp"), vec![8u8; 512]).unwrap();
        let explorer = local.join(r"Microsoft\Windows\Explorer");
        std::fs::create_dir_all(&explorer).unwrap();
        std::fs::write(explorer.join("thumbcache_256.db"), vec![9u8; 2048]).unwrap();
        std::fs::write(explorer.join("unrelated.dat"), vec![9u8; 2048]).unwrap();

        // NVIDIA GLCache (user decides)
        std::fs::create_dir_all(local.join(r"NVIDIA\GLCache")).unwrap();
        std::fs::write(local.join(r"NVIDIA\GLCache\g.bin"), vec![1u8; 1024]).unwrap();

        // VS Code ipch
        std::fs::create_dir_all(local.join(r"Microsoft\vscode-cpptools\ipch")).unwrap();
        std::fs::write(
            local.join(r"Microsoft\vscode-cpptools\ipch\x.ipch"),
            vec![2u8; 4096],
        )
        .unwrap();

        // Running updater (antigravity-updater) -> must be user_decides
        let ag_upd = local.join("antigravity-updater");
        std::fs::create_dir_all(&ag_upd).unwrap();
        std::fs::write(ag_upd.join("installer.exe"), vec![3u8; 1024]).unwrap();

        // Unknown app cache >= 5 MiB -> Review (user_decides)
        let unknown_cache = local.join(r"MysteryApp\Cache");
        std::fs::create_dir_all(&unknown_cache).unwrap();
        std::fs::write(
            unknown_cache.join("blob.bin"),
            vec![0u8; 5 * 1024 * 1024 + 128],
        )
        .unwrap();

        std::fs::create_dir_all(&roaming).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&win).unwrap();

        let mut running = HashSet::new();
        running.insert("antigravity".to_string());

        let wenv = WindowsCleanupEnv {
            local_appdata: Some(local.clone()),
            roaming_appdata: Some(roaming.clone()),
            user_profile: Some(home.clone()),
            temp_dir: temp.clone(),
            windows_dir: win.clone(),
            program_files_x86: None,
            running_processes: running,
            now: SystemTime::now(),
        };

        let all_targets = vec![
            CleanupTargetKind::Temp,
            CleanupTargetKind::Shaders,
            CleanupTargetKind::RecycleBin,
            CleanupTargetKind::DevCache,
            CleanupTargetKind::Browser,
            CleanupTargetKind::AppCache,
            CleanupTargetKind::Updates,
            CleanupTargetKind::Review,
        ];

        let items = scan_windows_cleanup_with_env(&all_targets, &wenv, 0);

        let has_desc = |needle: &str| items.iter().any(|i| i.description.contains(needle));
        assert!(has_desc("insomnia old version (app-12.4.0)"));
        assert!(has_desc("insomnia Squirrel .nupkg cache"));
        assert!(has_desc("Microsoft Edge Cache"));
        assert!(has_desc("Epic Games Launcher WebCache (webcache_9999)"));
        assert!(has_desc("Explorer Thumbnail Cache"));
        assert!(has_desc("VS Code C++ IntelliSense Cache"));
        assert!(has_desc("NVIDIA OpenGL/Vulkan GLCache"));
        assert!(has_desc("antigravity Updater Installer"));
        assert!(has_desc("Review: MysteryApp"));

        // Never include WinGet\Packages or Cookies
        assert!(!items.iter().any(|i| i.path.contains("WinGet")));
        assert!(!items.iter().any(|i| i.path.contains("Cookies")));

        // GLCache, antigravity updater, and MysteryApp review must be user_decides
        assert!(
            items
                .iter()
                .find(|i| i.description.contains("GLCache"))
                .unwrap()
                .user_decides
        );
        assert!(
            items
                .iter()
                .find(|i| i.description.contains("antigravity Updater"))
                .unwrap()
                .user_decides
        );
        assert!(
            items
                .iter()
                .find(|i| i.description.contains("MysteryApp"))
                .unwrap()
                .user_decides
        );

        // Execute .nupkg cleanup -> RELEASES & .betaId MUST remain
        let scan_env = CleanupScanEnv {
            xdg_cache_home: local.clone(),
            home_dir: home,
            pacman_cache_dir: PathBuf::new(),
        };
        let nupkg_item = items
            .iter()
            .find(|i| i.description.contains(".nupkg"))
            .unwrap();
        let (freed, rem) = execute_windows_cleanup_item(nupkg_item, &scan_env, &wenv).unwrap();
        assert_eq!(freed, 2048);
        assert_eq!(rem, 0);
        assert!(ins.join("packages/RELEASES").exists());
        assert!(ins.join("packages/.betaId").exists());

        // Execute old version removal -> app-12.4.0 gone, app-13.2.0 intact
        let old_ver = items
            .iter()
            .find(|i| i.description.contains("app-12.4.0"))
            .unwrap();
        let (freed_v, rem_v) = execute_windows_cleanup_item(old_ver, &scan_env, &wenv).unwrap();
        assert_eq!(freed_v, 4096);
        assert_eq!(rem_v, 0);
        assert!(!ins.join("app-12.4.0").exists());
        assert!(ins.join("app-13.2.0/Insomnia.exe").exists());

        // Execute thumbcache -> unrelated.dat MUST remain
        let thumb_item = items
            .iter()
            .find(|i| i.description.contains("Thumbnail"))
            .unwrap();
        let (freed_t, rem_t) = execute_windows_cleanup_item(thumb_item, &scan_env, &wenv).unwrap();
        assert_eq!(freed_t, 2048);
        assert_eq!(rem_t, 0);
        assert!(explorer.join("unrelated.dat").exists());
    }
}
