#[cfg(not(target_os = "linux"))]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::collections::{HashMap, HashSet};
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_os = "android", test))]
pub mod android;
#[cfg(any(target_os = "android", test))]
pub mod android_snapshot;
#[cfg(not(target_os = "android"))]
pub mod recent;
#[cfg(target_os = "windows")]
pub mod windows_common;
#[cfg(target_os = "windows")]
pub mod windows_mft;
#[cfg(target_os = "windows")]
pub mod windows_scan;
#[cfg(target_os = "windows")]
pub mod windows_usn;
#[cfg(target_os = "windows")]
pub mod windows_walker;

use std::sync::atomic::AtomicBool;
#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicU8;
use std::time::Instant;

use globset::{Glob, GlobSet, GlobSetBuilder};
#[cfg(not(any(target_os = "windows", target_os = "android")))]
use jwalk::WalkDir;
use serde::{Deserialize, Serialize};

use crate::error::{Result, StorageError};
use crate::mountinfo::statvfs_bytes;

const COMPOUND_TAR_EXTS: &[&str] = &[
    "tar.zst", "tar.gz", "tar.xz", "tar.bz2", "tar.lz4", "tar.lz", "tar.z",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalyzeSort {
    Size,
    Apparent,
    Count,
    Mtime,
    Name,
}

impl AnalyzeSort {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Apparent => "apparent",
            Self::Count => "count",
            Self::Mtime => "mtime",
            Self::Name => "name",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Size => Self::Apparent,
            Self::Apparent => Self::Count,
            Self::Count => Self::Mtime,
            Self::Mtime => Self::Name,
            Self::Name => Self::Size,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryTypeFilter {
    All,
    Files,
    Dirs,
}

impl EntryTypeFilter {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Files => "files",
            Self::Dirs => "dirs",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Files,
            Self::Files => Self::Dirs,
            Self::Dirs => Self::All,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanOptions {
    pub root: PathBuf,
    pub one_file_system: bool,
    pub apparent_size: bool,
    pub excludes: Vec<String>,
    pub follow_symlinks: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            root: PathBuf::from("."),
            one_file_system: true,
            apparent_size: false,
            excludes: Vec::new(),
            follow_symlinks: false,
        }
    }
}

fn default_scan_backend() -> String {
    "walker".to_string()
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanMode {
    /// Windows: NTFS `$MFT` fast-path if volume root & elevated, else fastest parallel walker.
    /// Linux: always standard walker.
    #[default]
    Auto,
    /// Force standard parallel walker.
    Walker,
    /// Windows-only explicit `$MFT` request; falls back to Walker if unavailable.
    Mft,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub allocated_bytes: u64,
    pub apparent_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    pub mtime_epoch: u64,
    pub extension: Option<String>,
    #[serde(default)]
    pub is_hidden: bool,
    #[serde(default)]
    pub is_system: bool,
    #[serde(default)]
    pub children: Vec<FsNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExtensionStat {
    pub extension: String,
    pub total_bytes: u64,
    pub apparent_bytes: u64,
    pub file_count: u64,
    pub percentage: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub allocated_bytes: u64,
    pub apparent_bytes: u64,
    pub percentage: f64,
    pub file_count: u64,
    pub mtime_epoch: u64,
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReport {
    pub root: String,
    pub fs_type: Option<String>,
    pub one_file_system: bool,
    pub total_scanned_bytes: u64,
    pub total_apparent_bytes: u64,
    pub fs_used_bytes: Option<u64>,
    pub fs_total_bytes: Option<u64>,
    pub unaccounted_bytes: Option<u64>,
    pub skipped_count: u64,
    pub skipped_paths: Vec<String>,
    #[serde(default = "default_scan_backend")]
    pub scan_backend: String,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
    pub tree: FsNode,
    pub extensions: Vec<ExtensionStat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeQuery {
    pub sort: AnalyzeSort,
    pub ascending: bool,
    pub entry_type: EntryTypeFilter,
    pub flat: bool,
    pub depth: usize,
    pub top: Option<usize>,
    pub min_size: Option<u64>,
    pub ext_filter: Vec<String>,
    pub apparent_size: bool,
    pub name_filter: Option<String>,
}

impl Default for AnalyzeQuery {
    fn default() -> Self {
        Self {
            sort: AnalyzeSort::Size,
            ascending: false,
            entry_type: EntryTypeFilter::All,
            flat: false,
            depth: 1,
            top: None,
            min_size: None,
            ext_filter: Vec::new(),
            apparent_size: false,
            name_filter: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeListReport {
    pub root: String,
    pub fs_type: Option<String>,
    pub one_file_system: bool,
    pub total_scanned_bytes: u64,
    pub total_apparent_bytes: u64,
    pub fs_used_bytes: Option<u64>,
    pub unaccounted_bytes: Option<u64>,
    pub skipped_count: u64,
    #[serde(default = "default_scan_backend")]
    pub scan_backend: String,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
    pub entries: Vec<AnalyzeEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeExtReport {
    pub root: String,
    pub fs_type: Option<String>,
    pub one_file_system: bool,
    pub total_scanned_bytes: u64,
    pub total_apparent_bytes: u64,
    pub fs_used_bytes: Option<u64>,
    pub unaccounted_bytes: Option<u64>,
    pub skipped_count: u64,
    #[serde(default = "default_scan_backend")]
    pub scan_backend: String,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
    pub extensions: Vec<ExtensionStat>,
}

pub fn extract_extension(file_name: &str) -> Option<String> {
    if file_name.is_empty() || file_name == "." || file_name == ".." {
        return None;
    }
    let trimmed = file_name.strip_prefix('.').unwrap_or(file_name);
    let lower = trimmed.to_ascii_lowercase();
    for compound in COMPOUND_TAR_EXTS {
        let suffix = format!(".{compound}");
        if lower.ends_with(&suffix) && lower.len() > suffix.len() {
            return Some((*compound).to_string());
        }
    }
    let (_, ext) = trimmed.rsplit_once('.')?;
    if ext.is_empty() {
        None
    } else {
        Some(ext.to_ascii_lowercase())
    }
}

fn build_globset(patterns: &[String]) -> Result<Option<GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut builder = GlobSetBuilder::new();
    for pat in patterns {
        let glob = Glob::new(pat).map_err(|e| {
            StorageError::InvalidArgument(format!("invalid exclude glob `{pat}`: {e}"))
        })?;
        builder.add(glob);
    }
    let set = builder.build().map_err(|e| {
        StorageError::InvalidArgument(format!("failed to compile exclude globs: {e}"))
    })?;
    Ok(Some(set))
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn is_excluded(globset: Option<&GlobSet>, rel_path: &Path, file_name: &str) -> bool {
    let Some(gs) = globset else {
        return false;
    };
    gs.is_match(rel_path) || gs.is_match(file_name)
}

#[cfg(target_os = "linux")]
fn mtime_secs(meta: &std::fs::Metadata) -> u64 {
    u64::try_from(meta.mtime()).unwrap_or(0)
}

#[cfg(not(target_os = "linux"))]
fn mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn allocated_file_bytes(_path: &Path, meta: &std::fs::Metadata) -> u64 {
    meta.blocks().saturating_mul(512)
}

#[cfg(target_os = "android")]
fn allocated_file_bytes(_path: &Path, meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks().saturating_mul(512)
}

#[cfg(target_os = "windows")]
fn allocated_file_bytes(path: &Path, meta: &std::fs::Metadata) -> u64 {
    if meta.file_type().is_symlink() || crate::windows::windows_is_reparse_point(meta) {
        return 0;
    }
    crate::windows::windows_allocated_bytes(path, meta.len())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn clean_display_path(path: PathBuf) -> PathBuf {
    path
}

#[cfg(target_os = "windows")]
fn clean_display_path(path: PathBuf) -> PathBuf {
    crate::windows::strip_windows_verbatim_prefix(&path)
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
struct TempNode {
    name: String,
    path: PathBuf,
    is_dir: bool,
    allocated_bytes: u64,
    apparent_bytes: u64,
    file_count: u64,
    dir_count: u64,
    mtime_epoch: u64,
    extension: Option<String>,
    children: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct ScanProgressCounters {
    pub files_seen: AtomicU64,
    pub entries_seen: AtomicU64,
    pub bytes_seen: AtomicU64,
    pub estimated_entries: AtomicU64,
    pub estimated_bytes: AtomicU64,
    pub cancelled: AtomicBool,
    #[cfg(target_os = "windows")]
    backend_code: AtomicU8,
}

impl ScanProgressCounters {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    #[cfg(target_os = "windows")]
    pub fn set_backend_hint(&self, backend: &str) {
        let code = match backend {
            "mft" => 2,
            "usn" => 3,
            "walker" => 1,
            _ => 0,
        };
        self.backend_code.store(code, Ordering::Relaxed);
    }

    #[cfg(target_os = "windows")]
    pub fn backend_hint(&self) -> Option<&'static str> {
        match self.backend_code.load(Ordering::Relaxed) {
            1 => Some("walker"),
            2 => Some("mft"),
            3 => Some("usn"),
            _ => None,
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    pub fn backend_hint(&self) -> Option<&'static str> {
        Some("walker")
    }

    #[cfg(target_os = "android")]
    pub fn backend_hint(&self) -> Option<&'static str> {
        Some("android_posix")
    }
}

#[cfg(target_os = "linux")]
pub fn is_protected_analyzer_path(path: &Path) -> bool {
    let s = path.to_string_lossy();
    matches!(
        s.as_ref(),
        "/" | "/boot"
            | "/efi"
            | "/boot/efi"
            | "/usr"
            | "/etc"
            | "/var"
            | "/lib"
            | "/lib64"
            | "/bin"
            | "/sbin"
            | "/home"
            | "/root"
            | "/proc"
            | "/sys"
            | "/dev"
            | "/run"
    )
}

#[cfg(target_os = "windows")]
pub fn is_protected_analyzer_path(path: &Path) -> bool {
    crate::windows::is_windows_protected_analyzer_path(path)
}

#[cfg(target_os = "android")]
pub fn is_protected_analyzer_path(path: &Path) -> bool {
    crate::platform::android::is_protected_android_path(path)
}

pub fn delete_analyzer_path_checked(target: &Path, extra_protected: &[PathBuf]) -> Result<u64> {
    let symlink_meta = std::fs::symlink_metadata(target)?;
    #[cfg(target_os = "windows")]
    let is_link = symlink_meta.file_type().is_symlink()
        || crate::windows::windows_is_reparse_point(&symlink_meta);
    #[cfg(not(target_os = "windows"))]
    let is_link = symlink_meta.file_type().is_symlink();

    if is_link {
        if is_protected_analyzer_path(target) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to delete protected system path `{}`",
                target.display()
            )));
        }
        if symlink_meta.is_dir() {
            std::fs::remove_dir(target)?;
        } else {
            std::fs::remove_file(target)?;
        }
        return Ok(symlink_meta.len());
    }

    let canonical = clean_display_path(std::fs::canonicalize(target)?);
    if is_protected_analyzer_path(&canonical)
        || extra_protected.iter().any(|p| {
            std::fs::canonicalize(p)
                .map(clean_display_path)
                .ok()
                .as_ref()
                == Some(&canonical)
                || p == &canonical
        })
    {
        return Err(StorageError::GuardrailBlocked(format!(
            "refusing to delete protected path `{}`",
            canonical.display()
        )));
    }

    let canon_str = canonical.to_string_lossy();
    if let Ok(mounts) = crate::mountinfo::read_proc_mountinfo() {
        if mounts.iter().any(|m| {
            #[cfg(target_os = "windows")]
            {
                m.mount_point.eq_ignore_ascii_case(canon_str.as_ref())
            }
            #[cfg(not(target_os = "windows"))]
            {
                m.mount_point == canon_str.as_ref()
            }
        }) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to delete active mount point `{}`",
                canonical.display()
            )));
        }
    }

    if symlink_meta.is_dir() {
        let reclaimed = crate::cleanup::directory_size_bytes(&canonical);
        std::fs::remove_dir_all(&canonical)?;
        Ok(reclaimed)
    } else {
        let reclaimed = allocated_file_bytes(&canonical, &symlink_meta).max(symlink_meta.len());
        std::fs::remove_file(&canonical)?;
        Ok(reclaimed)
    }
}

pub fn scan_path(opts: &ScanOptions) -> Result<ScanReport> {
    scan_path_with_mode(opts, ScanMode::Auto, None)
}

pub fn scan_path_with_progress(
    opts: &ScanOptions,
    progress: Option<&ScanProgressCounters>,
) -> Result<ScanReport> {
    scan_path_with_mode(opts, ScanMode::Auto, progress)
}

pub fn scan_path_with_mode(
    opts: &ScanOptions,
    mode: ScanMode,
    progress: Option<&ScanProgressCounters>,
) -> Result<ScanReport> {
    let scan_started = Instant::now();
    #[cfg(not(target_os = "windows"))]
    let _ = mode;
    let canonical_root = clean_display_path(std::fs::canonicalize(&opts.root).map_err(|e| {
        StorageError::InvalidArgument(format!(
            "cannot resolve scan path `{}`: {e}",
            opts.root.display()
        ))
    })?);

    let root_meta = std::fs::symlink_metadata(&canonical_root)?;
    #[cfg(target_os = "linux")]
    let root_dev = root_meta.dev();
    let globset = build_globset(&opts.excludes)?;

    let root_str = canonical_root.to_string_lossy().into_owned();
    let mounts = crate::mountinfo::read_proc_mountinfo().unwrap_or_default();
    let matched_mount = mounts
        .iter()
        .filter(|m| {
            #[cfg(target_os = "windows")]
            {
                let rl = root_str.to_ascii_lowercase();
                let ml = m.mount_point.to_ascii_lowercase();
                rl == ml || rl.starts_with(&ml)
            }
            #[cfg(any(target_os = "linux", target_os = "android"))]
            {
                root_str == m.mount_point
                    || (m.mount_point == "/" && root_str.starts_with('/'))
                    || root_str.starts_with(&format!("{}/", m.mount_point.trim_end_matches('/')))
            }
            #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "android")))]
            {
                let _ = (&root_str, m);
                false
            }
        })
        .max_by_key(|m| m.mount_point.len());
    let fs_type = matched_mount.map(|m| m.fs_type.clone());
    let is_mount_root = matched_mount.is_some_and(|m| {
        #[cfg(target_os = "windows")]
        {
            m.mount_point.eq_ignore_ascii_case(&root_str)
        }
        #[cfg(not(target_os = "windows"))]
        {
            m.mount_point == root_str
        }
    });

    if let Some(p) = progress {
        let should_seed_from_mount = is_mount_root
            || matched_mount.is_some_and(|m| {
                canonical_root.parent().and_then(|par| par.to_str()) == Some(m.mount_point.as_str())
            });
        if should_seed_from_mount {
            if let Ok(st) = statvfs_bytes(&canonical_root) {
                let inode_reliable = st.total_inodes > 0
                    && matches!(
                        fs_type.as_deref(),
                        Some("ext4" | "ext3" | "ext2" | "xfs" | "f2fs")
                    );
                if inode_reliable
                    && st.used_inodes > 0
                    && p.estimated_entries.load(Ordering::Relaxed) == 0
                {
                    p.estimated_entries.store(st.used_inodes, Ordering::Relaxed);
                }
                if st.used_bytes > 0 && p.estimated_bytes.load(Ordering::Relaxed) == 0 {
                    p.estimated_bytes.store(st.used_bytes, Ordering::Relaxed);
                }
            }
        }
    }

    if !root_meta.is_dir() {
        let alloc = allocated_file_bytes(&canonical_root, &root_meta);
        let apparent = if root_meta.file_type().is_symlink() {
            0
        } else {
            root_meta.len()
        };
        let name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root_str.clone());
        let ext = extract_extension(&name);
        let node = FsNode {
            name,
            path: root_str.clone(),
            is_dir: false,
            allocated_bytes: alloc,
            apparent_bytes: apparent,
            file_count: 1,
            dir_count: 0,
            mtime_epoch: mtime_secs(&root_meta),
            extension: ext.clone(),
            is_hidden: false,
            is_system: false,
            children: Vec::new(),
        };
        let ext_stats = vec![ExtensionStat {
            extension: ext
                .map(|e| format!(".{e}"))
                .unwrap_or_else(|| "<no-ext>".to_string()),
            total_bytes: alloc,
            apparent_bytes: apparent,
            file_count: 1,
            percentage: 100.0,
        }];
        return Ok(ScanReport {
            root: root_str,
            fs_type,
            one_file_system: opts.one_file_system,
            total_scanned_bytes: alloc,
            total_apparent_bytes: apparent,
            fs_used_bytes: None,
            fs_total_bytes: None,
            unaccounted_bytes: None,
            skipped_count: 0,
            skipped_paths: Vec::new(),
            scan_backend: default_scan_backend(),
            fallback_reason: None,
            elapsed_ms: scan_started.elapsed().as_millis() as u64,
            tree: node,
            extensions: ext_stats,
        });
    }

    #[cfg(target_os = "windows")]
    {
        let root_name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| root_str.clone());
        let outcome = windows_scan::run_windows_scan(
            &canonical_root,
            &root_name,
            mtime_secs(&root_meta),
            globset,
            opts.apparent_size,
            mode,
            progress,
        )?;
        let (fs_used_bytes, fs_total_bytes, unaccounted_bytes) = if is_mount_root {
            match statvfs_bytes(&canonical_root) {
                Ok(st) => {
                    let unacc = st.used_bytes.saturating_sub(outcome.tree.allocated_bytes);
                    (Some(st.used_bytes), Some(st.total_bytes), Some(unacc))
                }
                Err(_) => (None, None, None),
            }
        } else {
            (None, None, None)
        };
        Ok(ScanReport {
            root: root_str,
            fs_type,
            one_file_system: opts.one_file_system,
            total_scanned_bytes: outcome.tree.allocated_bytes,
            total_apparent_bytes: outcome.tree.apparent_bytes,
            fs_used_bytes,
            fs_total_bytes,
            unaccounted_bytes,
            skipped_count: outcome.skipped_count,
            skipped_paths: outcome.skipped_paths,
            scan_backend: outcome.scan_backend,
            fallback_reason: outcome.fallback_reason,
            elapsed_ms: outcome.elapsed_ms,
            tree: outcome.tree,
            extensions: outcome.extensions,
        })
    }

    #[cfg(target_os = "android")]
    {
        let root_name = canonical_root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| root_str.clone());
        let outcome = android::run_android_scan(
            &canonical_root,
            &root_name,
            mtime_secs(&root_meta),
            globset,
            opts.apparent_size,
            progress,
        )?;
        let (fs_used_bytes, fs_total_bytes, unaccounted_bytes) = if is_mount_root {
            match statvfs_bytes(&canonical_root) {
                Ok(st) => {
                    let unacc = st.used_bytes.saturating_sub(outcome.tree.allocated_bytes);
                    (Some(st.used_bytes), Some(st.total_bytes), Some(unacc))
                }
                Err(_) => (None, None, None),
            }
        } else {
            (None, None, None)
        };
        Ok(ScanReport {
            root: root_str,
            fs_type,
            one_file_system: opts.one_file_system,
            total_scanned_bytes: outcome.tree.allocated_bytes,
            total_apparent_bytes: outcome.tree.apparent_bytes,
            fs_used_bytes,
            fs_total_bytes,
            unaccounted_bytes,
            skipped_count: outcome.skipped_count,
            skipped_paths: outcome.skipped_paths,
            scan_backend: outcome.scan_backend,
            fallback_reason: outcome.fallback_reason,
            elapsed_ms: outcome.elapsed_ms,
            tree: outcome.tree,
            extensions: outcome.extensions,
        })
    }

    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        let mut arena = vec![TempNode {
            name: canonical_root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| root_str.clone()),
            path: canonical_root.clone(),
            is_dir: true,
            allocated_bytes: 0,
            apparent_bytes: 0,
            file_count: 0,
            dir_count: 0,
            mtime_epoch: mtime_secs(&root_meta),
            extension: None,
            children: Vec::new(),
        }];
        let mut path_to_idx: HashMap<PathBuf, usize> = HashMap::new();
        path_to_idx.insert(canonical_root.clone(), 0);

        #[cfg(target_os = "linux")]
        let mut seen_inodes: HashSet<(u64, u64)> = HashSet::new();
        let mut skipped_count: u64 = 0;
        let mut skipped_paths: Vec<String> = Vec::new();

        let root_for_walk = canonical_root.clone();
        let glob_for_walk = globset.clone();
        let one_fs = opts.one_file_system;

        let walker = WalkDir::new(&canonical_root)
            .follow_links(false)
            .skip_hidden(false)
            .sort(true)
            .process_read_dir(move |_depth, _dir_path, _state, children| {
                children.retain(|entry_res| {
                    let Ok(entry) = entry_res else {
                        return true;
                    };
                    let full_path = entry.path();
                    let rel = full_path.strip_prefix(&root_for_walk).unwrap_or(&full_path);
                    let name = entry.file_name().to_string_lossy();
                    if is_excluded(glob_for_walk.as_ref(), rel, &name) {
                        return false;
                    }
                    if entry.file_type().is_dir() {
                        if let Ok(meta) = std::fs::symlink_metadata(&full_path) {
                            #[cfg(target_os = "windows")]
                            if crate::windows::windows_is_reparse_point(&meta) {
                                return false;
                            }
                            if one_fs {
                                #[cfg(target_os = "linux")]
                                if meta.dev() != root_dev {
                                    return false;
                                }
                                #[cfg(target_os = "windows")]
                                if !crate::windows::windows_same_volume(&root_for_walk, &full_path)
                                {
                                    return false;
                                }
                            }
                        }
                    }
                    true
                });
            });

        for entry_res in walker {
            let entry = match entry_res {
                Ok(e) => e,
                Err(err) => {
                    skipped_count += 1;
                    if skipped_paths.len() < 50 {
                        if let Some(p) = err.path() {
                            skipped_paths.push(p.display().to_string());
                        } else {
                            skipped_paths.push(err.to_string());
                        }
                    }
                    continue;
                }
            };

            if entry.depth() == 0 {
                continue;
            }

            let entry_path = entry.path();
            let meta = match std::fs::symlink_metadata(&entry_path) {
                Ok(m) => m,
                Err(_) => {
                    skipped_count += 1;
                    if skipped_paths.len() < 50 {
                        skipped_paths.push(entry_path.display().to_string());
                    }
                    continue;
                }
            };

            if opts.one_file_system {
                #[cfg(target_os = "linux")]
                if meta.dev() != root_dev {
                    continue;
                }
                #[cfg(target_os = "windows")]
                if !crate::windows::windows_same_volume(&canonical_root, &entry_path) {
                    continue;
                }
            }

            let Some(parent_path) = entry_path.parent() else {
                continue;
            };
            let Some(&parent_idx) = path_to_idx.get(parent_path) else {
                continue;
            };

            let name = entry.file_name().to_string_lossy().into_owned();
            let is_dir = meta.file_type().is_dir();

            let (alloc, apparent, file_count, ext) = if is_dir {
                if let Some(p) = progress {
                    p.entries_seen.fetch_add(1, Ordering::Relaxed);
                }
                (0, 0, 0, None)
            } else {
                #[cfg(target_os = "linux")]
                let is_dup = meta.nlink() > 1 && !seen_inodes.insert((meta.dev(), meta.ino()));
                #[cfg(not(target_os = "linux"))]
                let is_dup = false;
                if is_dup {
                    (0, 0, 0, None)
                } else {
                    let a = allocated_file_bytes(&entry_path, &meta);
                    let app = if meta.file_type().is_symlink() {
                        0
                    } else {
                        meta.len()
                    };
                    let (fc, e) = if meta.file_type().is_file() {
                        (1, extract_extension(&name))
                    } else {
                        (0, None)
                    };
                    if let Some(p) = progress {
                        p.files_seen.fetch_add(fc, Ordering::Relaxed);
                        p.entries_seen.fetch_add(1, Ordering::Relaxed);
                        p.bytes_seen.fetch_add(a, Ordering::Relaxed);
                    }
                    (a, app, fc, e)
                }
            };

            let node_idx = arena.len();
            arena.push(TempNode {
                name,
                path: entry_path.clone(),
                is_dir,
                allocated_bytes: alloc,
                apparent_bytes: apparent,
                file_count,
                dir_count: 0,
                mtime_epoch: mtime_secs(&meta),
                extension: ext,
                children: Vec::new(),
            });
            arena[parent_idx].children.push(node_idx);
            if is_dir {
                path_to_idx.insert(entry_path, node_idx);
            }
        }

        let root_node = finalize_tree(&arena, 0);
        let extensions = compute_extensions(
            &root_node,
            opts.apparent_size,
            AnalyzeSort::Size,
            false,
            None,
        );

        let (fs_used_bytes, fs_total_bytes, unaccounted_bytes) = if is_mount_root {
            match statvfs_bytes(&canonical_root) {
                Ok(st) => {
                    let unacc = st.used_bytes.saturating_sub(root_node.allocated_bytes);
                    (Some(st.used_bytes), Some(st.total_bytes), Some(unacc))
                }
                Err(_) => (None, None, None),
            }
        } else {
            (None, None, None)
        };

        Ok(ScanReport {
            root: root_str,
            fs_type,
            one_file_system: opts.one_file_system,
            total_scanned_bytes: root_node.allocated_bytes,
            total_apparent_bytes: root_node.apparent_bytes,
            fs_used_bytes,
            fs_total_bytes,
            unaccounted_bytes,
            skipped_count,
            skipped_paths,
            scan_backend: default_scan_backend(),
            fallback_reason: None,
            elapsed_ms: scan_started.elapsed().as_millis() as u64,
            tree: root_node,
            extensions,
        })
    }
}

