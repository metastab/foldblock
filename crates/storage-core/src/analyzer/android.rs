use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Instant;

use globset::GlobSet;
use serde::{Deserialize, Serialize};

use crate::analyzer::{
    compute_extensions, extract_extension, AnalyzeSort, ExtensionStat, FsNode, ScanProgressCounters,
};
use crate::error::Result;
use crate::platform::android::is_restricted_android_path;

const MAX_SCAN_DEPTH: usize = 64;
const MAX_SCAN_NODES: usize = 250_000;
const MAX_SKIPPED_RECORDED: usize = 100;
const MAX_RECENT_FILES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidRecentFile {
    pub path: String,
    pub name: String,
    pub parent_folder: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub extension: Option<String>,
}

pub struct AndroidScanOutcome {
    pub tree: FsNode,
    pub extensions: Vec<ExtensionStat>,
    pub recent_files: Vec<AndroidRecentFile>,
    pub skipped_count: u64,
    pub skipped_paths: Vec<String>,
    pub elapsed_ms: u64,
    pub scan_backend: String,
    pub fallback_reason: Option<String>,
}

struct ArenaNode {
    name: String,
    path: PathBuf,
    is_dir: bool,
    is_restricted: bool,
    is_hidden: bool,
    allocated_bytes: u64,
    apparent_bytes: u64,
    file_count: u64,
    dir_count: u64,
    mtime_epoch: u64,
    extension: Option<String>,
    children: Vec<usize>,
}

impl ArenaNode {
    fn is_system_or_restricted(&self) -> bool {
        self.is_restricted
    }
}

