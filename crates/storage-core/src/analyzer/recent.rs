use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::FsNode;

pub const MAX_DESKTOP_RECENT_FILES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopRecentFile {
    pub path: String,
    pub name: String,
    pub parent_folder: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub extension: Option<String>,
    pub root_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecentHeapItem {
    modified_epoch_ms: u64,
    path: String,
    name: String,
    parent_folder: String,
    size_bytes: u64,
    extension: Option<String>,
    root_path: String,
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

fn is_noise_dir_name(name_lower: &str) -> bool {
    matches!(
        name_lower,
        "$recycle.bin"
            | "system volume information"
            | "windows"
            | "winsxs"
            | "config.msi"
            | "recovery"
            | "msocache"
            | "perflogs"
            | ".cache"
            | ".thumbnails"
            | "thumbnails"
            | "cache"
            | "code cache"
            | "gpucache"
            | "dawn"
            | "shadercache"
            | "node_modules"
            | ".git"
            | "__pycache__"
            | ".trash"
            | "trash"
            | "lost+found"
            | "proc"
            | "sys"
            | "dev"
            | "run"
    )
}

fn is_noise_dir_rel(rel_lower: &str) -> bool {
    rel_lower
        .split('/')
        .any(|seg| !seg.is_empty() && is_noise_dir_name(seg))
        || rel_lower.contains("appdata/local/temp")
        || rel_lower.contains("appdata/local/microsoft/windows/explorer")
        || rel_lower.contains(".local/share/trash")
        || rel_lower.contains(".local/state")
        || rel_lower.contains(".cache/")
}

fn is_noise_file(name_lower: &str, ext_lower: Option<&str>, size_bytes: u64) -> bool {
    if size_bytes == 0 || name_lower.is_empty() {
        return true;
    }
    if matches!(
        name_lower,
        "desktop.ini"
            | "thumbs.db"
            | "ntuser.dat"
            | "usrclass.dat"
            | "pagefile.sys"
            | "hiberfil.sys"
            | "swapfile.sys"
            | ".ds_store"
            | ".nomedia"
    ) {
        return true;
    }
    if name_lower.starts_with(".trashed-")
        || name_lower.starts_with(".pending-")
        || name_lower.starts_with("ntuser.dat")
        || name_lower.starts_with("thumbcache_")
        || name_lower.starts_with("iconcache_")
    {
        return true;
    }
    if matches!(
        ext_lower,
        Some("tmp" | "bak" | "temp" | "swp" | "swo" | "part" | "crdownload" | "etl" | "pf")
    ) {
        return true;
    }
    name_lower.ends_with(".tmp")
        || name_lower.ends_with(".bak")
        || name_lower.ends_with(".swp")
        || name_lower.ends_with('~')
}

fn parent_folder_label(root_path: &Path, entry_path: &Path) -> String {
    let parent = match entry_path.parent() {
        Some(p) => p,
        None => return root_path.to_string_lossy().into_owned(),
    };
    if let Ok(rel) = parent.strip_prefix(root_path) {
        let s = rel.to_string_lossy().replace('\\', "/");
        if s.is_empty() {
            return root_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| root_path.to_string_lossy().into_owned());
        }
        return s;
    }
    parent
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| parent.to_string_lossy().into_owned())
}

fn push_recent_bounded(
    heap: &mut BinaryHeap<Reverse<RecentHeapItem>>,
    item: RecentHeapItem,
    cap: usize,
) {
    if heap.len() < cap {
        heap.push(Reverse(item));
    } else if let Some(oldest) = heap.peek() {
        if item.modified_epoch_ms > oldest.0.modified_epoch_ms {
            heap.pop();
            heap.push(Reverse(item));
        }
    }
}

/// Extracts the top `limit` most recently modified non-noise files from an in-memory `FsNode`
/// scan tree without performing any second disk walk.
pub fn collect_desktop_recent_files(root: &FsNode, limit: usize) -> Vec<DesktopRecentFile> {
    let cap = limit.clamp(1, MAX_DESKTOP_RECENT_FILES);
    if limit == 0 {
        return Vec::new();
    }

    let root_path = Path::new(&root.path);
    let root_str = root.path.clone();
    let mut heap: BinaryHeap<Reverse<RecentHeapItem>> = BinaryHeap::with_capacity(cap + 1);
    let mut stack: Vec<&FsNode> = vec![root];

    while let Some(node) = stack.pop() {
        if node.is_system {
            continue;
        }
        if node.is_dir {
            if node.path != root.path {
                let name_lower = node.name.to_ascii_lowercase();
                if is_noise_dir_name(&name_lower) {
                    continue;
                }
                let rel_lower = Path::new(&node.path)
                    .strip_prefix(root_path)
                    .unwrap_or_else(|_| Path::new(&node.path))
                    .to_string_lossy()
                    .replace('\\', "/")
                    .to_ascii_lowercase();
                if is_noise_dir_rel(&rel_lower) {
                    continue;
                }
            }
            for child in &node.children {
                stack.push(child);
            }
        } else {
            let size_bytes = node.apparent_bytes.max(node.allocated_bytes);
            if node.mtime_epoch == 0 {
                continue;
            }
            let name_lower = node.name.to_ascii_lowercase();
            let ext_lower = node.extension.as_deref().map(str::to_ascii_lowercase);
            if is_noise_file(&name_lower, ext_lower.as_deref(), size_bytes) {
                continue;
            }
            // Skip dotfiles unless they have a clear meaningful extension? Keep obvious noise out.
            if node.name.starts_with('.') {
                continue;
            }
            let entry_path = Path::new(&node.path);
            let rel_lower = entry_path
                .strip_prefix(root_path)
                .unwrap_or(entry_path)
                .to_string_lossy()
                .replace('\\', "/")
                .to_ascii_lowercase();
            if is_noise_dir_rel(&rel_lower) {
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
                    root_path: root_str.clone(),
                },
                cap,
            );
        }
    }

    let mut out: Vec<RecentHeapItem> = heap.into_iter().map(|Reverse(i)| i).collect();
    out.sort_by(|a, b| {
        b.modified_epoch_ms
            .cmp(&a.modified_epoch_ms)
            .then_with(|| a.path.cmp(&b.path))
    });
    out.into_iter()
        .map(|i| DesktopRecentFile {
            path: i.path,
            name: i.name,
            parent_folder: i.parent_folder,
            size_bytes: i.size_bytes,
            modified_epoch_ms: i.modified_epoch_ms,
            extension: i.extension,
            root_path: i.root_path,
        })
        .collect()
}