#[cfg(not(any(target_os = "windows", target_os = "android")))]
fn finalize_tree(arena: &[TempNode], root_idx: usize) -> FsNode {
    // Iterative post-order construction so deep trees never overflow the call stack.
    let mut built: Vec<Option<FsNode>> = vec![None; arena.len()];
    let mut stack: Vec<(usize, bool)> = vec![(root_idx, false)];

    while let Some((idx, visited)) = stack.pop() {
        let t = &arena[idx];
        if visited || t.children.is_empty() {
            let mut children = Vec::with_capacity(t.children.len());
            let mut alloc = t.allocated_bytes;
            let mut apparent = t.apparent_bytes;
            let mut files = t.file_count;
            let mut dirs = t.dir_count;
            let mut mtime = t.mtime_epoch;

            for &child_idx in &t.children {
                if let Some(child) = built[child_idx].take() {
                    alloc = alloc.saturating_add(child.allocated_bytes);
                    apparent = apparent.saturating_add(child.apparent_bytes);
                    files = files.saturating_add(child.file_count);
                    dirs = dirs.saturating_add(child.dir_count);
                    if child.is_dir {
                        dirs = dirs.saturating_add(1);
                    }
                    mtime = mtime.max(child.mtime_epoch);
                    children.push(child);
                }
            }

            built[idx] = Some(FsNode {
                name: t.name.clone(),
                path: t.path.to_string_lossy().into_owned(),
                is_dir: t.is_dir,
                allocated_bytes: alloc,
                apparent_bytes: apparent,
                file_count: files,
                dir_count: dirs,
                mtime_epoch: mtime,
                extension: t.extension.clone(),
                is_hidden: false,
                is_system: false,
                children,
            });
        } else {
            stack.push((idx, true));
            for &child_idx in t.children.iter().rev() {
                stack.push((child_idx, false));
            }
        }
    }

    built[root_idx].take().unwrap_or(FsNode {
        name: String::new(),
        path: String::new(),
        is_dir: true,
        allocated_bytes: 0,
        apparent_bytes: 0,
        file_count: 0,
        dir_count: 0,
        mtime_epoch: 0,
        extension: None,
        is_hidden: false,
        is_system: false,
        children: Vec::new(),
    })
}

