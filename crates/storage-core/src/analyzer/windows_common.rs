use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use globset::GlobSet;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetCompressedFileSizeW, GetDiskFreeSpaceW, GetVolumeInformationW, INVALID_FILE_SIZE,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::analyzer::{ExtensionStat, FsNode, ScanProgressCounters};
use crate::error::{Result, StorageError};

pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub const FILE_ATTRIBUTE_SPARSE_FILE: u32 = 0x0000_0200;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
pub const FILE_ATTRIBUTE_COMPRESSED: u32 = 0x0000_0800;
pub const FILE_ATTRIBUTE_OFFLINE: u32 = 0x0000_1000;
pub const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
pub const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

pub const NODE_FLAG_DIR: u16 = 1 << 0;
pub const NODE_FLAG_HIDDEN: u16 = 1 << 1;
pub const NODE_FLAG_SYSTEM: u16 = 1 << 2;
pub const NODE_FLAG_REPARSE: u16 = 1 << 3;
pub const NODE_FLAG_FILE: u16 = 1 << 4;
pub const NODE_FLAG_CLOUD: u16 = 1 << 5;

const WINDOWS_EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
pub const NO_NODE: u32 = u32::MAX;

#[inline]
pub fn is_cloud_placeholder(attrs: u32) -> bool {
    (attrs
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS))
        != 0
}

#[inline]
pub fn is_reparse_point(attrs: u32) -> bool {
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[inline]
pub fn needs_compressed_size_query(attrs: u32) -> bool {
    (attrs & (FILE_ATTRIBUTE_COMPRESSED | FILE_ATTRIBUTE_SPARSE_FILE)) != 0
}

#[inline]
pub fn attrs_to_flags(attrs: u32, is_dir: bool) -> u16 {
    let mut flags = 0u16;
    if is_dir {
        flags |= NODE_FLAG_DIR;
    } else if !is_reparse_point(attrs) {
        flags |= NODE_FLAG_FILE;
    }
    if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
        flags |= NODE_FLAG_HIDDEN;
    }
    if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
        flags |= NODE_FLAG_SYSTEM;
    }
    if is_reparse_point(attrs) {
        flags |= NODE_FLAG_REPARSE;
    }
    if is_cloud_placeholder(attrs) {
        flags |= NODE_FLAG_CLOUD;
    }
    flags
}

#[inline]
pub fn filetime_to_epoch_secs(ft: u64) -> u64 {
    if ft <= WINDOWS_EPOCH_DIFF_100NS {
        0
    } else {
        (ft - WINDOWS_EPOCH_DIFF_100NS) / 10_000_000
    }
}

#[inline]
pub fn round_up_cluster(bytes: u64, cluster_size: u64) -> u64 {
    if bytes == 0 || cluster_size <= 1 {
        return bytes;
    }
    if cluster_size.is_power_of_two() {
        bytes.saturating_add(cluster_size - 1) & !(cluster_size - 1)
    } else {
        bytes.div_ceil(cluster_size).saturating_mul(cluster_size)
    }
}

/// Fast UTF-16LE -> UTF-8 append directly into a contiguous byte arena.
/// Uses a tight ASCII loop and falls back to `char::decode_utf16` only on non-ASCII code units.
/// Returns `(start_offset, byte_len)`.
#[inline]
pub fn push_utf16_as_utf8(arena: &mut Vec<u8>, utf16: &[u16]) -> (u32, u32) {
    let start = arena.len();
    arena.reserve(utf16.len());
    let mut i = 0usize;
    while i < utf16.len() {
        let unit = utf16[i];
        if unit < 0x80 {
            arena.push(unit as u8);
            i += 1;
        } else {
            let mut enc = [0u8; 4];
            for ch in char::decode_utf16(utf16[i..].iter().copied()) {
                let c = ch.unwrap_or(char::REPLACEMENT_CHARACTER);
                let s = c.encode_utf8(&mut enc);
                arena.extend_from_slice(s.as_bytes());
            }
            break;
        }
    }
    let len = arena.len() - start;
    (start as u32, len as u32)
}

