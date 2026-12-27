use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::platform::android::{
    is_protected_android_path, is_restricted_android_path, PRIMARY_STORAGE_ROOT,
    PROTECTED_TOP_LEVEL_DIRS, SECONDARY_ROOT_ALIAS,
};

const MAX_JUNK_DEPTH: usize = 64;
const MAX_JUNK_NODES: usize = 250_000;
const MAX_ITEMS_PER_CATEGORY: usize = 2_000;

/// Media extensions that require `MediaStore` rescanning after direct removal so Gallery apps
/// do not retain broken gray ghost thumbnails.
pub const MEDIA_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "mp4", "mkv", "mov", "mp3", "m4a", "wav", "flac",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidJunkCategoryId {
    Thumbnails,
    TrashPending,
    LogsTemp,
    WhatsappSent,
    WhatsappOldDb,
    ObsoleteApks,
    EmptyDirs,
}

impl AndroidJunkCategoryId {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Thumbnails => "thumbnails",
            Self::TrashPending => "trash_pending",
            Self::LogsTemp => "logs_temp",
            Self::WhatsappSent => "whatsapp_sent",
            Self::WhatsappOldDb => "whatsapp_old_db",
            Self::ObsoleteApks => "obsolete_apks",
            Self::EmptyDirs => "empty_dirs",
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Self::Thumbnails => "Thumbnails",
            Self::TrashPending => "Trash & Pending Media",
            Self::LogsTemp => "Logs & Temp Files",
            Self::WhatsappSent => "WhatsApp Sent Media",
            Self::WhatsappOldDb => "Old WhatsApp Backups",
            Self::ObsoleteApks => "APK Installers",
            Self::EmptyDirs => "Empty Folders & 0 B Files",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Thumbnails => {
                "Public gallery thumbnail caches; Android regenerates them as needed."
            }
            Self::TrashPending => {
                "MediaStore soft-deleted (.trashed-*) and unfinished (.pending-*) files."
            }
            Self::LogsTemp => "Stray .log, .tmp, .temp, .bak files and MIUI/diag debug logs.",
            Self::WhatsappSent => "Copies of photos and videos inside WhatsApp Sent folders.",
            Self::WhatsappOldDb => {
                "Older dated msgstore backups (active msgstore.db and newest backup are protected)."
            }
            Self::ObsoleteApks => {
                "Saved .apk, .apks, and .xapk installers in Download and Android/media."
            }
            Self::EmptyDirs => {
                "Empty non-standard folders and stray 0 B files (.nomedia is always skipped)."
            }
        }
    }

    pub fn default_selected(&self) -> bool {
        matches!(
            self,
            Self::Thumbnails
                | Self::TrashPending
                | Self::LogsTemp
                | Self::WhatsappOldDb
                | Self::EmptyDirs
        )
    }

    pub fn requires_review(&self) -> bool {
        !self.default_selected()
    }

    pub fn all() -> &'static [Self] {
        &[
            Self::Thumbnails,
            Self::TrashPending,
            Self::LogsTemp,
            Self::WhatsappOldDb,
            Self::WhatsappSent,
            Self::ObsoleteApks,
            Self::EmptyDirs,
        ]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidJunkItem {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub is_dir: bool,
    pub mtime_epoch: u64,
    pub badge: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidJunkCategory {
    pub id: AndroidJunkCategoryId,
    pub title: String,
    pub description: String,
    pub default_selected: bool,
    pub requires_review: bool,
    pub total_bytes: u64,
    pub item_count: usize,
    pub items: Vec<AndroidJunkItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidJunkReport {
    pub root: String,
    pub categories: Vec<AndroidJunkCategory>,
    pub total_reclaimable_bytes: u64,
    pub default_selected_bytes: u64,
    pub skipped_count: u64,
    pub truncated: bool,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDeleteFailure {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDeleteResult {
    pub deleted_count: usize,
    pub freed_bytes: u64,
    pub deleted_media_paths: Vec<String>,
    pub failures: Vec<AndroidDeleteFailure>,
}

fn meta_mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn rel_posix_string(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn is_media_file_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| MEDIA_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn is_standard_protected_dir_at_root(rel: &str, name: &str) -> bool {
    !rel.contains('/') && PROTECTED_TOP_LEVEL_DIRS.contains(&name)
}

fn is_thumbnail_dir_rel(rel_lower: &str) -> bool {
    matches!(
        rel_lower,
        "dcim/.thumbnails" | "pictures/.thumbnails" | "movies/.thumbnails"
    )
}

fn is_log_dir_rel(rel_lower: &str) -> bool {
    rel_lower == "miui/debug_log"
        || rel_lower.starts_with("miui/debug_log/")
        || rel_lower == "diag_logs"
        || rel_lower.starts_with("diag_logs/")
        || rel_lower == "bugreports"
        || rel_lower.starts_with("bugreports/")
}

fn is_whatsapp_sent_dir_rel(rel_lower: &str) -> bool {
    if !rel_lower.ends_with("/sent") {
        return false;
    }
    rel_lower.starts_with("android/media/com.whatsapp/whatsapp/media/")
        || rel_lower.starts_with("whatsapp/media/")
        || rel_lower.starts_with("android/media/com.whatsapp.w4b/whatsapp business/media/")
        || rel_lower.starts_with("whatsapp business/media/")
}

fn is_whatsapp_databases_dir_rel(rel_lower: &str) -> bool {
    matches!(
        rel_lower,
        "android/media/com.whatsapp/whatsapp/databases"
            | "whatsapp/databases"
            | "android/media/com.whatsapp.w4b/whatsapp business/databases"
            | "whatsapp business/databases"
    )
}

/// Returns `true` only for **dated** WhatsApp backup files like `msgstore-2026-12-01.1.db.crypt14`.
/// Strictly returns `false` for active un-dated databases (`msgstore.db.crypt14`, `msgstore.db.crypt15`, etc.).
pub fn is_dated_whatsapp_backup_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    if !lower.starts_with("msgstore-") || !lower.contains(".crypt") {
        return false;
    }
    let after_prefix = &lower["msgstore-".len()..];
    let bytes = after_prefix.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    // Strict YYYY-MM-DD prefix check so un-dated or arbitrary names never match.
    bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

/// Returns `true` for active un-dated WhatsApp databases (`msgstore.db.crypt*`) that must never be deleted.
pub fn is_active_whatsapp_db_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower == "msgstore.db"
        || (lower.starts_with("msgstore.db.crypt") && !lower.starts_with("msgstore-"))
}

fn is_trash_or_pending_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with(".trashed-") || lower.starts_with(".pending-")
}

fn is_log_or_temp_file_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.ends_with(".log")
        || lower.ends_with(".tmp")
        || lower.ends_with(".temp")
        || lower.ends_with(".bak")
}

fn is_obsolete_apk_rel(rel_lower: &str, name_lower: &str) -> bool {
    let is_apk_bundle = name_lower.ends_with(".apks") || name_lower.ends_with(".xapk");
    let is_apk = name_lower.ends_with(".apk");
    if is_apk_bundle {
        return true;
    }
    if is_apk {
        return rel_lower.starts_with("download/") || rel_lower.starts_with("android/media/");
    }
    false
}

fn push_item(
    buckets: &mut BTreeMap<AndroidJunkCategoryId, Vec<AndroidJunkItem>>,
    cat: AndroidJunkCategoryId,
    item: AndroidJunkItem,
) {
    let list = buckets.entry(cat).or_default();
    if list.len() < MAX_ITEMS_PER_CATEGORY {
        list.push(item);
    }
}

fn dir_size_and_has_entries(dir: &Path) -> (u64, bool, u64) {
    let mut stack = vec![dir.to_path_buf()];
    let mut total = 0u64;
    let mut latest_mtime = 0u64;
    let mut any_entry = false;
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for ent in rd.flatten() {
            any_entry = true;
            let p = ent.path();
            if is_restricted_android_path(&p) {
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            latest_mtime = latest_mtime.max(meta_mtime_secs(&meta));
            if meta.is_dir() {
                stack.push(p);
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    (total, any_entry, latest_mtime)
}

/// Scans public shared storage (`root`, typically `/storage/emulated/0`) for safe reclaimable junk
/// across the 7 Android v1.x categories without modifying any files.
pub fn scan_android_junk_at(root: &Path) -> AndroidJunkReport {
    let started = Instant::now();
    let mut buckets: BTreeMap<AndroidJunkCategoryId, Vec<AndroidJunkItem>> = BTreeMap::new();
    let mut skipped_count = 0u64;
    let mut visited_nodes = 0usize;
    let mut truncated = false;

    // Collect dated WhatsApp backups separately so we always preserve the newest backup too.
    let mut wa_dated_backups: Vec<(String, AndroidJunkItem)> = Vec::new();

    if root.is_dir() && !is_restricted_android_path(root) {
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];

        while let Some((dir, depth)) = stack.pop() {
            if visited_nodes >= MAX_JUNK_NODES {
                truncated = true;
                break;
            }
            if depth >= MAX_JUNK_DEPTH {
                skipped_count += 1;
                continue;
            }
            if is_restricted_android_path(&dir) {
                skipped_count += 1;
                continue;
            }

            let rd = match std::fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(_) => {
                    skipped_count += 1;
                    continue;
                }
            };

            let dir_rel = rel_posix_string(root, &dir);
            let dir_rel_lower = dir_rel.to_ascii_lowercase();
            let in_wa_dbs = is_whatsapp_databases_dir_rel(&dir_rel_lower);

            let mut entry_count = 0usize;
            let mut subdirs: Vec<(PathBuf, usize)> = Vec::new();

            for ent_res in rd {
                if visited_nodes >= MAX_JUNK_NODES {
                    truncated = true;
                    break;
                }
                let Ok(ent) = ent_res else {
                    skipped_count += 1;
                    continue;
                };
                visited_nodes += 1;
                entry_count += 1;

                let path = ent.path();
                if is_restricted_android_path(&path) {
                    skipped_count += 1;
                    continue;
                }

                let name = ent.file_name().to_string_lossy().into_owned();
                let name_lower = name.to_ascii_lowercase();
                let rel = rel_posix_string(root, &path);
                let rel_lower = rel.to_ascii_lowercase();

                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    skipped_count += 1;
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }

                if meta.is_dir() {
                    // Directory-level grouped junk targets (do not recurse inside once matched).
                    if is_thumbnail_dir_rel(&rel_lower) {
                        let (bytes, has_any, mtime) = dir_size_and_has_entries(&path);
                        if has_any && bytes > 0 {
                            push_item(
                                &mut buckets,
                                AndroidJunkCategoryId::Thumbnails,
                                AndroidJunkItem {
                                    path: path.to_string_lossy().into_owned(),
                                    name,
                                    size_bytes: bytes,
                                    is_dir: true,
                                    mtime_epoch: mtime,
                                    badge: Some("Cache".to_string()),
                                },
                            );
                        }
                        continue;
                    }

                    if is_whatsapp_sent_dir_rel(&rel_lower) {
                        let (bytes, has_any, mtime) = dir_size_and_has_entries(&path);
                        if has_any && bytes > 0 {
                            push_item(
                                &mut buckets,
                                AndroidJunkCategoryId::WhatsappSent,
                                AndroidJunkItem {
                                    path: path.to_string_lossy().into_owned(),
                                    name: rel.clone(),
                                    size_bytes: bytes,
                                    is_dir: true,
                                    mtime_epoch: mtime,
                                    badge: Some("Review".to_string()),
                                },
                            );
                        }
                        continue;
                    }

                    if matches!(
                        rel_lower.as_str(),
                        "miui/debug_log" | "diag_logs" | "bugreports"
                    ) {
                        let (bytes, has_any, mtime) = dir_size_and_has_entries(&path);
                        if has_any {
                            push_item(
                                &mut buckets,
                                AndroidJunkCategoryId::LogsTemp,
                                AndroidJunkItem {
                                    path: path.to_string_lossy().into_owned(),
                                    name,
                                    size_bytes: bytes,
                                    is_dir: true,
                                    mtime_epoch: mtime,
                                    badge: Some("Logs".to_string()),
                                },
                            );
                        }
                        continue;
                    }

                    subdirs.push((path, depth + 1));
                } else if meta.is_file() {
                    // Never auto-select or offer `.nomedia` files for cleanup.
                    if name_lower == ".nomedia" {
                        continue;
                    }

                    let size_bytes = meta.len();
                    let mtime_epoch = meta_mtime_secs(&meta);

                    // 1. WhatsApp backups: strictly protect active un-dated msgstore.db.crypt* and newest backup.
                    if in_wa_dbs {
                        if is_active_whatsapp_db_name(&name) {
                            continue;
                        }
                        if is_dated_whatsapp_backup_name(&name) {
                            wa_dated_backups.push((
                                name_lower.clone(),
                                AndroidJunkItem {
                                    path: path.to_string_lossy().into_owned(),
                                    name,
                                    size_bytes,
                                    is_dir: false,
                                    mtime_epoch,
                                    badge: Some("Old backup".to_string()),
                                },
                            ));
                            continue;
                        }
                    }

                    // 2. MediaStore soft-deleted / pending files.
                    if is_trash_or_pending_name(&name) {
                        push_item(
                            &mut buckets,
                            AndroidJunkCategoryId::TrashPending,
                            AndroidJunkItem {
                                path: path.to_string_lossy().into_owned(),
                                name,
                                size_bytes,
                                is_dir: false,
                                mtime_epoch,
                                badge: Some(
                                    if name_lower.starts_with(".trashed-") {
                                        "Trashed"
                                    } else {
                                        "Pending"
                                    }
                                    .to_string(),
                                ),
                            },
                        );
                        continue;
                    }

                    // 3. Log & temp files.
                    if is_log_or_temp_file_name(&name) || is_log_dir_rel(&dir_rel_lower) {
                        push_item(
                            &mut buckets,
                            AndroidJunkCategoryId::LogsTemp,
                            AndroidJunkItem {
                                path: path.to_string_lossy().into_owned(),
                                name,
                                size_bytes,
                                is_dir: false,
                                mtime_epoch,
                                badge: None,
                            },
                        );
                        continue;
                    }

                    // 4. Obsolete APK installers (review-only; never auto-selected).
                    if is_obsolete_apk_rel(&rel_lower, &name_lower) {
                        push_item(
                            &mut buckets,
                            AndroidJunkCategoryId::ObsoleteApks,
                            AndroidJunkItem {
                                path: path.to_string_lossy().into_owned(),
                                name,
                                size_bytes,
                                is_dir: false,
                                mtime_epoch,
                                badge: Some("Review".to_string()),
                            },
                        );
                        continue;
                    }

                    // 5. Stray 0 B files (excluding .nomedia handled above and active WA DBs).
                    if size_bytes == 0 && !is_active_whatsapp_db_name(&name) {
                        push_item(
                            &mut buckets,
                            AndroidJunkCategoryId::EmptyDirs,
                            AndroidJunkItem {
                                path: path.to_string_lossy().into_owned(),
                                name,
                                size_bytes: 0,
                                is_dir: false,
                                mtime_epoch,
                                badge: Some("0 B".to_string()),
                            },
                        );
                    }
                }
            }

            if depth > 0 && entry_count == 0 {
                let dir_name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if !dir_name.is_empty() && !is_standard_protected_dir_at_root(&dir_rel, dir_name) {
                    push_item(
                        &mut buckets,
                        AndroidJunkCategoryId::EmptyDirs,
                        AndroidJunkItem {
                            path: dir.to_string_lossy().into_owned(),
                            name: dir_name.to_string(),
                            size_bytes: 0,
                            is_dir: true,
                            mtime_epoch: 0,
                            badge: Some("Empty".to_string()),
                        },
                    );
                }
            } else {
                for sub in subdirs {
                    stack.push(sub);
                }
            }
        }
    }

    // Preserve the newest dated WhatsApp backup in addition to the active un-dated msgstore.db.crypt*.
    if wa_dated_backups.len() > 1 {
        wa_dated_backups.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, item) in wa_dated_backups.into_iter().skip(1) {
            push_item(&mut buckets, AndroidJunkCategoryId::WhatsappOldDb, item);
        }
    }

    let mut categories = Vec::new();
    let mut total_reclaimable_bytes = 0u64;
    let mut default_selected_bytes = 0u64;

    for &cat_id in AndroidJunkCategoryId::all() {
        let mut items = buckets.remove(&cat_id).unwrap_or_default();
        if items.is_empty() {
            continue;
        }
        items.sort_by(|a, b| {
            b.size_bytes
                .cmp(&a.size_bytes)
                .then_with(|| a.path.cmp(&b.path))
        });
        let cat_bytes: u64 = items.iter().map(|i| i.size_bytes).sum();
        let default_selected = cat_id.default_selected();
        total_reclaimable_bytes = total_reclaimable_bytes.saturating_add(cat_bytes);
        if default_selected {
            default_selected_bytes = default_selected_bytes.saturating_add(cat_bytes);
        }
        categories.push(AndroidJunkCategory {
            id: cat_id,
            title: cat_id.title().to_string(),
            description: cat_id.description().to_string(),
            default_selected,
            requires_review: cat_id.requires_review(),
            total_bytes: cat_bytes,
            item_count: items.len(),
            items,
        });
    }

    AndroidJunkReport {
        root: root.to_string_lossy().into_owned(),
        categories,
        total_reclaimable_bytes,
        default_selected_bytes,
        skipped_count,
        truncated,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

pub fn scan_android_junk() -> AndroidJunkReport {
    scan_android_junk_at(Path::new(PRIMARY_STORAGE_ROOT))
}

fn path_is_within_allowed_public_root(canon: &Path, allowed_roots: &[PathBuf]) -> bool {
    allowed_roots.iter().any(|r| canon.starts_with(r))
}

/// Safely deletes a batch of public shared-storage paths, handling `ENOENT`/`EPERM`/`EACCES`
/// per item without aborting the batch, and returning deleted media paths for `MediaStore` sync.
pub fn delete_android_paths_batch_with_roots(
    paths: &[String],
    allowed_roots: &[PathBuf],
) -> AndroidDeleteResult {
    let mut result = AndroidDeleteResult::default();

    for raw in paths {
        let target = Path::new(raw);
        let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("");

        if is_protected_android_path(target) || is_restricted_android_path(target) {
            result.failures.push(AndroidDeleteFailure {
                path: raw.clone(),
                reason: "Blocked protected or restricted Android path.".to_string(),
            });
            continue;
        }
        if name.eq_ignore_ascii_case(".nomedia") || is_active_whatsapp_db_name(name) {
            result.failures.push(AndroidDeleteFailure {
                path: raw.clone(),
                reason: "Refused to delete protected file.".to_string(),
            });
            continue;
        }

        let meta = match std::fs::symlink_metadata(target) {
            Ok(m) => m,
            Err(err) => {
                result.failures.push(AndroidDeleteFailure {
                    path: raw.clone(),
                    reason: format_io_err(&err),
                });
                continue;
            }
        };

        let canon = match std::fs::canonicalize(target) {
            Ok(c) => c,
            Err(err) => {
                result.failures.push(AndroidDeleteFailure {
                    path: raw.clone(),
                    reason: format_io_err(&err),
                });
                continue;
            }
        };

        if !path_is_within_allowed_public_root(&canon, allowed_roots)
            || is_protected_android_path(&canon)
            || is_restricted_android_path(&canon)
        {
            result.failures.push(AndroidDeleteFailure {
                path: raw.clone(),
                reason: "Path is outside public shared storage.".to_string(),
            });
            continue;
        }

        if meta.is_dir() && !meta.file_type().is_symlink() {
            let (dir_bytes, _, _) = dir_size_and_has_entries(&canon);
            let mut media_inside = Vec::new();
            collect_media_paths_recursive(&canon, &mut media_inside, 500);
            match std::fs::remove_dir_all(&canon) {
                Ok(()) => {
                    result.deleted_count += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(dir_bytes);
                    result.deleted_media_paths.extend(media_inside);
                }
                Err(err) => {
                    result.failures.push(AndroidDeleteFailure {
                        path: raw.clone(),
                        reason: format_io_err(&err),
                    });
                }
            }
        } else {
            let file_bytes = meta.len();
            match std::fs::remove_file(&canon) {
                Ok(()) => {
                    result.deleted_count += 1;
                    result.freed_bytes = result.freed_bytes.saturating_add(file_bytes);
                    if is_media_file_path(&canon) {
                        result
                            .deleted_media_paths
                            .push(canon.to_string_lossy().into_owned());
                    }
                }
                Err(err) => {
                    result.failures.push(AndroidDeleteFailure {
                        path: raw.clone(),
                        reason: format_io_err(&err),
                    });
                }
            }
        }
    }

    result
}

fn collect_media_paths_recursive(dir: &Path, out: &mut Vec<String>, max: usize) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        if out.len() >= max {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for ent in rd.flatten() {
            if out.len() >= max {
                break;
            }
            let p = ent.path();
            if is_restricted_android_path(&p) {
                continue;
            }
            if let Ok(meta) = std::fs::symlink_metadata(&p) {
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    stack.push(p);
                } else if meta.is_file() && is_media_file_path(&p) {
                    out.push(p.to_string_lossy().into_owned());
                }
            }
        }
    }
}

fn format_io_err(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => "Item no longer exists.".to_string(),
        std::io::ErrorKind::PermissionDenied => "Skipped due to storage permissions.".to_string(),
        _ => err.to_string(),
    }
}