pub fn node_primary_size(node: &FsNode, apparent_size: bool) -> u64 {
    if apparent_size {
        node.apparent_bytes
    } else {
        node.allocated_bytes
    }
}

pub fn matches_ext_filter(ext: Option<&str>, filters: &[String]) -> bool {
    if filters.is_empty() {
        return true;
    }
    let normalized_filters: Vec<String> = filters
        .iter()
        .map(|f| f.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|f| !f.is_empty())
        .collect();
    if normalized_filters.is_empty() {
        return true;
    }
    match ext {
        None => normalized_filters
            .iter()
            .any(|f| f == "<no-ext>" || f == "none"),
        Some(e) => {
            let el = e.to_ascii_lowercase();
            normalized_filters
                .iter()
                .any(|f| el == *f || el.ends_with(&format!(".{f}")))
        }
    }
}

pub fn query_entries(node: &FsNode, query: &AnalyzeQuery) -> Vec<AnalyzeEntry> {
    let parent_total = node_primary_size(node, query.apparent_size);
    let mut collected: Vec<&FsNode> = Vec::new();

    if query.flat || !query.ext_filter.is_empty() {
        collect_flat_nodes(node, 0, &mut collected);
    } else {
        collect_depth_nodes(node, 0, query.depth.max(1), &mut collected);
    }

    let name_needle = query
        .name_filter
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut entries: Vec<AnalyzeEntry> = collected
        .into_iter()
        .filter(|n| match query.entry_type {
            EntryTypeFilter::All => {
                if !query.ext_filter.is_empty() {
                    !n.is_dir
                } else {
                    true
                }
            }
            EntryTypeFilter::Files => !n.is_dir,
            EntryTypeFilter::Dirs => n.is_dir,
        })
        .filter(|n| {
            if query.ext_filter.is_empty() {
                true
            } else {
                !n.is_dir && matches_ext_filter(n.extension.as_deref(), &query.ext_filter)
            }
        })
        .filter(|n| {
            let sz = node_primary_size(n, query.apparent_size);
            query.min_size.map_or(true, |min| sz >= min)
        })
        .filter(|n| {
            name_needle.as_ref().map_or(true, |needle| {
                n.name.to_ascii_lowercase().contains(needle)
                    || n.extension
                        .as_deref()
                        .is_some_and(|e| e.to_ascii_lowercase().contains(needle))
            })
        })
        .map(|n| {
            let size_bytes = node_primary_size(n, query.apparent_size);
            let pct = if parent_total > 0 {
                (size_bytes as f64 / parent_total as f64) * 100.0
            } else {
                0.0
            };
            AnalyzeEntry {
                name: n.name.clone(),
                path: n.path.clone(),
                is_dir: n.is_dir,
                size_bytes,
                allocated_bytes: n.allocated_bytes,
                apparent_bytes: n.apparent_bytes,
                percentage: pct,
                file_count: n.file_count,
                mtime_epoch: n.mtime_epoch,
                extension: n.extension.clone(),
            }
        })
        .collect();

    entries.sort_by(|a, b| {
        let ord = match query.sort {
            AnalyzeSort::Size => a.size_bytes.cmp(&b.size_bytes),
            AnalyzeSort::Apparent => a.apparent_bytes.cmp(&b.apparent_bytes),
            AnalyzeSort::Count => a.file_count.cmp(&b.file_count),
            AnalyzeSort::Mtime => a.mtime_epoch.cmp(&b.mtime_epoch),
            AnalyzeSort::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
        };
        let directed = if query.ascending { ord } else { ord.reverse() };
        directed.then_with(|| a.name.cmp(&b.name))
    });

    if let Some(limit) = query.top {
        entries.truncate(limit);
    }

    entries
}