/// Merges multiple per-root recent file lists, deduplicating by path and returning the newest `limit`.
pub fn merge_desktop_recent_files(
    lists: impl IntoIterator<Item = Vec<DesktopRecentFile>>,
    limit: usize,
) -> Vec<DesktopRecentFile> {
    let mut by_path = std::collections::HashMap::<String, DesktopRecentFile>::new();
    for list in lists {
        for item in list {
            by_path
                .entry(item.path.clone())
                .and_modify(|existing| {
                    if item.modified_epoch_ms > existing.modified_epoch_ms {
                        *existing = item.clone();
                    }
                })
                .or_insert(item);
        }
    }
    let mut merged: Vec<DesktopRecentFile> = by_path.into_values().collect();
    merged.sort_by(|a, b| {
        b.modified_epoch_ms
            .cmp(&a.modified_epoch_ms)
            .then_with(|| a.path.cmp(&b.path))
    });
    merged.truncate(limit.clamp(1, MAX_DESKTOP_RECENT_FILES));
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_node(name: &str, path: &str, size: u64, mtime: u64, ext: Option<&str>) -> FsNode {
        FsNode {
            name: name.to_string(),
            path: path.to_string(),
            is_dir: false,
            allocated_bytes: size,
            apparent_bytes: size,
            file_count: 1,
            dir_count: 0,
            mtime_epoch: mtime,
            extension: ext.map(ToString::to_string),
            is_hidden: false,
            is_system: false,
            children: Vec::new(),
        }
    }

    fn dir_node(name: &str, path: &str, is_system: bool, children: Vec<FsNode>) -> FsNode {
        FsNode {
            name: name.to_string(),
            path: path.to_string(),
            is_dir: true,
            allocated_bytes: 0,
            apparent_bytes: 0,
            file_count: children.len() as u64,
            dir_count: 1,
            mtime_epoch: 100,
            extension: None,
            is_hidden: false,
            is_system,
            children,
        }
    }

    #[test]
    fn desktop_recent_filters_noise_and_sorts_newest_first() {
        let root = dir_node(
            "home",
            "/home/user",
            false,
            vec![
                file_node(
                    "report.pdf",
                    "/home/user/report.pdf",
                    2048,
                    500,
                    Some("pdf"),
                ),
                file_node("empty.txt", "/home/user/empty.txt", 0, 900, Some("txt")),
                file_node("draft.tmp", "/home/user/draft.tmp", 1024, 950, Some("tmp")),
                file_node("notes.bak", "/home/user/notes.bak", 1024, 960, Some("bak")),
                file_node(".bashrc", "/home/user/.bashrc", 512, 970, None),
                file_node("thumbs.db", "/home/user/thumbs.db", 1024, 980, Some("db")),
                dir_node(
                    ".cache",
                    "/home/user/.cache",
                    false,
                    vec![file_node(
                        "a.bin",
                        "/home/user/.cache/a.bin",
                        4096,
                        999,
                        Some("bin"),
                    )],
                ),
                dir_node(
                    "$Recycle.Bin",
                    "/home/user/$Recycle.Bin",
                    false,
                    vec![file_node(
                        "del.mp4",
                        "/home/user/$Recycle.Bin/del.mp4",
                        4096,
                        998,
                        Some("mp4"),
                    )],
                ),
                dir_node(
                    "System Volume Information",
                    "/home/user/System Volume Information",
                    false,
                    vec![file_node(
                        "sys.dat",
                        "/home/user/System Volume Information/sys.dat",
                        4096,
                        997,
                        Some("dat"),
                    )],
                ),
                dir_node(
                    "Documents",
                    "/home/user/Documents",
                    false,
                    vec![file_node(
                        "deck.pptx",
                        "/home/user/Documents/deck.pptx",
                        8192,
                        800,
                        Some("pptx"),
                    )],
                ),
            ],
        );

        let recent = collect_desktop_recent_files(&root, 20);
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].name, "deck.pptx");
        assert_eq!(recent[0].parent_folder, "Documents");
        assert_eq!(recent[1].name, "report.pdf");
    }
}
