use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::analyzer::ScanProgressCounters;
use crate::cleanup::android_junk::{is_active_whatsapp_db_name, is_dated_whatsapp_backup_name};
use crate::platform::android::{is_restricted_android_path, PRIMARY_STORAGE_ROOT};

pub const DEFAULT_DUP_MIN_SIZE_BYTES: u64 = 50 * 1024;
const PARTIAL_CHUNK_BYTES: usize = 8 * 1024;
const PARTIAL_WINDOW_TOTAL: u64 = (PARTIAL_CHUNK_BYTES * 3) as u64;
const FULL_HASH_BUF_BYTES: usize = 64 * 1024;
const MAX_DUP_DEPTH: usize = 64;
const MAX_DUP_NODES: usize = 250_000;
const MAX_DUP_GROUPS: usize = 1_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDuplicateFile {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
    pub mtime_epoch: u64,
    pub suggested_keep: bool,
    pub location_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDuplicateGroup {
    pub hash: String,
    pub file_size: u64,
    pub reclaimable_bytes: u64,
    pub files: Vec<AndroidDuplicateFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidDuplicateReport {
    pub root: String,
    pub groups: Vec<AndroidDuplicateGroup>,
    pub total_reclaimable_bytes: u64,
    pub duplicate_group_count: usize,
    pub duplicate_file_count: usize,
    pub tier1_candidates: usize,
    pub tier2_candidates: usize,
    pub tier3_hashed: usize,
    pub min_size_bytes: u64,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

struct CandidateEntry {
    path: PathBuf,
    rel_lower: String,
    name: String,
    size_bytes: u64,
    mtime_epoch: u64,
}

fn meta_mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_cancelled(cancel: Option<&ScanProgressCounters>) -> bool {
    cancel.is_some_and(ScanProgressCounters::is_cancelled)
}

fn should_skip_dir(rel_lower: &str) -> bool {
    matches!(
        rel_lower,
        "dcim/.thumbnails" | "pictures/.thumbnails" | "movies/.thumbnails"
    )
}

fn should_skip_file(name_lower: &str) -> bool {
    name_lower == ".nomedia"
        || name_lower.starts_with(".trashed-")
        || name_lower.starts_with(".pending-")
        || is_active_whatsapp_db_name(name_lower)
        || is_dated_whatsapp_backup_name(name_lower)
}

/// Ranking helper matching the spec priority:
/// `DCIM/Camera` > `DCIM/Screenshots` > `Pictures/` > `Documents/` > `Download/` > other > `Telegram/` > `*/Sent/`.
fn keep_priority_and_label(rel_lower: &str) -> (u16, String) {
    if rel_lower.contains("/sent/") || rel_lower.starts_with("sent/") {
        return (50, "Sent".to_string());
    }
    if rel_lower.starts_with("dcim/camera/") {
        return (700, "Camera".to_string());
    }
    if rel_lower.starts_with("dcim/screenshots/") {
        return (600, "Screenshots".to_string());
    }
    if rel_lower.starts_with("pictures/") {
        return (500, "Pictures".to_string());
    }
    if rel_lower.starts_with("documents/") {
        return (400, "Documents".to_string());
    }
    if rel_lower.starts_with("download/") {
        return (300, "Download".to_string());
    }
    if rel_lower.contains("telegram/") || rel_lower.starts_with("telegram/") {
        return (200, "Telegram".to_string());
    }
    let label = rel_lower
        .split('/')
        .next()
        .filter(|s| !s.is_empty())
        .map(capitalize_first)
        .unwrap_or_else(|| "Storage".to_string());
    (250, label)
}

fn capitalize_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn compute_partial_hash(path: &Path, size_bytes: u64) -> std::io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(&size_bytes.to_le_bytes());

    if size_bytes <= PARTIAL_WINDOW_TOTAL {
        let mut buf = vec![0u8; size_bytes as usize];
        file.read_exact(&mut buf)?;
        hasher.update(&buf);
        return Ok(*hasher.finalize().as_bytes());
    }

    let mut chunk = [0u8; PARTIAL_CHUNK_BYTES];

    // First 8 KB.
    file.read_exact(&mut chunk)?;
    hasher.update(&chunk);

    // Middle 8 KB.
    let mid_offset = (size_bytes - PARTIAL_CHUNK_BYTES as u64) / 2;
    file.seek(SeekFrom::Start(mid_offset))?;
    file.read_exact(&mut chunk)?;
    hasher.update(&chunk);

    // Last 8 KB.
    let end_offset = size_bytes - PARTIAL_CHUNK_BYTES as u64;
    file.seek(SeekFrom::Start(end_offset))?;
    file.read_exact(&mut chunk)?;
    hasher.update(&chunk);

    Ok(*hasher.finalize().as_bytes())
}

fn compute_full_hash(
    path: &Path,
    cancel: Option<&ScanProgressCounters>,
) -> std::io::Result<Option<[u8; 32]>> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FULL_HASH_BUF_BYTES];
    loop {
        if is_cancelled(cancel) {
            return Ok(None);
        }
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(Some(*hasher.finalize().as_bytes()))
}

fn finalize_group(
    hash_hex: String,
    file_size: u64,
    mut entries: Vec<CandidateEntry>,
) -> AndroidDuplicateGroup {
    entries.sort_by(|a, b| {
        let (pa, _) = keep_priority_and_label(&a.rel_lower);
        let (pb, _) = keep_priority_and_label(&b.rel_lower);
        pb.cmp(&pa)
            .then_with(|| a.mtime_epoch.cmp(&b.mtime_epoch))
            .then_with(|| a.rel_lower.len().cmp(&b.rel_lower.len()))
            .then_with(|| a.rel_lower.cmp(&b.rel_lower))
    });

    let reclaimable_bytes = file_size.saturating_mul(entries.len().saturating_sub(1) as u64);
    let files = entries
        .into_iter()
        .enumerate()
        .map(|(idx, e)| {
            let (_, label) = keep_priority_and_label(&e.rel_lower);
            AndroidDuplicateFile {
                path: e.path.to_string_lossy().into_owned(),
                name: e.name,
                size_bytes: e.size_bytes,
                mtime_epoch: e.mtime_epoch,
                suggested_keep: idx == 0,
                location_label: label,
            }
        })
        .collect();

    AndroidDuplicateGroup {
        hash: hash_hex,
        file_size,
        reclaimable_bytes,
        files,
    }
}

/// Runs the 3-tier exact duplicate detector (`size -> 24 KB partial blake3 -> full blake3`)
/// strictly within public shared storage (`root`).
pub fn scan_android_duplicates_at(
    root: &Path,
    min_size_bytes: u64,
    cancel: Option<&ScanProgressCounters>,
) -> AndroidDuplicateReport {
    let started = Instant::now();
    let mut cancelled = false;

    // Tier 1: Group candidate files by exact byte size.
    let mut by_size: HashMap<u64, Vec<CandidateEntry>> = HashMap::new();
    let mut visited_nodes = 0usize;

    if root.is_dir() && !is_restricted_android_path(root) {
        let mut stack: Vec<(PathBuf, usize)> = vec![(root.to_path_buf(), 0)];
        while let Some((dir, depth)) = stack.pop() {
            if is_cancelled(cancel) {
                cancelled = true;
                break;
            }
            if visited_nodes >= MAX_DUP_NODES || depth >= MAX_DUP_DEPTH {
                continue;
            }
            if is_restricted_android_path(&dir) {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                if is_cancelled(cancel) {
                    cancelled = true;
                    break;
                }
                if visited_nodes >= MAX_DUP_NODES {
                    break;
                }
                visited_nodes += 1;

                let path = ent.path();
                if is_restricted_android_path(&path) {
                    continue;
                }
                let Ok(meta) = std::fs::symlink_metadata(&path) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    continue;
                }
                let rel_lower = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();

                if meta.is_dir() {
                    if !should_skip_dir(&rel_lower) {
                        stack.push((path, depth + 1));
                    }
                    continue;
                }
                if !meta.is_file() {
                    continue;
                }
                let size_bytes = meta.len();
                if size_bytes < min_size_bytes {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().into_owned();
                let name_lower = name.to_ascii_lowercase();
                if should_skip_file(&name_lower) {
                    continue;
                }

                by_size.entry(size_bytes).or_default().push(CandidateEntry {
                    path,
                    rel_lower,
                    name,
                    size_bytes,
                    mtime_epoch: meta_mtime_secs(&meta),
                });
            }
            if cancelled {
                break;
            }
        }
    }

    let size_buckets: Vec<(u64, Vec<CandidateEntry>)> =
        by_size.into_iter().filter(|(_, v)| v.len() >= 2).collect();
    let tier1_candidates: usize = size_buckets.iter().map(|(_, v)| v.len()).sum();

    // Tier 2: 24 KB partial BLAKE3 hash (first 8 KB + middle 8 KB + last 8 KB).
    let mut by_partial: HashMap<(u64, [u8; 32]), Vec<CandidateEntry>> = HashMap::new();
    if !cancelled {
        for (size_bytes, entries) in size_buckets {
            if is_cancelled(cancel) {
                cancelled = true;
                break;
            }
            for entry in entries {
                if is_cancelled(cancel) {
                    cancelled = true;
                    break;
                }
                if let Ok(ph) = compute_partial_hash(&entry.path, size_bytes) {
                    by_partial.entry((size_bytes, ph)).or_default().push(entry);
                }
            }
            if cancelled {
                break;
            }
        }
    }

    let partial_buckets: Vec<(u64, Vec<CandidateEntry>)> = by_partial
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .map(|((size, _), v)| (size, v))
        .collect();
    let tier2_candidates: usize = partial_buckets.iter().map(|(_, v)| v.len()).sum();

    // Tier 3: Full streaming BLAKE3 hash for Tier 2 survivors only.
    let mut tier3_hashed = 0usize;
    let mut by_full: HashMap<(u64, [u8; 32]), Vec<CandidateEntry>> = HashMap::new();
    if !cancelled {
        for (size_bytes, entries) in partial_buckets {
            if is_cancelled(cancel) {
                cancelled = true;
                break;
            }
            for entry in entries {
                if is_cancelled(cancel) {
                    cancelled = true;
                    break;
                }
                match compute_full_hash(&entry.path, cancel) {
                    Ok(Some(fh)) => {
                        tier3_hashed += 1;
                        by_full.entry((size_bytes, fh)).or_default().push(entry);
                    }
                    Ok(None) => {
                        cancelled = true;
                        break;
                    }
                    Err(_) => continue,
                }
            }
            if cancelled {
                break;
            }
        }
    }

    let mut groups: Vec<AndroidDuplicateGroup> = by_full
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .map(|((size_bytes, fh), entries)| {
            finalize_group(
                blake3::Hash::from(fh).to_hex().to_string(),
                size_bytes,
                entries,
            )
        })
        .collect();

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| b.file_size.cmp(&a.file_size))
            .then_with(|| a.hash.cmp(&b.hash))
    });
    groups.truncate(MAX_DUP_GROUPS);

    let duplicate_group_count = groups.len();
    let duplicate_file_count: usize = groups.iter().map(|g| g.files.len()).sum();
    let total_reclaimable_bytes: u64 = groups.iter().map(|g| g.reclaimable_bytes).sum();

    AndroidDuplicateReport {
        root: root.to_string_lossy().into_owned(),
        groups,
        total_reclaimable_bytes,
        duplicate_group_count,
        duplicate_file_count,
        tier1_candidates,
        tier2_candidates,
        tier3_hashed,
        min_size_bytes,
        cancelled,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

pub fn scan_android_duplicates(
    min_size_bytes: u64,
    cancel: Option<&ScanProgressCounters>,
) -> AndroidDuplicateReport {
    scan_android_duplicates_at(Path::new(PRIMARY_STORAGE_ROOT), min_size_bytes, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_identical_files_and_rejects_same_size_differences_across_tiers() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let camera = root.join("DCIM/Camera");
        let download = root.join("Download");
        let wa_sent = root.join("Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images/Sent");
        std::fs::create_dir_all(&camera).unwrap();
        std::fs::create_dir_all(&download).unwrap();
        std::fs::create_dir_all(&wa_sent).unwrap();

        // 1. Exact duplicate (> 50 KB) across Camera, Download, and Sent.
        let mut payload = vec![0xABu8; 64 * 1024];
        for (i, b) in payload.iter_mut().enumerate() {
            *b = (i.wrapping_mul(31) % 251) as u8;
        }
        std::fs::write(camera.join("IMG_1001.jpg"), &payload).unwrap();
        std::fs::write(download.join("IMG_1001_copy.jpg"), &payload).unwrap();
        std::fs::write(wa_sent.join("IMG_1001_sent.jpg"), &payload).unwrap();

        // 2. Same size, different byte in the exact middle (rejected at Tier 2).
        let mut mid_diff = payload.clone();
        mid_diff[32 * 1024] ^= 0xFF;
        std::fs::write(download.join("same_size_mid_diff.jpg"), &mid_diff).unwrap();

        // 3. Same size, identical first/mid/last 8 KB windows, different outside sample (rejected at Tier 3).
        let mut tier3_a = vec![0x11u8; 80 * 1024];
        let mut tier3_b = tier3_a.clone();
        tier3_a[10 * 1024] = 0x22;
        tier3_b[10 * 1024] = 0x33;
        std::fs::write(download.join("tier3_a.bin"), &tier3_a).unwrap();
        std::fs::write(download.join("tier3_b.bin"), &tier3_b).unwrap();

        // 4. Tiny identical files (< 50 KB threshold, must be skipped).
        let tiny = vec![0x42u8; 1024];
        std::fs::write(camera.join("tiny1.jpg"), &tiny).unwrap();
        std::fs::write(download.join("tiny2.jpg"), &tiny).unwrap();

        let report = scan_android_duplicates_at(root, DEFAULT_DUP_MIN_SIZE_BYTES, None);

        assert!(!report.cancelled);
        // Only the 3-way identical 64 KB group survives.
        assert_eq!(report.duplicate_group_count, 1);
        assert_eq!(report.duplicate_file_count, 3);
        assert_eq!(report.total_reclaimable_bytes, 2 * 64 * 1024);

        // Funnel proof:
        // Tier 1 sees 4 (64 KB) + 2 (80 KB) = 6 candidates.
        assert_eq!(report.tier1_candidates, 6);
        // Tier 2 drops `same_size_mid_diff.jpg`, leaving 3 (64 KB) + 2 (80 KB) = 5 candidates.
        assert_eq!(report.tier2_candidates, 5);
        // Tier 3 hashes those 5 survivors and rejects `tier3_a`/`tier3_b`.
        assert_eq!(report.tier3_hashed, 5);

        // Smart keep priority: DCIM/Camera wins over Download/ and */Sent/.
        let group = &report.groups[0];
        let norm = |p: &str| p.replace('\\', "/");
        assert!(group.files[0].suggested_keep);
        assert!(norm(&group.files[0].path).contains("DCIM/Camera"));
        assert_eq!(group.files[0].location_label, "Camera");
        assert!(!group.files[1].suggested_keep);
        assert!(norm(&group.files[1].path).contains("Download"));
        assert!(!group.files[2].suggested_keep);
        assert!(norm(&group.files[2].path).contains("/Sent/"));
    }

    #[test]
    fn honors_keep_priority_order() {
        let rank = |rel: &str| keep_priority_and_label(rel).0;
        assert!(rank("dcim/camera/a.jpg") > rank("dcim/screenshots/a.jpg"));
        assert!(rank("dcim/screenshots/a.jpg") > rank("pictures/a.jpg"));
        assert!(rank("pictures/a.jpg") > rank("documents/a.jpg"));
        assert!(rank("documents/a.jpg") > rank("download/a.jpg"));
        assert!(rank("download/a.jpg") > rank("telegram/telegram images/a.jpg"));
        assert!(
            rank("telegram/telegram images/a.jpg")
                > rank("android/media/com.whatsapp/whatsapp/media/whatsapp images/sent/a.jpg")
        );
        assert!(rank("download/a.jpg") > rank("pictures/sent/a.jpg"));
    }
}