fn collect_depth_nodes<'a>(
    node: &'a FsNode,
    current_depth: usize,
    max_depth: usize,
    out: &mut Vec<&'a FsNode>,
) {
    if current_depth >= max_depth {
        return;
    }
    for child in &node.children {
        out.push(child);
        if child.is_dir && current_depth + 1 < max_depth {
            collect_depth_nodes(child, current_depth + 1, max_depth, out);
        }
    }
}

fn collect_flat_nodes<'a>(node: &'a FsNode, depth: usize, out: &mut Vec<&'a FsNode>) {
    if depth > 0 {
        out.push(node);
    }
    for child in &node.children {
        collect_flat_nodes(child, depth + 1, out);
    }
}

pub fn compute_extensions(
    node: &FsNode,
    apparent_size: bool,
    sort: AnalyzeSort,
    ascending: bool,
    top: Option<usize>,
) -> Vec<ExtensionStat> {
    let mut map: HashMap<String, (u64, u64, u64)> = HashMap::new();
    let mut stack = vec![node];
    while let Some(cur) = stack.pop() {
        if !cur.is_dir {
            if cur.file_count > 0 {
                let key = cur
                    .extension
                    .as_ref()
                    .map(|e| format!(".{e}"))
                    .unwrap_or_else(|| "<no-ext>".to_string());
                let entry = map.entry(key).or_insert((0, 0, 0));
                entry.0 = entry.0.saturating_add(cur.allocated_bytes);
                entry.1 = entry.1.saturating_add(cur.apparent_bytes);
                entry.2 = entry.2.saturating_add(cur.file_count);
            }
        } else {
            for child in &cur.children {
                stack.push(child);
            }
        }
    }

    let denom = node_primary_size(node, apparent_size);
    let mut stats: Vec<ExtensionStat> = map
        .into_iter()
        .map(|(extension, (alloc, app, count))| {
            let num = if apparent_size { app } else { alloc };
            let pct = if denom > 0 {
                (num as f64 / denom as f64) * 100.0
            } else {
                0.0
            };
            ExtensionStat {
                extension,
                total_bytes: alloc,
                apparent_bytes: app,
                file_count: count,
                percentage: pct,
            }
        })
        .collect();

    stats.sort_by(|a, b| {
        let ord = match sort {
            AnalyzeSort::Size => {
                let lhs = if apparent_size {
                    a.apparent_bytes
                } else {
                    a.total_bytes
                };
                let rhs = if apparent_size {
                    b.apparent_bytes
                } else {
                    b.total_bytes
                };
                lhs.cmp(&rhs)
            }
            AnalyzeSort::Apparent => a.apparent_bytes.cmp(&b.apparent_bytes),
            AnalyzeSort::Count => a.file_count.cmp(&b.file_count),
            AnalyzeSort::Mtime | AnalyzeSort::Name => a.extension.cmp(&b.extension),
        };
        let directed = if ascending { ord } else { ord.reverse() };
        directed.then_with(|| a.extension.cmp(&b.extension))
    });

    if let Some(limit) = top {
        stats.truncate(limit);
    }
    stats
}