fn meta_mtime_secs(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn meta_mtime_millis(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Filters out noise entries from the Overview `Recent` carousel.
/// Excludes dotfiles, files inside any hidden dot-directory, cache directories,
/// temp/log/backup/`.nomedia` files, and zero-byte entries.
pub fn is_recent_noise(rel_lower: &str, name_lower: &str, size_bytes: u64) -> bool {
    if size_bytes == 0 || name_lower.is_empty() {
        return true;
    }
    if name_lower.starts_with('.') {
        return true;
    }
    if rel_lower
        .split('/')
        .any(|seg| !seg.is_empty() && (seg.starts_with('.') || seg == "cache"))
    {
        return true;
    }
    if name_lower == ".nomedia"
        || name_lower.ends_with(".tmp")
        || name_lower.ends_with(".temp")
        || name_lower.ends_with(".log")
        || name_lower.ends_with(".bak")
        || name_lower.ends_with(".nomedia")
    {
        return true;
    }
    false
}

fn parent_folder_label(root: &Path, entry_path: &Path) -> String {
    let rel_parent = entry_path
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();
    if rel_parent.is_empty() {
        "Shared Storage".to_string()
    } else {
        rel_parent
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecentHeapItem {
    modified_epoch_ms: u64,
    path: String,
    name: String,
    parent_folder: String,
    size_bytes: u64,
    extension: Option<String>,
}

impl Ord for RecentHeapItem {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.modified_epoch_ms
            .cmp(&other.modified_epoch_ms)
            .then_with(|| self.path.cmp(&other.path))
    }
}

impl PartialOrd for RecentHeapItem {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn push_recent_bounded(heap: &mut BinaryHeap<Reverse<RecentHeapItem>>, item: RecentHeapItem) {
    if heap.len() < MAX_RECENT_FILES {
        heap.push(Reverse(item));
    } else if let Some(oldest) = heap.peek() {
        if item.modified_epoch_ms > oldest.0.modified_epoch_ms {
            heap.pop();
            heap.push(Reverse(item));
        }
    }
}

fn finalize_recent_heap(heap: BinaryHeap<Reverse<RecentHeapItem>>) -> Vec<AndroidRecentFile> {
    let mut out: Vec<RecentHeapItem> = heap.into_iter().map(|Reverse(i)| i).collect();
    out.sort_by(|a, b| {
        b.modified_epoch_ms
            .cmp(&a.modified_epoch_ms)
            .then_with(|| a.path.cmp(&b.path))
    });
    out.into_iter()
        .map(|i| AndroidRecentFile {
            path: i.path,
            name: i.name,
            parent_folder: i.parent_folder,
            size_bytes: i.size_bytes,
            modified_epoch_ms: i.modified_epoch_ms,
            extension: i.extension,
        })
        .collect()
}

/// Extracts the top `limit` most recently modified public files from an in-memory `FsNode` tree
/// without performing any additional disk walk.
pub fn collect_recent_files_from_tree(root: &FsNode, limit: usize) -> Vec<AndroidRecentFile> {
    if limit == 0 {
        return Vec::new();
    }
    let root_path = Path::new(&root.path);
    let mut heap: BinaryHeap<Reverse<RecentHeapItem>> = BinaryHeap::new();
    let mut stack: Vec<&FsNode> = vec![root];

    while let Some(node) = stack.pop() {
        if node.is_system {
            continue;
        }
        if node.is_dir {
            let rel_lower = Path::new(&node.path)
                .strip_prefix(root_path)
                .unwrap_or_else(|_| Path::new(&node.path))
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            if rel_lower.ends_with("/.thumbnails") || rel_lower == ".thumbnails" {
                continue;
            }
            for child in &node.children {
                stack.push(child);
            }
        } else {
            let entry_path = Path::new(&node.path);
            let rel_lower = entry_path
                .strip_prefix(root_path)
                .unwrap_or(entry_path)
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            let name_lower = node.name.to_ascii_lowercase();
            let size_bytes = node.apparent_bytes.max(node.allocated_bytes);
            if is_recent_noise(&rel_lower, &name_lower, size_bytes) || node.mtime_epoch == 0 {
                continue;
            }
            push_recent_bounded(
                &mut heap,
                RecentHeapItem {
                    modified_epoch_ms: node.mtime_epoch.saturating_mul(1000),
                    path: node.path.clone(),
                    name: node.name.clone(),
                    parent_folder: parent_folder_label(root_path, entry_path),
                    size_bytes,
                    extension: node.extension.clone(),
                },
            );
        }
    }

    let mut out = finalize_recent_heap(heap);
    out.truncate(limit);
    out
}

#[cfg(unix)]
fn meta_allocated_bytes(meta: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    meta.blocks().saturating_mul(512)
}

#[cfg(not(unix))]
fn meta_allocated_bytes(meta: &std::fs::Metadata) -> u64 {
    meta.len()
}

fn is_excluded_path(globset: Option<&GlobSet>, rel_path: &Path, name: &str) -> bool {
    let Some(gs) = globset else {
        return false;
    };
    gs.is_match(rel_path) || gs.is_match(name)
}

/// Bounded iterative POSIX directory walker tailored for Android FUSE/sdcardfs storage.
///
/// - Checks `is_restricted_android_path` BEFORE opening directories to avoid wasted `EACCES` syscalls.
/// - Emits calm placeholder nodes (`is_restricted = true`, size `0`) so the UI renders `Restricted` / `—`.
/// - Checks `progress.is_cancelled()` during traversal for responsive cancellation on backgrounding.
pub fn run_android_scan(
    canonical_root: &Path,
    root_name: &str,
    root_mtime: u64,
    globset: Option<GlobSet>,
    apparent_size: bool,
    progress: Option<&ScanProgressCounters>,
) -> Result<AndroidScanOutcome> {
    let started = Instant::now();
    let mut skipped_count = 0u64;
    let mut skipped_paths: Vec<String> = Vec::new();
    let mut recent_heap: BinaryHeap<Reverse<RecentHeapItem>> = BinaryHeap::new();
    let mut cancelled = false;

    let mut arena = vec![ArenaNode {
        name: root_name.to_string(),
        path: canonical_root.to_path_buf(),
        is_dir: true,
        is_restricted: is_restricted_android_path(canonical_root),
        is_hidden: root_name.starts_with('.'),
        allocated_bytes: 0,
        apparent_bytes: 0,
        file_count: 0,
        dir_count: 0,
        mtime_epoch: root_mtime,
        extension: None,
        children: Vec::new(),
    }];

    // Only recurse when the scan root itself is not hard-restricted.
    if !arena[0].is_restricted {
        let mut stack: Vec<(usize, usize)> = vec![(0, 0)];

        while let Some((dir_idx, depth)) = stack.pop() {
            if progress.is_some_and(ScanProgressCounters::is_cancelled) {
                cancelled = true;
                break;
            }
            if arena.len() >= MAX_SCAN_NODES {
                break;
            }
            if depth >= MAX_SCAN_DEPTH {
                skipped_count += 1;
                if skipped_paths.len() < MAX_SKIPPED_RECORDED {
                    skipped_paths.push(arena[dir_idx].path.display().to_string());
                }
                continue;
            }

            let dir_path = arena[dir_idx].path.clone();
            let rd = match std::fs::read_dir(&dir_path) {
                Ok(rd) => rd,
                Err(_) => {
                    skipped_count += 1;
                    if skipped_paths.len() < MAX_SKIPPED_RECORDED {
                        skipped_paths.push(dir_path.display().to_string());
                    }
                    continue;
                }
            };

            let mut subdirs_to_visit: Vec<(usize, usize)> = Vec::new();
            for entry_res in rd {
                if progress.is_some_and(ScanProgressCounters::is_cancelled) {
                    cancelled = true;
                    break;
                }
                if arena.len() >= MAX_SCAN_NODES {
                    break;
                }
                let entry = match entry_res {
                    Ok(e) => e,
                    Err(_) => {
                        skipped_count += 1;
                        continue;
                    }
                };
                let entry_path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                let rel = entry_path
                    .strip_prefix(canonical_root)
                    .unwrap_or(&entry_path);

                if is_excluded_path(globset.as_ref(), rel, &name) {
                    continue;
                }

                // Hard-skip BEFORE calling stat/read_dir on restricted Android paths.
                if is_restricted_android_path(&entry_path) {
                    let restricted_idx = arena.len();
                    arena.push(ArenaNode {
                        name,
                        path: entry_path.clone(),
                        is_dir: true,
                        is_restricted: true,
                        is_hidden: false,
                        allocated_bytes: 0,
                        apparent_bytes: 0,
                        file_count: 0,
                        dir_count: 0,
                        mtime_epoch: 0,
                        extension: None,
                        children: Vec::new(),
                    });
                    arena[dir_idx].children.push(restricted_idx);
                    skipped_count += 1;
                    if skipped_paths.len() < MAX_SKIPPED_RECORDED {
                        skipped_paths.push(entry_path.display().to_string());
                    }
                    continue;
                }

                let meta = match std::fs::symlink_metadata(&entry_path) {
                    Ok(m) => m,
                    Err(_) => {
                        skipped_count += 1;
                        if skipped_paths.len() < MAX_SKIPPED_RECORDED {
                            skipped_paths.push(entry_path.display().to_string());
                        }
                        continue;
                    }
                };

                let ft = meta.file_type();
                if ft.is_symlink() {
                    continue;
                }

                let is_dir = ft.is_dir();
                let is_hidden = name.starts_with('.');
                let (alloc, apparent, file_count, ext) = if is_dir {
                    if let Some(p) = progress {
                        p.entries_seen.fetch_add(1, Ordering::Relaxed);
                    }
                    (0, 0, 0, None)
                } else if ft.is_file() {
                    let apparent = meta.len();
                    let alloc = meta_allocated_bytes(&meta);
                    let ext = extract_extension(&name);
                    if let Some(p) = progress {
                        p.files_seen.fetch_add(1, Ordering::Relaxed);
                        p.entries_seen.fetch_add(1, Ordering::Relaxed);
                        p.bytes_seen.fetch_add(
                            if apparent_size { apparent } else { alloc },
                            Ordering::Relaxed,
                        );
                    }
                    let rel_lower = rel
                        .to_string_lossy()
                        .replace('\\', "/")
                        .to_ascii_lowercase();
                    let name_lower = name.to_ascii_lowercase();
                    let mtime_ms = meta_mtime_millis(&meta);
                    let display_size = apparent.max(alloc);
                    if !is_recent_noise(&rel_lower, &name_lower, display_size) && mtime_ms > 0 {
                        push_recent_bounded(
                            &mut recent_heap,
                            RecentHeapItem {
                                modified_epoch_ms: mtime_ms,
                                path: entry_path.to_string_lossy().into_owned(),
                                name: name.clone(),
                                parent_folder: parent_folder_label(canonical_root, &entry_path),
                                size_bytes: display_size,
                                extension: ext.clone(),
                            },
                        );
                    }
                    (alloc, apparent, 1, ext)
                } else {
                    continue;
                };

                let child_idx = arena.len();
                arena.push(ArenaNode {
                    name,
                    path: entry_path,
                    is_dir,
                    is_restricted: false,
                    is_hidden,
                    allocated_bytes: alloc,
                    apparent_bytes: apparent,
                    file_count,
                    dir_count: 0,
                    mtime_epoch: meta_mtime_secs(&meta),
                    extension: ext,
                    children: Vec::new(),
                });
                arena[dir_idx].children.push(child_idx);
                if is_dir {
                    subdirs_to_visit.push((child_idx, depth + 1));
                }
            }

            if cancelled {
                break;
            }
            for sub in subdirs_to_visit {
                stack.push(sub);
            }
        }
    }

    let tree = finalize_android_tree(&arena, 0);
    let extensions = compute_extensions(&tree, apparent_size, AnalyzeSort::Size, false, None);
    let recent_files = finalize_recent_heap(recent_heap);
    let fallback_reason = if cancelled {
        Some("Scan cancelled before completion".to_string())
    } else if arena.len() >= MAX_SCAN_NODES {
        Some(format!(
            "Scan reached safety limit of {MAX_SCAN_NODES} entries"
        ))
    } else {
        None
    };

    Ok(AndroidScanOutcome {
        tree,
        extensions,
        recent_files,
        skipped_count,
        skipped_paths,
        elapsed_ms: started.elapsed().as_millis() as u64,
        scan_backend: "android_posix".to_string(),
        fallback_reason,
    })
}

fn finalize_android_tree(arena: &[ArenaNode], root_idx: usize) -> FsNode {
    let mut built: Vec<Option<FsNode>> = vec![None; arena.len()];
    let mut stack: Vec<(usize, bool)> = vec![(root_idx, false)];

    while let Some((idx, visited)) = stack.pop() {
        let n = &arena[idx];
        if visited || n.children.is_empty() {
            let mut children = Vec::with_capacity(n.children.len());
            let mut alloc = n.allocated_bytes;
            let mut apparent = n.apparent_bytes;
            let mut files = n.file_count;
            let mut dirs = n.dir_count;
            let mut mtime = n.mtime_epoch;

            for &child_idx in &n.children {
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
                name: n.name.clone(),
                path: n.path.to_string_lossy().into_owned(),
                is_dir: n.is_dir,
                allocated_bytes: alloc,
                apparent_bytes: apparent,
                file_count: files,
                dir_count: dirs,
                mtime_epoch: mtime,
                extension: n.extension.clone(),
                is_hidden: n.is_hidden,
                is_system: n.is_system_or_restricted(),
                children,
            });
        } else {
            stack.push((idx, true));
            for &child_idx in n.children.iter().rev() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_tree_and_supports_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("DCIM")).unwrap();
        std::fs::write(tmp.path().join("DCIM/photo.jpg"), vec![0u8; 4096]).unwrap();
        std::fs::write(tmp.path().join("notes.txt"), b"hello android").unwrap();

        let counters = ScanProgressCounters::default();
        let outcome = run_android_scan(tmp.path(), "root", 0, None, true, Some(&counters)).unwrap();
        assert_eq!(outcome.scan_backend, "android_posix");
        assert_eq!(outcome.tree.file_count, 2);
        assert_eq!(outcome.tree.apparent_bytes, 4096 + 13);
        assert!(outcome.fallback_reason.is_none());

        // Pre-cancelled scan terminates immediately without descending.
        let cancelled = ScanProgressCounters::default();
        cancelled.cancel();
        let early = run_android_scan(tmp.path(), "root", 0, None, true, Some(&cancelled)).unwrap();
        assert_eq!(early.tree.file_count, 0);
        assert!(early
            .fallback_reason
            .as_deref()
            .unwrap()
            .contains("cancelled"));
    }

    #[test]
    fn recent_files_filters_noise_and_keeps_valid_entries() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("DCIM/.thumbnails")).unwrap();
        std::fs::create_dir_all(tmp.path().join("App/cache")).unwrap();
        std::fs::create_dir_all(tmp.path().join("App/Cache")).unwrap();
        std::fs::create_dir_all(tmp.path().join("App/.cache")).unwrap();
        std::fs::create_dir_all(tmp.path().join(".hiddenDir")).unwrap();
        std::fs::create_dir_all(tmp.path().join("Download")).unwrap();
        std::fs::write(tmp.path().join("DCIM/.thumbnails/t1.jpg"), b"thumb").unwrap();
        std::fs::write(tmp.path().join("App/cache/c1.bin"), b"cache").unwrap();
        std::fs::write(tmp.path().join("App/Cache/c2.bin"), b"cache2").unwrap();
        std::fs::write(tmp.path().join("App/.cache/c3.bin"), b"cache3").unwrap();
        std::fs::write(tmp.path().join(".hiddenDir/secret.png"), b"hidden").unwrap();
        std::fs::write(tmp.path().join("Download/.dotfile.txt"), b"dot").unwrap();
        std::fs::write(tmp.path().join("Download/.nomedia"), b"nm").unwrap();
        std::fs::write(tmp.path().join("Download/.trashed-123-a.jpg"), b"trashed").unwrap();
        std::fs::write(tmp.path().join("Download/.pending-456-b.mp4"), b"pending").unwrap();
        std::fs::write(tmp.path().join("Download/empty.txt"), b"").unwrap();
        std::fs::write(tmp.path().join("Download/cache.tmp"), b"temp").unwrap();
        std::fs::write(tmp.path().join("Download/work.temp"), b"temp2").unwrap();
        std::fs::write(tmp.path().join("Download/app.log"), b"log").unwrap();
        std::fs::write(tmp.path().join("Download/old.bak"), b"bak").unwrap();
        std::fs::write(tmp.path().join("Download/notes.nomedia"), b"nm2").unwrap();
        std::fs::write(tmp.path().join("Download/report.pdf"), b"%PDF-1.4").unwrap();
        std::fs::write(tmp.path().join("DCIM/photo.jpg"), vec![1u8; 1024]).unwrap();

        let outcome = run_android_scan(tmp.path(), "root", 0, None, true, None).unwrap();
        let names: Vec<&str> = outcome
            .recent_files
            .iter()
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"report.pdf"));
        assert!(names.contains(&"photo.jpg"));
        let report_item = outcome
            .recent_files
            .iter()
            .find(|r| r.name == "report.pdf")
            .unwrap();
        assert_eq!(report_item.parent_folder, "Download");
        assert_eq!(report_item.extension.as_deref(), Some("pdf"));

        let from_tree = collect_recent_files_from_tree(&outcome.tree, 10);
        assert_eq!(from_tree.len(), 2);
    }
}