#[inline]
pub fn is_dot_or_dotdot_u16(name: &[u16]) -> bool {
    matches!(name, [0x002E] | [0x002E, 0x002E])
}

pub fn strip_verbatim_str(s: &str) -> &str {
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest
    } else {
        s
    }
}

/// Returns uppercase drive letter `A..=Z` if `path` is a Windows drive volume root (`C:\` or `C:`).
pub fn volume_root_drive_letter(path: &Path) -> Option<char> {
    let raw = path.to_string_lossy();
    let s = strip_verbatim_str(&raw);
    let b = s.as_bytes();
    if (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
        || (b.len() == 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/'))
    {
        Some((b[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

pub fn query_volume_fs_and_cluster(drive: char) -> (Option<String>, u64) {
    let root_wide: [u16; 4] = [drive as u16, b':' as u16, b'\\' as u16, 0];
    let mut fs_name_buf = [0u16; 64];
    let ok_vol = unsafe {
        GetVolumeInformationW(
            root_wide.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            fs_name_buf.as_mut_ptr(),
            fs_name_buf.len() as u32,
        )
    };
    let fs_name = if ok_vol != 0 {
        let len = fs_name_buf
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(fs_name_buf.len());
        let s = String::from_utf16_lossy(&fs_name_buf[..len])
            .trim()
            .to_string();
        (!s.is_empty()).then_some(s)
    } else {
        None
    };

    let mut spc: u32 = 0;
    let mut bps: u32 = 0;
    let mut free_clusters: u32 = 0;
    let mut total_clusters: u32 = 0;
    let ok_space = unsafe {
        GetDiskFreeSpaceW(
            root_wide.as_ptr(),
            &mut spc,
            &mut bps,
            &mut free_clusters,
            &mut total_clusters,
        )
    };
    let cluster_size = if ok_space != 0 && spc > 0 && bps > 0 {
        (spc as u64).saturating_mul(bps as u64)
    } else {
        4096
    };
    (fs_name, cluster_size)
}

pub fn query_cluster_size_for_path(path: &Path) -> u64 {
    let raw = path.to_string_lossy();
    let s = strip_verbatim_str(&raw);
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        let (_, cluster) = query_volume_fs_and_cluster((b[0] as char).to_ascii_uppercase());
        return cluster;
    }
    4096
}

pub fn is_process_elevated() -> bool {
    let mut token: HANDLE = std::ptr::null_mut();
    let ok_open = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok_open == 0 || token.is_null() {
        return false;
    }
    let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut ret_len: u32 = 0;
    let ok_info = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elev as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    unsafe {
        CloseHandle(token);
    }
    ok_info != 0 && elev.TokenIsElevated != 0
}

#[inline]
pub fn get_compressed_file_size_wide(
    wide_null: &[u16],
    apparent_len: u64,
    cluster_size: u64,
) -> u64 {
    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(wide_null.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE {
        let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
        if err != 0 {
            return round_up_cluster(apparent_len, cluster_size);
        }
    }
    ((high as u64) << 32) | (low as u64)
}

pub fn check_cancelled(progress: Option<&ScanProgressCounters>) -> bool {
    progress.is_some_and(|p| p.cancelled.load(Ordering::Relaxed))
}

pub fn cancelled_error() -> StorageError {
    StorageError::AuthCancelled("scan cancelled".to_string())
}

/// Worker-local progress accumulator that flushes to shared atomics infrequently
/// to eliminate cross-core cache-line bouncing.
pub struct WorkerProgress<'a> {
    shared: Option<&'a ScanProgressCounters>,
    files: u64,
    entries: u64,
    bytes: u64,
    pending_entries: u32,
    last_flush: Instant,
}

impl<'a> WorkerProgress<'a> {
    pub fn new(shared: Option<&'a ScanProgressCounters>) -> Self {
        Self {
            shared,
            files: 0,
            entries: 0,
            bytes: 0,
            pending_entries: 0,
            last_flush: Instant::now(),
        }
    }

    #[inline]
    pub fn add_dir(&mut self) {
        if self.shared.is_none() {
            return;
        }
        self.entries += 1;
        self.pending_entries += 1;
        if self.pending_entries >= 512 {
            self.flush_if_needed(false);
        }
    }

    #[inline]
    pub fn add_file(&mut self, is_regular_file: bool, alloc_bytes: u64) {
        if self.shared.is_none() {
            return;
        }
        if is_regular_file {
            self.files += 1;
        }
        self.entries += 1;
        self.bytes = self.bytes.saturating_add(alloc_bytes);
        self.pending_entries += 1;
        if self.pending_entries >= 1024 {
            self.flush_if_needed(false);
        }
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.shared
            .is_some_and(|p| p.cancelled.load(Ordering::Relaxed))
    }

    pub fn flush_if_needed(&mut self, force: bool) {
        let Some(p) = self.shared else {
            return;
        };
        if self.pending_entries == 0 {
            return;
        }
        if force || self.pending_entries >= 1024 || self.last_flush.elapsed().as_millis() >= 64 {
            if self.files > 0 {
                p.files_seen.fetch_add(self.files, Ordering::Relaxed);
                self.files = 0;
            }
            if self.entries > 0 {
                p.entries_seen.fetch_add(self.entries, Ordering::Relaxed);
                self.entries = 0;
            }
            if self.bytes > 0 {
                p.bytes_seen.fetch_add(self.bytes, Ordering::Relaxed);
                self.bytes = 0;
            }
            self.pending_entries = 0;
            self.last_flush = Instant::now();
        }
    }
}

impl Drop for WorkerProgress<'_> {
    fn drop(&mut self) {
        self.flush_if_needed(true);
    }
}

/// Compact 48-byte node stored in worker-local flat arenas.
#[derive(Clone, Copy)]
pub struct LocalNode {
    pub parent_worker: u16,
    pub flags: u16,
    pub parent_local: u32,
    pub name_off: u32,
    pub name_len: u32,
    pub allocated_bytes: u64,
    pub apparent_bytes: u64,
    pub mtime_epoch: u64,
}

pub struct LocalArena {
    pub nodes: Vec<LocalNode>,
    pub names: Vec<u8>,
    pub skipped_count: u64,
    pub skipped_paths: Vec<String>,
}

impl LocalArena {
    pub fn with_capacity(nodes_cap: usize, names_cap: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(nodes_cap),
            names: Vec::with_capacity(names_cap),
            skipped_count: 0,
            skipped_paths: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn push_node(
        &mut self,
        parent_worker: u16,
        parent_local: u32,
        name_utf16: &[u16],
        flags: u16,
        allocated_bytes: u64,
        apparent_bytes: u64,
        mtime_epoch: u64,
    ) -> u32 {
        let (name_off, name_len) = push_utf16_as_utf8(&mut self.names, name_utf16);
        let idx = self.nodes.len() as u32;
        self.nodes.push(LocalNode {
            parent_worker,
            flags,
            parent_local,
            name_off,
            name_len,
            allocated_bytes,
            apparent_bytes,
            mtime_epoch,
        });
        idx
    }

    #[inline]
    pub fn push_skip_u16(&mut self, wide_path: &[u16]) {
        self.skipped_count += 1;
        if self.skipped_paths.len() < 50 {
            let trimmed = strip_verbatim_u16(wide_path);
            self.skipped_paths.push(String::from_utf16_lossy(trimmed));
        }
    }
}

#[inline]
pub fn strip_verbatim_u16(wide: &[u16]) -> &[u16] {
    // Remove trailing NUL if present
    let w = if wide.last() == Some(&0) {
        &wide[..wide.len() - 1]
    } else {
        wide
    };
    // "\\?\" = [92, 92, 63, 92]
    if w.len() >= 4 && w[0] == 92 && w[1] == 92 && w[2] == 63 && w[3] == 92 {
        &w[4..]
    } else {
        w
    }
}

#[inline]
pub fn is_excluded_name_or_rel(globset: Option<&GlobSet>, rel_path: &str, name: &str) -> bool {
    let Some(gs) = globset else {
        return false;
    };
    gs.is_match(rel_path) || gs.is_match(name)
}

pub struct MaterializeStats {
    pub tree: FsNode,
    pub extensions: Vec<ExtensionStat>,
    pub skipped_count: u64,
    pub skipped_paths: Vec<String>,
}

const COMPOUND_TAR_EXTS: &[&str] = &[
    "tar.zst", "tar.gz", "tar.xz", "tar.bz2", "tar.lz4", "tar.lz", "tar.z",
];

/// Zero-intermediate-allocation Windows extension extractor matching `analyzer::extract_extension` semantics.
/// Avoids lowercasing the whole filename and avoids `format!(".{compound}")` allocations.
#[inline]
pub fn fast_extract_extension(file_name: &str) -> Option<String> {
    if file_name.is_empty() || file_name == "." || file_name == ".." {
        return None;
    }
    let trimmed = file_name.strip_prefix('.').unwrap_or(file_name);
    let bytes = trimmed.as_bytes();
    let dot_pos = bytes.iter().rposition(|&b| b == b'.')?;
    if dot_pos + 1 >= bytes.len() {
        return None;
    }
    // Check compound tar extensions only when there is a second dot preceding the last dot
    if bytes[..dot_pos].contains(&b'.') {
        for &compound in COMPOUND_TAR_EXTS {
            let need = compound.len() + 1;
            if bytes.len() > need && bytes[bytes.len() - need] == b'.' {
                let tail = &bytes[bytes.len() - compound.len()..];
                if tail.eq_ignore_ascii_case(compound.as_bytes()) {
                    return Some(compound.to_string());
                }
            }
        }
    }
    let ext = &trimmed[dot_pos + 1..];
    if ext.bytes().all(|b| !b.is_ascii_uppercase()) {
        Some(ext.to_string())
    } else {
        Some(ext.to_ascii_lowercase())
    }
}

/// Flattens worker-local arenas into an intrusive `first_child` / `next_sibling` linked list
/// and constructs the exact Foldblock `FsNode` tree + `ExtensionStat` list in a single
/// iterative post-order pass (zero recursion, zero per-directory `Vec<usize>` heap allocs).
pub fn materialize_from_local_arenas(
    arenas: Vec<LocalArena>,
    root_path: &str,
    root_name: &str,
    apparent_size_sort: bool,
    cancelled: Option<&AtomicBool>,
) -> Result<MaterializeStats> {
    let mut base_offsets = Vec::with_capacity(arenas.len());
    let mut total_nodes: usize = 0;
    let mut skipped_count: u64 = 0;
    let mut skipped_paths: Vec<String> = Vec::new();
    for a in &arenas {
        base_offsets.push(total_nodes as u32);
        total_nodes += a.nodes.len();
        skipped_count += a.skipped_count;
        if skipped_paths.len() < 50 {
            let take = (50 - skipped_paths.len()).min(a.skipped_paths.len());
            skipped_paths.extend(a.skipped_paths[..take].iter().cloned());
        }
    }

    if total_nodes == 0 {
        return Ok(MaterializeStats {
            tree: FsNode {
                name: root_name.to_string(),
                path: root_path.to_string(),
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
            },
            extensions: Vec::new(),
            skipped_count,
            skipped_paths,
        });
    }

    let mut first_child = vec![NO_NODE; total_nodes];
    let mut next_sibling = vec![NO_NODE; total_nodes];

    // Build intrusive linked list in reverse so we preserve natural order when popped.
    for (w_idx, arena) in arenas.iter().enumerate() {
        let base = base_offsets[w_idx];
        for (l_idx, node) in arena.nodes.iter().enumerate() {
            if node.parent_local == NO_NODE {
                continue;
            }
            let global_idx = base + l_idx as u32;
            let p_base = base_offsets[node.parent_worker as usize];
            let p_global = (p_base + node.parent_local) as usize;
            next_sibling[global_idx as usize] = first_child[p_global];
            first_child[p_global] = global_idx;
        }
    }

    // Build lookup array from global index -> (worker_idx, local_idx) via binary-free range mapping.
    // Since arenas are small (<= 64 workers), linear scan in helper is < 5ns or cache-resident.
    let get_node = |g_idx: u32| -> (&LocalNode, &str) {
        let mut w = 0usize;
        while w + 1 < base_offsets.len() && base_offsets[w + 1] <= g_idx {
            w += 1;
        }
        let local = (g_idx - base_offsets[w]) as usize;
        let a = &arenas[w];
        let n = &a.nodes[local];
        let s = unsafe {
            std::str::from_utf8_unchecked(
                &a.names[n.name_off as usize..(n.name_off + n.name_len) as usize],
            )
        };
        (n, s)
    };

    let mut ext_map: HashMap<String, (u64, u64, u64)> = HashMap::with_capacity(512);
    let mut ext_scratch = String::with_capacity(32);
    let mut child_buf: Vec<FsNode> = Vec::with_capacity(4096);
    let mut path_buf = String::with_capacity(512);
    // Stack entry: (global_idx, visited, child_buf_mark, path_buf_mark)
    let mut stack: Vec<(u32, bool, usize, usize)> = Vec::with_capacity(1024);
    stack.push((0, false, 0, 0));

    let mut iter_count: u32 = 0;

    while let Some((g_idx, visited, child_mark, path_mark)) = stack.pop() {
        iter_count = iter_count.wrapping_add(1);
        if (iter_count & 0x3FFF) == 0 && cancelled.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(cancelled_error());
        }

        let (node, raw_name) = get_node(g_idx);
        let is_root = g_idx == 0;
        let name_str = if is_root { root_name } else { raw_name };
        let is_dir = (node.flags & NODE_FLAG_DIR) != 0;
        let is_hidden = (node.flags & NODE_FLAG_HIDDEN) != 0;
        let is_system = (node.flags & NODE_FLAG_SYSTEM) != 0;
        let is_file = (node.flags & NODE_FLAG_FILE) != 0;

        if !visited {
            let p_mark = path_buf.len();
            if is_root {
                path_buf.push_str(root_path);
            } else {
                if !path_buf.ends_with('\\') {
                    path_buf.push('\\');
                }
                path_buf.push_str(name_str);
            }

            let fc = first_child[g_idx as usize];
            if fc == NO_NODE {
                let ext = if is_file {
                    fast_extract_extension(name_str)
                } else {
                    None
                };
                if is_file {
                    let key_ref = if let Some(e) = ext.as_deref() {
                        ext_scratch.clear();
                        ext_scratch.push('.');
                        ext_scratch.push_str(e);
                        ext_scratch.as_str()
                    } else {
                        "<no-ext>"
                    };
                    if let Some(entry) = ext_map.get_mut(key_ref) {
                        entry.0 = entry.0.saturating_add(node.allocated_bytes);
                        entry.1 = entry.1.saturating_add(node.apparent_bytes);
                        entry.2 = entry.2.saturating_add(1);
                    } else {
                        ext_map.insert(
                            key_ref.to_string(),
                            (node.allocated_bytes, node.apparent_bytes, 1),
                        );
                    }
                }

                let fs_node = FsNode {
                    name: name_str.to_string(),
                    path: path_buf.clone(),
                    is_dir,
                    allocated_bytes: node.allocated_bytes,
                    apparent_bytes: node.apparent_bytes,
                    file_count: u64::from(is_file),
                    dir_count: 0,
                    mtime_epoch: node.mtime_epoch,
                    extension: ext,
                    is_hidden,
                    is_system,
                    children: Vec::new(),
                };
                path_buf.truncate(p_mark);
                child_buf.push(fs_node);
            } else {
                let c_mark = child_buf.len();
                stack.push((g_idx, true, c_mark, p_mark));
                let mut cur = fc;
                while cur != NO_NODE {
                    stack.push((cur, false, 0, 0));
                    cur = next_sibling[cur as usize];
                }
            }
        } else {
            let mut alloc = node.allocated_bytes;
            let mut apparent = node.apparent_bytes;
            let mut files = u64::from(is_file);
            let mut dirs = 0u64;
            let mut mtime = node.mtime_epoch;

            let n_children = child_buf.len() - child_mark;
            let mut children = Vec::with_capacity(n_children);
            for child in child_buf.drain(child_mark..) {
                alloc = alloc.saturating_add(child.allocated_bytes);
                apparent = apparent.saturating_add(child.apparent_bytes);
                files = files.saturating_add(child.file_count);
                dirs = dirs.saturating_add(child.dir_count);
                if child.is_dir {
                    dirs = dirs.saturating_add(1);
                }
                if child.mtime_epoch > mtime {
                    mtime = child.mtime_epoch;
                }
                children.push(child);
            }

            let fs_node = FsNode {
                name: name_str.to_string(),
                path: path_buf.clone(),
                is_dir,
                allocated_bytes: alloc,
                apparent_bytes: apparent,
                file_count: files,
                dir_count: dirs,
                mtime_epoch: mtime,
                extension: None,
                is_hidden,
                is_system,
                children,
            };
            path_buf.truncate(path_mark);
            child_buf.push(fs_node);
        }
    }

    let root_node = child_buf.pop().unwrap_or(FsNode {
        name: root_name.to_string(),
        path: root_path.to_string(),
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
    });

    let extensions = finalize_extension_stats(ext_map, &root_node, apparent_size_sort);

    Ok(MaterializeStats {
        tree: root_node,
        extensions,
        skipped_count,
        skipped_paths,
    })
}

pub fn finalize_extension_stats(
    map: HashMap<String, (u64, u64, u64)>,
    root_node: &FsNode,
    apparent_size: bool,
) -> Vec<ExtensionStat> {
    let denom = if apparent_size {
        root_node.apparent_bytes
    } else {
        root_node.allocated_bytes
    };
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
        rhs.cmp(&lhs).then_with(|| a.extension.cmp(&b.extension))
    });
    stats
}

/// Fast single-pass UTF-16 -> lowercase ASCII / UTF-8 path prefix helper for `\\?\` paths.
pub fn to_wide_verbatim_path(clean_path: &str) -> Vec<u16> {
    let mut out = Vec::with_capacity(clean_path.len() + 8);
    if !clean_path.starts_with(r"\\?\") {
        if let Some(unc_rest) = clean_path.strip_prefix(r"\\") {
            out.extend(r"\\?\UNC\".encode_utf16());
            out.extend(unc_rest.encode_utf16());
        } else {
            out.extend(r"\\?\".encode_utf16());
            out.extend(clean_path.encode_utf16());
        }
    } else {
        out.extend(clean_path.encode_utf16());
    }
    out
}

/// Converts a clean Windows path (e.g. `C:\` or `C:\Users`) to NT object namespace (`\??\C:\`).
pub fn to_nt_object_path_u16(clean_path: &str) -> Vec<u16> {
    let s = strip_verbatim_str(clean_path);
    let mut out = Vec::with_capacity(s.len() + 10);
    if let Some(unc_rest) = s.strip_prefix(r"\\") {
        out.extend(r"\??\UNC\".encode_utf16());
        out.extend(unc_rest.encode_utf16());
    } else {
        out.extend(r"\??\".encode_utf16());
        out.extend(s.encode_utf16());
    }
    // Drive roots in NT namespace MUST keep trailing backslash (\??\C:\), else it opens the volume device.
    if out.len() == 6 && out[5] == b':' as u16 {
        out.push(b'\\' as u16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_extract_extension_matches_core_semantics() {
        let cases = [
            "",
            ".",
            "..",
            ".gitignore",
            "README",
            "notes.v1.TXT",
            "pkg.tar.zst",
            "BACKUP.TAR.GZ",
            "other.zst",
            "trailing.",
            ".tar.gz",
            "a.tar.gz",
        ];
        for c in cases {
            assert_eq!(
                fast_extract_extension(c),
                crate::analyzer::extract_extension(c),
                "mismatch for input `{c}`"
            );
        }
    }
}