pub fn find_node_by_path<'a>(node: &'a FsNode, target_path: &str) -> Option<&'a FsNode> {
    if node.path == target_path {
        return Some(node);
    }
    for child in &node.children {
        if target_path == child.path
            || target_path.starts_with(&format!("{}/", child.path.trim_end_matches('/')))
        {
            if let Some(found) = find_node_by_path(child, target_path) {
                return Some(found);
            }
        }
    }
    None
}

pub fn render_usage_bar(percentage: f64, width: usize) -> String {
    let clamped = percentage.clamp(0.0, 100.0);
    let filled = ((clamped / 100.0) * width as f64).round() as usize;
    let filled = filled.min(width);
    let empty = width.saturating_sub(filled);
    format!("[{}{}]", "█".repeat(filled), "░".repeat(empty))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn hardlinks_are_counted_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("a");
        let dir_b = tmp.path().join("b");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let file_a = dir_a.join("blob.bin");
        let file_b = dir_b.join("blob_link.bin");
        std::fs::write(&file_a, vec![42u8; 64 * 1024]).unwrap();
        std::fs::hard_link(&file_a, &file_b).unwrap();

        let report = scan_path(&ScanOptions {
            root: tmp.path().to_path_buf(),
            one_file_system: true,
            apparent_size: false,
            excludes: Vec::new(),
            follow_symlinks: false,
        })
        .unwrap();

        assert_eq!(report.total_apparent_bytes, 64 * 1024);
        assert_eq!(report.tree.file_count, 1);
    }

    #[cfg(unix)]
    #[test]
    fn circular_symlinks_do_not_loop_and_are_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("data.txt"), b"hello").unwrap();
        std::os::unix::fs::symlink(tmp.path(), sub.join("loop_to_root")).unwrap();

        let report = scan_path(&ScanOptions {
            root: tmp.path().to_path_buf(),
            one_file_system: true,
            apparent_size: false,
            excludes: Vec::new(),
            follow_symlinks: false,
        })
        .unwrap();

        assert_eq!(report.tree.file_count, 1);
        assert_eq!(report.total_apparent_bytes, 5);
    }

    #[test]
    fn sorts_files_and_folders_and_handles_extensions() {
        let tmp = tempfile::tempdir().unwrap();
        let d_small = tmp.path().join("small_dir");
        let d_big = tmp.path().join("big_dir");
        std::fs::create_dir_all(&d_small).unwrap();
        std::fs::create_dir_all(&d_big).unwrap();

        std::fs::write(d_small.join("README"), vec![1u8; 100]).unwrap();
        std::fs::write(d_small.join("notes.v1.txt"), vec![2u8; 300]).unwrap();
        std::fs::write(d_big.join("pkg.tar.zst"), vec![3u8; 20_000]).unwrap();
        std::fs::write(d_big.join("other.zst"), vec![4u8; 12_000]).unwrap();
        std::fs::write(tmp.path().join("rootfile.iso"), vec![5u8; 16_000]).unwrap();

        let report = scan_path(&ScanOptions {
            root: tmp.path().to_path_buf(),
            one_file_system: true,
            apparent_size: true,
            excludes: Vec::new(),
            follow_symlinks: false,
        })
        .unwrap();

        // Immediate entries sorted by apparent size desc
        let by_apparent = query_entries(
            &report.tree,
            &AnalyzeQuery {
                sort: AnalyzeSort::Apparent,
                ascending: false,
                apparent_size: true,
                ..Default::default()
            },
        );
        assert_eq!(by_apparent.len(), 3);
        assert_eq!(by_apparent[0].name, "big_dir");
        assert_eq!(by_apparent[1].name, "rootfile.iso");
        assert_eq!(by_apparent[2].name, "small_dir");

        // Sort by count desc
        let by_count = query_entries(
            &report.tree,
            &AnalyzeQuery {
                sort: AnalyzeSort::Count,
                ascending: false,
                ..Default::default()
            },
        );
        assert_eq!(by_count[0].file_count, 2);

        // Sort by name asc
        let by_name = query_entries(
            &report.tree,
            &AnalyzeQuery {
                sort: AnalyzeSort::Name,
                ascending: true,
                ..Default::default()
            },
        );
        assert_eq!(by_name[0].name, "big_dir");
        assert_eq!(by_name[2].name, "small_dir");

        // Flat top files
        let top_files = query_entries(
            &report.tree,
            &AnalyzeQuery {
                sort: AnalyzeSort::Apparent,
                entry_type: EntryTypeFilter::Files,
                flat: true,
                top: Some(2),
                apparent_size: true,
                ..Default::default()
            },
        );
        assert_eq!(top_files.len(), 2);
        assert_eq!(top_files[0].name, "pkg.tar.zst");
        assert_eq!(top_files[1].name, "rootfile.iso");

        // Extension aggregation: .tar.zst vs .zst vs .txt vs <no-ext>
        let exts = compute_extensions(&report.tree, true, AnalyzeSort::Apparent, false, None);
        assert!(exts
            .iter()
            .any(|e| e.extension == ".tar.zst" && e.apparent_bytes == 20_000));
        assert!(exts
            .iter()
            .any(|e| e.extension == ".zst" && e.apparent_bytes == 12_000));
        assert!(exts
            .iter()
            .any(|e| e.extension == ".txt" && e.apparent_bytes == 300));
        assert!(exts
            .iter()
            .any(|e| e.extension == "<no-ext>" && e.apparent_bytes == 100));
    }

    #[test]
    fn excludes_globs_properly() {
        let tmp = tempfile::tempdir().unwrap();
        let nm = tmp.path().join("node_modules");
        std::fs::create_dir_all(&nm).unwrap();
        std::fs::write(nm.join("huge.js"), vec![9u8; 50_000]).unwrap();
        std::fs::write(tmp.path().join("main.rs"), b"fn main() {}").unwrap();

        let report = scan_path(&ScanOptions {
            root: tmp.path().to_path_buf(),
            one_file_system: true,
            apparent_size: true,
            excludes: vec!["node_modules".to_string()],
            follow_symlinks: false,
        })
        .unwrap();

        assert_eq!(report.tree.file_count, 1);
        assert_eq!(report.total_apparent_bytes, 12);
    }

    #[test]
    fn delete_analyzer_path_checked_works_and_blocks_protected() {
        let tmp = tempfile::tempdir().unwrap();
        let target_dir = tmp.path().join("TrashClone");
        std::fs::create_dir_all(&target_dir).unwrap();
        std::fs::write(target_dir.join("dump.bin"), vec![1u8; 4096]).unwrap();

        assert!(delete_analyzer_path_checked(Path::new("/"), &[]).is_err());
        assert!(delete_analyzer_path_checked(tmp.path(), &[tmp.path().to_path_buf()]).is_err());

        let reclaimed = delete_analyzer_path_checked(&target_dir, &[]).unwrap();
        assert!(reclaimed >= 4096);
        assert!(!target_dir.exists());
    }
}
