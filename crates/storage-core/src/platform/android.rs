use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
use crate::error::{Result, StorageError};
#[cfg(target_os = "android")]
use crate::model::{CleanupActionMode, CleanupItem, CleanupTargetKind, MountInfo, RiskTier};
#[cfg(target_os = "android")]
use crate::mountinfo::StatVfsBytes;

pub const PRIMARY_STORAGE_ROOT: &str = "/storage/emulated/0";
pub const SECONDARY_ROOT_ALIAS: &str = "/sdcard";

/// Paths hard-skipped before calling `read_dir` on Android (non-root v1).
pub const RESTRICTED_PATHS: &[&str] = &[
    "/storage/emulated/0/Android/data",
    "/storage/emulated/0/Android/obb",
    "/sdcard/Android/data",
    "/sdcard/Android/obb",
    "/data",
    "/proc",
    "/sys",
    "/system",
    "/vendor",
];

/// Standard public top-level directories that must never be removed as "empty folders"
/// or deleted wholesale via the Analyzer guardrail.
pub const PROTECTED_TOP_LEVEL_DIRS: &[&str] = &[
    "Alarms",
    "Android",
    "Audiobooks",
    "DCIM",
    "Documents",
    "Download",
    "Movies",
    "Music",
    "Notifications",
    "Pictures",
    "Podcasts",
    "Recordings",
    "Ringtones",
];