pub fn delete_android_paths_batch(paths: &[String]) -> AndroidDeleteResult {
    let mut allowed = vec![
        PathBuf::from(PRIMARY_STORAGE_ROOT),
        PathBuf::from(SECONDARY_ROOT_ALIAS),
    ];
    if let Ok(canon) = std::fs::canonicalize(PRIMARY_STORAGE_ROOT) {
        if !allowed.contains(&canon) {
            allowed.push(canon);
        }
    }
    delete_android_paths_batch_with_roots(paths, &allowed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protects_active_whatsapp_db_and_newest_backup_and_standard_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Standard roots (must NEVER appear in empty_dirs).
        for dir in ["DCIM", "Download", "Documents", "Pictures", "Android"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        // Non-standard empty folder (MUST appear in empty_dirs).
        std::fs::create_dir_all(root.join("OldEmptyStuff")).unwrap();
        // .nomedia (0 B, MUST NEVER appear in empty_dirs).
        std::fs::write(root.join("Pictures/.nomedia"), b"").unwrap();
        // Stray 0 B file (MUST appear in empty_dirs).
        std::fs::write(root.join("Download/stray_zero.txt"), b"").unwrap();
        // User archive / doc in Download (MUST NOT be flagged).
        std::fs::write(root.join("Download/tax_2026.pdf"), b"%PDF-1.4").unwrap();
        std::fs::write(root.join("Download/backup.zip"), b"PK\x03\x04").unwrap();

        // WhatsApp databases: active un-dated + 3 dated backups.
        let wa_db = root.join("Android/media/com.whatsapp/WhatsApp/Databases");
        std::fs::create_dir_all(&wa_db).unwrap();
        std::fs::write(wa_db.join("msgstore.db.crypt14"), b"active-db").unwrap();
        std::fs::write(wa_db.join("msgstore-2026-12-20.1.db.crypt14"), b"old1").unwrap();
        std::fs::write(wa_db.join("msgstore-2026-12-22.1.db.crypt14"), b"old2").unwrap();
        std::fs::write(wa_db.join("msgstore-2026-12-25.1.db.crypt14"), b"latest").unwrap();

        // APK in Download (review-only, NOT default_selected).
        std::fs::write(root.join("Download/sample.apk"), b"apk-data").unwrap();

        // Thumbnails, trashed media, logs/temp, WhatsApp Sent.
        std::fs::create_dir_all(root.join("DCIM/.thumbnails")).unwrap();
        std::fs::write(root.join("DCIM/.thumbnails/thumb1.jpg"), vec![1u8; 1024]).unwrap();
        std::fs::write(root.join("DCIM/.trashed-12345-photo.jpg"), b"trashed").unwrap();
        std::fs::write(root.join("Download/debug.log"), b"logdata").unwrap();
        let wa_sent = root.join("Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/Sent");
        std::fs::create_dir_all(&wa_sent).unwrap();
        std::fs::write(wa_sent.join("IMG-001.jpg"), vec![2u8; 2048]).unwrap();

        let report = scan_android_junk_at(root);

        let wa_cat = report
            .categories
            .iter()
            .find(|c| c.id == AndroidJunkCategoryId::WhatsappOldDb)
            .expect("whatsapp_old_db category");
        assert!(wa_cat.default_selected);
        let wa_names: Vec<&str> = wa_cat.items.iter().map(|i| i.name.as_str()).collect();
        assert!(!wa_names.contains(&"msgstore.db.crypt14"));
        assert!(!wa_names.contains(&"msgstore-2026-12-25.1.db.crypt14"));
        assert!(wa_names.contains(&"msgstore-2026-12-20.1.db.crypt14"));
        assert!(wa_names.contains(&"msgstore-2026-12-22.1.db.crypt14"));

        let empty_cat = report
            .categories
            .iter()
            .find(|c| c.id == AndroidJunkCategoryId::EmptyDirs)
            .expect("empty_dirs category");
        let empty_names: Vec<&str> = empty_cat.items.iter().map(|i| i.name.as_str()).collect();
        assert!(empty_names.contains(&"OldEmptyStuff"));
        assert!(empty_names.contains(&"stray_zero.txt"));
        assert!(!empty_names.contains(&".nomedia"));
        for std_dir in ["DCIM", "Download", "Documents", "Pictures", "Android"] {
            assert!(!empty_names.contains(&std_dir));
        }

        let apk_cat = report
            .categories
            .iter()
            .find(|c| c.id == AndroidJunkCategoryId::ObsoleteApks)
            .expect("obsolete_apks category");
        assert!(!apk_cat.default_selected);
        assert!(apk_cat.requires_review);
        assert_eq!(apk_cat.items[0].name, "sample.apk");

        let sent_cat = report
            .categories
            .iter()
            .find(|c| c.id == AndroidJunkCategoryId::WhatsappSent)
            .expect("whatsapp_sent category");
        assert!(!sent_cat.default_selected);
        assert!(sent_cat.requires_review);

        // User PDF/ZIP must never show up in any junk category.
        let all_names: Vec<&str> = report
            .categories
            .iter()
            .flat_map(|c| c.items.iter().map(|i| i.name.as_str()))
            .collect();
        assert!(!all_names.contains(&"tax_2026.pdf"));
        assert!(!all_names.contains(&"backup.zip"));
    }

    #[test]
    fn batch_delete_handles_missing_files_and_collects_media_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(tmp.path()).unwrap();
        let photo = root.join("copy.jpg");
        let log = root.join("old.log");
        let missing = root.join("gone.jpg");
        let nomedia = root.join(".nomedia");
        let active_db = root.join("msgstore.db.crypt14");

        std::fs::write(&photo, b"jpeg-bytes").unwrap();
        std::fs::write(&log, b"log-bytes").unwrap();
        std::fs::write(&nomedia, b"").unwrap();
        std::fs::write(&active_db, b"db").unwrap();

        let res = delete_android_paths_batch_with_roots(
            &[
                photo.to_string_lossy().into_owned(),
                log.to_string_lossy().into_owned(),
                missing.to_string_lossy().into_owned(),
                nomedia.to_string_lossy().into_owned(),
                active_db.to_string_lossy().into_owned(),
            ],
            std::slice::from_ref(&root),
        );

        assert_eq!(res.deleted_count, 2);
        assert_eq!(res.deleted_media_paths.len(), 1);
        assert!(res.deleted_media_paths[0].ends_with("copy.jpg"));
        assert_eq!(res.failures.len(), 3);
        assert!(nomedia.exists());
        assert!(active_db.exists());
    }
}