pub fn normalize_posix_path_str(raw: &str) -> String {
    if raw == "/" {
        return "/".to_string();
    }
    let mut s = raw.trim().to_string();
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

/// Returns `true` when `path` is equal to or nested beneath any Android restricted path.
pub fn is_restricted_android_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = normalize_posix_path_str(&raw);
    RESTRICTED_PATHS.iter().any(|restricted| {
        if norm == *restricted {
            return true;
        }
        norm.strip_prefix(restricted)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Returns `true` for exact restricted roots (used to keep placeholder badge entries visible
/// without recursing into them).
pub fn is_exact_restricted_root(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = normalize_posix_path_str(&raw);
    RESTRICTED_PATHS.contains(&norm.as_str())
}

/// Returns `true` when deleting `path` should be blocked by safety guardrails on Android.
pub fn is_protected_android_path(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let norm = normalize_posix_path_str(&raw);
    if matches!(
        norm.as_str(),
        "/" | "/storage"
            | "/storage/emulated"
            | "/storage/emulated/0"
            | "/storage/emulated/0/Android"
            | "/sdcard"
            | "/sdcard/Android"
    ) {
        return true;
    }
    is_restricted_android_path(path)
}

#[cfg(target_os = "android")]
pub fn statvfs_bytes_android(path: &Path) -> Result<StatVfsBytes> {
    let st = rustix::fs::statvfs(path)
        .map_err(|e| StorageError::Io(std::io::Error::from_raw_os_error(e.raw_os_error())))?;
    let block_size = if st.f_frsize > 0 {
        st.f_frsize
    } else {
        st.f_bsize
    };
    let total_bytes = st.f_blocks.saturating_mul(block_size);
    let free_root_bytes = st.f_bfree.saturating_mul(block_size);
    let available_bytes = st.f_bavail.saturating_mul(block_size);
    let used_bytes = total_bytes.saturating_sub(free_root_bytes);
    let reserved_bytes = free_root_bytes.saturating_sub(available_bytes);
    Ok(StatVfsBytes {
        total_bytes,
        used_bytes,
        available_bytes,
        reserved_bytes,
        total_inodes: st.f_files,
        free_inodes: st.f_favail,
        used_inodes: st.f_files.saturating_sub(st.f_ffree),
    })
}

#[cfg(target_os = "android")]
pub fn enumerate_android_mounts() -> Result<Vec<MountInfo>> {
    let primary = Path::new(PRIMARY_STORAGE_ROOT);
    let mount_point = if primary.exists() {
        PRIMARY_STORAGE_ROOT.to_string()
    } else {
        SECONDARY_ROOT_ALIAS.to_string()
    };

    Ok(vec![MountInfo {
        mount_id: 1,
        parent_id: 0,
        major_minor: "0:0".to_string(),
        root: "/".to_string(),
        mount_point,
        mount_options: vec!["rw".to_string(), "nosuid".to_string(), "nodev".to_string()],
        fs_type: "fuse".to_string(),
        source: "Internal Shared Storage".to_string(),
        super_options: Vec::new(),
        subvolume: None,
    }])
}

/// Safe public cache/trash/download roots that Android cleanup may inspect.
pub fn android_allowed_cleanup_roots(primary_root: &Path) -> Vec<PathBuf> {
    vec![
        primary_root.join("DCIM/.thumbnails"),
        primary_root.join("Pictures/.thumbnails"),
        primary_root.join("Movies/.thumbnails"),
        primary_root.join(".Trash"),
        primary_root.join("Download"),
    ]
}

/// Finds empty non-protected directories directly inside `root` (bounded depth/count).
pub fn find_empty_public_dirs(root: &Path, max_results: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
    let mut visited = 0usize;

    while let Some((dir, depth)) = stack.pop() {
        if found.len() >= max_results || visited >= 10_000 {
            break;
        }
        if depth > 4 || is_restricted_android_path(&dir) {
            continue;
        }
        visited += 1;
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut child_count = 0usize;
        let mut subdirs = Vec::new();
        for ent in rd.flatten() {
            child_count += 1;
            let p = ent.path();
            if is_restricted_android_path(&p) {
                continue;
            }
            if let Ok(meta) = std::fs::symlink_metadata(&p) {
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    subdirs.push(p);
                }
            }
        }
        if depth > 0 && child_count == 0 {
            let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let is_protected_top = depth == 1 && PROTECTED_TOP_LEVEL_DIRS.contains(&name);
            if !is_protected_top && !name.is_empty() {
                found.push(dir);
            }
        } else {
            for sub in subdirs {
                stack.push((sub, depth + 1));
            }
        }
    }

    found.sort();
    found
}

#[cfg(target_os = "android")]
pub fn scan_android_cleanup_items(targets: &[CleanupTargetKind]) -> Vec<CleanupItem> {
    let primary = Path::new(PRIMARY_STORAGE_ROOT);
    if !primary.exists() {
        return Vec::new();
    }

    let mut items = Vec::new();
    for target in targets {
        match target {
            CleanupTargetKind::Thumbnails => {
                for (rel, desc) in [
                    ("DCIM/.thumbnails", "Camera thumbnail cache"),
                    ("Pictures/.thumbnails", "Pictures thumbnail cache"),
                    ("Movies/.thumbnails", "Video thumbnail cache"),
                ] {
                    let p = primary.join(rel);
                    if p.is_dir() {
                        let bytes = crate::cleanup::directory_size_bytes(&p);
                        if bytes > 0 {
                            items.push(CleanupItem {
                                target: CleanupTargetKind::Thumbnails,
                                path: p.to_string_lossy().into_owned(),
                                description: desc.to_string(),
                                reclaimable_bytes: bytes,
                                risk_tier: RiskTier::Low,
                                command_hint: "Rebuilt automatically by Gallery apps".to_string(),
                                requires_root: false,
                                keep_versions: None,
                                user_decides: false,
                                note: Some(
                                    "Safe public thumbnail cache under shared storage.".to_string(),
                                ),
                                action_mode: CleanupActionMode::ClearDirContents,
                                file_filter: None,
                            });
                        }
                    }
                }
            }
            CleanupTargetKind::Trash => {
                let p = primary.join(".Trash");
                if p.is_dir() {
                    let bytes = crate::cleanup::directory_size_bytes(&p);
                    if bytes > 0 {
                        items.push(CleanupItem {
                            target: CleanupTargetKind::Trash,
                            path: p.to_string_lossy().into_owned(),
                            description: "Shared storage Trash folder".to_string(),
                            reclaimable_bytes: bytes,
                            risk_tier: RiskTier::Medium,
                            command_hint: "Permanently deletes items inside .Trash".to_string(),
                            requires_root: false,
                            keep_versions: None,
                            user_decides: true,
                            note: Some(
                                "Review before clearing — deleted items cannot be recovered."
                                    .to_string(),
                            ),
                            action_mode: CleanupActionMode::ClearDirContents,
                            file_filter: None,
                        });
                    }
                }
            }
            CleanupTargetKind::EmptyDirs => {
                for empty in find_empty_public_dirs(primary, 64) {
                    items.push(CleanupItem {
                        target: CleanupTargetKind::EmptyDirs,
                        path: empty.to_string_lossy().into_owned(),
                        description: "Empty public folder".to_string(),
                        reclaimable_bytes: 0,
                        risk_tier: RiskTier::Low,
                        command_hint: "Removes empty folder only (never deletes files)".to_string(),
                        requires_root: false,
                        keep_versions: None,
                        user_decides: false,
                        note: Some("Contains no files or subfolders.".to_string()),
                        action_mode: CleanupActionMode::RemoveDir,
                        file_filter: None,
                    });
                }
            }
            CleanupTargetKind::Downloads => {
                let p = primary.join("Download");
                if p.is_dir() {
                    let bytes = crate::cleanup::directory_size_bytes(&p);
                    if bytes > 0 {
                        items.push(CleanupItem {
                            target: CleanupTargetKind::Downloads,
                            path: p.to_string_lossy().into_owned(),
                            description: "Public Downloads folder".to_string(),
                            reclaimable_bytes: bytes,
                            risk_tier: RiskTier::High,
                            command_hint: "Permanently deletes everything in Download/".to_string(),
                            requires_root: false,
                            keep_versions: None,
                            user_decides: true,
                            note: Some("Personal downloads — never auto-selected. Inspect in Analyzer before clearing.".to_string()),
                            action_mode: CleanupActionMode::ClearDirContents,
                            file_filter: None,
                        });
                    }
                }
            }
            CleanupTargetKind::Pacman
            | CleanupTargetKind::Aur
            | CleanupTargetKind::Journal
            | CleanupTargetKind::Shaders => {}
        }
    }
    items
}

#[cfg(target_os = "android")]
pub fn execute_android_cleanup_item(item: &CleanupItem) -> Result<u64> {
    let target = Path::new(&item.path);
    if is_protected_android_path(target) {
        return Err(StorageError::GuardrailBlocked(format!(
            "refusing to clean protected Android path `{}`",
            target.display()
        )));
    }
    match item.action_mode {
        CleanupActionMode::RemoveDir => {
            if !target.exists() {
                return Ok(0);
            }
            // Only remove if genuinely empty and under primary shared storage.
            let canon = std::fs::canonicalize(target)?;
            if !canon.starts_with(PRIMARY_STORAGE_ROOT) && !canon.starts_with(SECONDARY_ROOT_ALIAS)
            {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to remove directory outside public shared storage: `{}`",
                    canon.display()
                )));
            }
            let mut rd = std::fs::read_dir(&canon)?;
            if rd.next().is_some() {
                return Ok(0);
            }
            std::fs::remove_dir(&canon)?;
            Ok(0)
        }
        _ => {
            let allowed = android_allowed_cleanup_roots(Path::new(PRIMARY_STORAGE_ROOT));
            if !target.exists() {
                return Ok(0);
            }
            crate::cleanup::clear_directory_contents_checked(target, &allowed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricts_android_data_obb_and_system_roots() {
        assert!(is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android/data"
        )));
        assert!(is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android/data/com.example.app"
        )));
        assert!(is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android/obb/"
        )));
        assert!(is_restricted_android_path(Path::new("/data")));
        assert!(is_restricted_android_path(Path::new("/data/data")));
        assert!(is_restricted_android_path(Path::new("/proc/self")));
        assert!(is_restricted_android_path(Path::new("/sys/block")));
        assert!(is_restricted_android_path(Path::new("/system/app")));
        assert!(is_restricted_android_path(Path::new("/vendor/lib")));

        // Public siblings MUST remain allowed.
        assert!(!is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android"
        )));
        assert!(!is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android/media"
        )));
        assert!(!is_restricted_android_path(Path::new(
            "/storage/emulated/0/Android/database_backup"
        )));
        assert!(!is_restricted_android_path(Path::new(
            "/storage/emulated/0/DCIM"
        )));
    }

    #[test]
    fn protects_primary_storage_and_android_parent_from_deletion() {
        assert!(is_protected_android_path(Path::new("/storage/emulated/0")));
        assert!(is_protected_android_path(Path::new(
            "/storage/emulated/0/Android"
        )));
        assert!(is_protected_android_path(Path::new(
            "/storage/emulated/0/Android/data"
        )));
        assert!(!is_protected_android_path(Path::new(
            "/storage/emulated/0/Download/old.apk"
        )));
    }

    #[test]
    fn finds_empty_public_dirs_without_flagging_standard_roots() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("DCIM")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Download")).unwrap();
        std::fs::create_dir_all(tmp.path().join("LeftoverEmpty")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Download/nested_empty")).unwrap();

        let empty = find_empty_public_dirs(tmp.path(), 32);
        let names: Vec<String> = empty
            .iter()
            .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        assert!(names.contains(&"LeftoverEmpty".to_string()));
        assert!(names.contains(&"nested_empty".to_string()));
        assert!(!names.contains(&"DCIM".to_string()));
        assert!(!names.contains(&"Download".to_string()));
    }
}
