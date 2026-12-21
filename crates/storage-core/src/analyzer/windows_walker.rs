use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_deque::{Injector, Steal, Worker};
use globset::GlobSet;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
    FindNextFileW, GetFileInformationByHandleEx, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, OPEN_EXISTING, WIN32_FIND_DATAW,
};

use super::windows_common::{
    attrs_to_flags, cancelled_error, filetime_to_epoch_secs, get_compressed_file_size_wide,
    is_cloud_placeholder, is_dot_or_dotdot_u16, is_excluded_name_or_rel, is_reparse_point,
    materialize_from_local_arenas, needs_compressed_size_query, query_cluster_size_for_path,
    round_up_cluster, to_nt_object_path_u16, to_wide_verbatim_path, LocalArena, MaterializeStats,
    WorkerProgress, FILE_ATTRIBUTE_DIRECTORY, NODE_FLAG_DIR, NO_NODE,
};
use crate::analyzer::ScanProgressCounters;
use crate::error::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkerStrategy {
    /// `FindFirstFileExW` with `FindExInfoBasic` + `FIND_FIRST_EX_LARGE_FETCH`.
    FindFirstBasic,
    /// `CreateFileW` + `GetFileInformationByHandleEx(FileFullDirectoryInfo)` (128 KB buffer).
    HandleExFileFull,
    /// `NtCreateFile` (full `\??\` path) + `NtQueryDirectoryFile(FileDirectoryInformation)`.
    NtDirectDir,
    /// `NtCreateFile` (relative `RootDirectory` handle on local DFS!) + `NtQueryDirectoryFile(FileDirectoryInformation)`.
    NtRelativeDir,
    /// `NtCreateFile` (relative `RootDirectory` handle) + `NtQueryDirectoryFile(FileFullDirectoryInformation)`.
    NtRelativeFull,
    /// `NtCreateFile` (relative `RootDirectory` handle) + `NtQueryDirectoryFile(FileIdBothDirectoryInformation)`.
    NtRelativeIdBoth,
    /// `NtCreateFile` (relative `RootDirectory` handle) + `NtQueryDirectoryFile(FileIdExtdDirectoryInformation)`.
    NtRelativeIdExtd,
}

impl WalkerStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FindFirstBasic => "find_first_basic",
            Self::HandleExFileFull => "handle_ex_full",
            Self::NtDirectDir => "nt_direct_dir",
            Self::NtRelativeDir => "nt_rel_dir",
            Self::NtRelativeFull => "nt_rel_full",
            Self::NtRelativeIdBoth => "nt_rel_id_both",
            Self::NtRelativeIdExtd => "nt_rel_id_extd",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WalkerConfig {
    pub strategy: WalkerStrategy,
    pub num_threads: usize,
    pub dir_buf_bytes: usize,
    /// If true, never invoke `GetCompressedFileSizeW` on compressed/sparse files when `AllocationSize` is available.
    pub trust_allocation_size: bool,
}

impl Default for WalkerConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(8);
        Self {
            strategy: WalkerStrategy::NtRelativeDir,
            num_threads: cores.clamp(4, 16),
            dir_buf_bytes: 256 * 1024,
            trust_allocation_size: true,
        }
    }
}

pub struct WalkerOutput {
    pub stats: MaterializeStats,
    pub enum_ms: u64,
    pub materialize_ms: u64,
}

// ============================================================================
// NT native API bindings (`ntdll.dll`) — strictly Windows-only, zero extra crates
// ============================================================================

const OBJ_CASE_INSENSITIVE: u32 = 0x0000_0040;
const FILE_READ_ATTRIBUTES_NT: u32 = 0x0000_0080;
const SYNCHRONIZE_NT: u32 = 0x0010_0000;
const FILE_LIST_DIR_NT: u32 = 0x0000_0001;
const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x0000_0020;
const FILE_OPEN_FOR_BACKUP_INTENT: u32 = 0x0000_4000;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

const STATUS_NO_MORE_FILES: i32 = 0x8000_0006u32 as i32;
const STATUS_NO_SUCH_FILE: i32 = 0xC000_000Fu32 as i32;

const FILE_DIRECTORY_INFORMATION_CLASS: u32 = 1;
const FILE_FULL_DIR_INFO_CLASS_NT: u32 = 2;
const FILE_ID_BOTH_DIR_INFO_CLASS_NT: u32 = 37;
const FILE_ID_EXTD_DIR_INFO_CLASS_NT: u32 = 60;

const FILE_FULL_DIR_INFO_WIN32_CLASS: i32 = 14; // FileFullDirectoryInfo

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
}

#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: isize,
    object_name: *const UnicodeString,
    attributes: u32,
    security_descriptor: *const c_void,
    security_quality_of_service: *const c_void,
}

#[repr(C)]
struct IoStatusBlock {
    status: i32,
    _pad: u32,
    information: usize,
}

#[link(name = "ntdll")]
extern "system" {
    fn NtOpenFile(
        file_handle: *mut isize,
        desired_access: u32,
        object_attributes: *const ObjectAttributes,
        io_status_block: *mut IoStatusBlock,
        share_access: u32,
        open_options: u32,
    ) -> i32;

    fn NtQueryDirectoryFile(
        file_handle: isize,
        event: isize,
        apc_routine: *const c_void,
        apc_context: *const c_void,
        io_status_block: *mut IoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        file_information_class: u32,
        return_single_entry: u8,
        file_name: *const UnicodeString,
        restart_scan: u8,
    ) -> i32;

    fn NtClose(handle: isize) -> i32;
}

/// Aligned heap buffer (8-byte aligned via `Vec<u64>`) for NT / Win32 directory query calls.
struct AlignedDirBuf {
    words: Vec<u64>,
}

impl AlignedDirBuf {
    fn new(min_bytes: usize) -> Self {
        let len_words = min_bytes.max(4096).div_ceil(8);
        Self {
            words: vec![0u64; len_words],
        }
    }

    #[inline]
    fn as_mut_ptr(&mut self) -> *mut c_void {
        self.words.as_mut_ptr().cast()
    }

    #[inline]
    fn byte_len(&self) -> u32 {
        (self.words.len() * 8) as u32
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast(), self.words.len() * 8) }
    }
}

struct NtDirHandle(isize);

impl Drop for NtDirHandle {
    fn drop(&mut self) {
        if self.0 != 0 && self.0 != -1 {
            unsafe {
                NtClose(self.0);
            }
        }
    }
}

#[inline]
fn nt_open_dir(root_dir: isize, name_u16: &[u16]) -> std::result::Result<NtDirHandle, i32> {
    let byte_len = match u16::try_from(name_u16.len().saturating_mul(2)) {
        Ok(n) if n <= u16::MAX - 2 => n,
        _ => return Err(STATUS_NO_SUCH_FILE),
    };
    let ustr = UnicodeString {
        length: byte_len,
        maximum_length: byte_len,
        buffer: name_u16.as_ptr(),
    };
    let oa = ObjectAttributes {
        length: std::mem::size_of::<ObjectAttributes>() as u32,
        root_directory: root_dir,
        object_name: &ustr,
        attributes: OBJ_CASE_INSENSITIVE,
        security_descriptor: std::ptr::null(),
        security_quality_of_service: std::ptr::null(),
    };
    let mut iosb = IoStatusBlock {
        status: 0,
        _pad: 0,
        information: 0,
    };
    let mut handle: isize = 0;
    // Note: Do NOT pass FILE_OPEN_NO_RECALL on directories with NtCreateFile on NTFS —
    // certain filters reject it with STATUS_INVALID_PARAMETER (0xC000000D).
    // (Reparse-point dirs are already skipped before opening via FILE_ATTRIBUTE_REPARSE_POINT.)
    let status = unsafe {
        NtOpenFile(
            &mut handle,
            FILE_LIST_DIR_NT | FILE_READ_ATTRIBUTES_NT | SYNCHRONIZE_NT,
            &oa,
            &mut iosb,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_DIRECTORY_FILE
                | FILE_SYNCHRONOUS_IO_NONALERT
                | FILE_OPEN_REPARSE_POINT
                | FILE_OPEN_FOR_BACKUP_INTENT,
        )
    };
    if status >= 0 && handle != 0 {
        Ok(NtDirHandle(handle))
    } else {
        Err(status)
    }
}

// Field offsets for NT directory info structs (Windows x64 ABI).
const fn nt_info_offsets(class: u32) -> (usize, usize, usize, usize, usize, usize) {
    // Returns (mtime_off, eof_off, alloc_off, attrs_off, name_len_off, name_off)
    match class {
        FILE_DIRECTORY_INFORMATION_CLASS => (0x18, 0x28, 0x30, 0x38, 0x3C, 0x40),
        FILE_FULL_DIR_INFO_CLASS_NT => (0x18, 0x28, 0x30, 0x38, 0x3C, 0x44),
        FILE_ID_BOTH_DIR_INFO_CLASS_NT => (0x18, 0x28, 0x30, 0x38, 0x3C, 0x68),
        FILE_ID_EXTD_DIR_INFO_CLASS_NT => (0x18, 0x28, 0x30, 0x38, 0x3C, 0x58),
        _ => (0x18, 0x28, 0x30, 0x38, 0x3C, 0x40),
    }
}

#[inline]
unsafe fn read_u32_unaligned(base: *const u8, off: usize) -> u32 {
    u32::from_ne_bytes(std::ptr::read_unaligned(base.add(off).cast::<[u8; 4]>()))
}

#[inline]
unsafe fn read_i64_unaligned(base: *const u8, off: usize) -> i64 {
    i64::from_ne_bytes(std::ptr::read_unaligned(base.add(off).cast::<[u8; 8]>()))
}

struct StealTask {
    parent_worker: u16,
    parent_local: u32,
    full_path_u16: Vec<u16>,
}

/// Shared termination / work-stealing coordination.
struct PoolState {
    injector: Injector<StealTask>,
    outstanding: AtomicUsize,
    done: AtomicBool,
    root_prefix_len_u16: usize,
    globset: Option<GlobSet>,
    cluster_size: u64,
    config: WalkerConfig,
}

#[inline]
fn check_excluded_u16(
    globset: Option<&GlobSet>,
    full_path_u16: &[u16],
    root_prefix_len_u16: usize,
    child_name_u16: &[u16],
    rel_scratch: &mut String,
    name_scratch: &mut String,
) -> bool {
    let Some(gs) = globset else {
        return false;
    };
    name_scratch.clear();
    for ch in char::decode_utf16(child_name_u16.iter().copied()) {
        name_scratch.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
    }
    if gs.is_match(name_scratch.as_str()) {
        return true;
    }
    rel_scratch.clear();
    if full_path_u16.len() > root_prefix_len_u16 {
        let start = root_prefix_len_u16;
        let slice = &full_path_u16[start..];
        let slice = if slice.first() == Some(&(b'\\' as u16)) {
            &slice[1..]
        } else {
            slice
        };
        if !slice.is_empty() {
            for ch in char::decode_utf16(slice.iter().copied()) {
                rel_scratch.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
            }
            if !rel_scratch.ends_with('\\') {
                rel_scratch.push('\\');
            }
        }
    }
    rel_scratch.push_str(name_scratch.as_str());
    is_excluded_name_or_rel(Some(gs), rel_scratch.as_str(), name_scratch.as_str())
}

#[inline]
fn append_child_path_u16(base: &mut Vec<u16>, child: &[u16]) {
    if !base.is_empty() && *base.last().unwrap() != b'\\' as u16 {
        base.push(b'\\' as u16);
    }
    base.extend_from_slice(child);
}

#[inline]
fn pop_task(
    local: &Worker<StealTask>,
    injector: &Injector<StealTask>,
    stealers: &[crossbeam_deque::Stealer<StealTask>],
    my_idx: usize,
) -> Option<StealTask> {
    if let Some(t) = local.pop() {
        return Some(t);
    }
    loop {
        match injector.steal_batch_and_pop(local) {
            Steal::Success(t) => return Some(t),
            Steal::Retry => continue,
            Steal::Empty => break,
        }
    }
    let n = stealers.len();
    for offset in 1..n {
        let s = &stealers[(my_idx + offset) % n];
        loop {
            match s.steal() {
                Steal::Success(t) => return Some(t),
                Steal::Retry => continue,
                Steal::Empty => break,
            }
        }
    }
    None
}

pub fn scan_directory_windows(
    root_clean: &Path,
    root_name: &str,
    root_mtime_epoch: u64,
    globset: Option<GlobSet>,
    apparent_size_sort: bool,
    config: WalkerConfig,
    progress: Option<&ScanProgressCounters>,
) -> Result<WalkerOutput> {
    let t_start = Instant::now();
    let root_str = root_clean.to_string_lossy().into_owned();
    let cluster_size = query_cluster_size_for_path(root_clean);

    let root_path_u16 = match config.strategy {
        WalkerStrategy::FindFirstBasic | WalkerStrategy::HandleExFileFull => {
            to_wide_verbatim_path(&root_str)
        }
        WalkerStrategy::NtDirectDir
        | WalkerStrategy::NtRelativeDir
        | WalkerStrategy::NtRelativeFull
        | WalkerStrategy::NtRelativeIdBoth
        | WalkerStrategy::NtRelativeIdExtd => to_nt_object_path_u16(&root_str),
    };
    let root_prefix_len_u16 = root_path_u16.len();

    let num_threads = config.num_threads.max(1);
    let mut workers = Vec::with_capacity(num_threads);
    let mut stealers = Vec::with_capacity(num_threads);
    for _ in 0..num_threads {
        let w = Worker::<StealTask>::new_lifo();
        stealers.push(w.stealer());
        workers.push(w);
    }

    let pool = Arc::new(PoolState {
        injector: Injector::new(),
        outstanding: AtomicUsize::new(1),
        done: AtomicBool::new(false),
        root_prefix_len_u16,
        globset,
        cluster_size,
        config,
    });

    pool.injector.push(StealTask {
        parent_worker: 0,
        parent_local: 0,
        full_path_u16: root_path_u16,
    });

    let arenas_out: Vec<LocalArena> = std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(num_threads);
        for (w_idx, local_q) in workers.into_iter().enumerate() {
            let pool_ref = pool.clone();
            let stealers_ref = &stealers;
            let h = scope.spawn(move || {
                let mut arena = LocalArena::with_capacity(
                    if w_idx == 0 { 16384 } else { 8192 },
                    if w_idx == 0 { 262_144 } else { 131_072 },
                );
                if w_idx == 0 {
                    // Insert root node at (worker=0, local=0)
                    arena.push_node(0, NO_NODE, &[], NODE_FLAG_DIR, 0, 0, root_mtime_epoch);
                }

                let mut wprog = WorkerProgress::new(progress);
                let mut buf = AlignedDirBuf::new(pool_ref.config.dir_buf_bytes);
                let mut rel_scratch = String::new();
                let mut name_scratch = String::new();
                let mut path_scratch = Vec::<u16>::with_capacity(512);
                let mut spins: u32 = 0;

                loop {
                    if wprog.is_cancelled() {
                        pool_ref.done.store(true, Ordering::Relaxed);
                        break;
                    }
                    if let Some(task) = pop_task(&local_q, &pool_ref.injector, stealers_ref, w_idx)
                    {
                        spins = 0;
                        match pool_ref.config.strategy {
                            WalkerStrategy::FindFirstBasic => {
                                run_find_first_dir(
                                    w_idx as u16,
                                    task,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::HandleExFileFull => {
                                run_handle_ex_dir(
                                    w_idx as u16,
                                    task,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::NtDirectDir => {
                                run_nt_direct_dir(
                                    w_idx as u16,
                                    task,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::NtRelativeDir => {
                                run_nt_relative_subtree(
                                    w_idx as u16,
                                    task,
                                    FILE_DIRECTORY_INFORMATION_CLASS,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::NtRelativeFull => {
                                run_nt_relative_subtree(
                                    w_idx as u16,
                                    task,
                                    FILE_FULL_DIR_INFO_CLASS_NT,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::NtRelativeIdBoth => {
                                run_nt_relative_subtree(
                                    w_idx as u16,
                                    task,
                                    FILE_ID_BOTH_DIR_INFO_CLASS_NT,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                            WalkerStrategy::NtRelativeIdExtd => {
                                run_nt_relative_subtree(
                                    w_idx as u16,
                                    task,
                                    FILE_ID_EXTD_DIR_INFO_CLASS_NT,
                                    &pool_ref,
                                    &local_q,
                                    &mut arena,
                                    &mut buf,
                                    &mut wprog,
                                    &mut path_scratch,
                                    &mut rel_scratch,
                                    &mut name_scratch,
                                );
                            }
                        }

                        wprog.flush_if_needed(false);
                        let prev = pool_ref.outstanding.fetch_sub(1, Ordering::AcqRel);
                        if prev == 1 {
                            pool_ref.done.store(true, Ordering::Release);
                            break;
                        }
                    } else {
                        if pool_ref.done.load(Ordering::Acquire)
                            || pool_ref.outstanding.load(Ordering::Acquire) == 0
                        {
                            break;
                        }
                        spins += 1;
                        if spins < 32 {
                            std::hint::spin_loop();
                        } else if spins < 128 {
                            std::thread::yield_now();
                        } else {
                            std::thread::sleep(std::time::Duration::from_micros(150));
                        }
                    }
                }

                wprog.flush_if_needed(true);
                arena
            });
            handles.push(h);
        }

        handles
            .into_iter()
            .map(|h| h.join().expect("walker worker panicked"))
            .collect()
    });

    let enum_ms = t_start.elapsed().as_millis() as u64;

    if progress.is_some_and(|p| p.cancelled.load(Ordering::Relaxed)) {
        return Err(cancelled_error());
    }

    let t_mat = Instant::now();
    let stats = materialize_from_local_arenas(
        arenas_out,
        &root_str,
        root_name,
        apparent_size_sort,
        progress.map(|p| &p.cancelled),
    )?;
    let materialize_ms = t_mat.elapsed().as_millis() as u64;

    Ok(WalkerOutput {
        stats,
        enum_ms,
        materialize_ms,
    })
}

// ============================================================================
// Strategy 1: FindFirstFileExW (FindExInfoBasic + FIND_FIRST_EX_LARGE_FETCH)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn run_find_first_dir(
    worker_id: u16,
    task: StealTask,
    pool: &PoolState,
    local_q: &Worker<StealTask>,
    arena: &mut LocalArena,
    wprog: &mut WorkerProgress<'_>,
    path_scratch: &mut Vec<u16>,
    rel_scratch: &mut String,
    name_scratch: &mut String,
) {
    path_scratch.clear();
    path_scratch.extend_from_slice(&task.full_path_u16);
    let base_len = path_scratch.len();
    if !path_scratch.is_empty() && *path_scratch.last().unwrap() != b'\\' as u16 {
        path_scratch.push(b'\\' as u16);
    }
    path_scratch.push(b'*' as u16);
    path_scratch.push(0);

    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            path_scratch.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    path_scratch.truncate(base_len);

    if handle == INVALID_HANDLE_VALUE {
        arena.push_skip_u16(&task.full_path_u16);
        return;
    }

    loop {
        if wprog.is_cancelled() {
            break;
        }
        let name_len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let name_u16 = &data.cFileName[..name_len];
        if !is_dot_or_dotdot_u16(name_u16)
            && !check_excluded_u16(
                pool.globset.as_ref(),
                &task.full_path_u16,
                pool.root_prefix_len_u16,
                name_u16,
                rel_scratch,
                name_scratch,
            )
        {
            let attrs = data.dwFileAttributes;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
            let is_reparse = is_reparse_point(attrs);
            let mtime = filetime_to_epoch_secs(
                ((data.ftLastWriteTime.dwHighDateTime as u64) << 32)
                    | (data.ftLastWriteTime.dwLowDateTime as u64),
            );
            let flags = attrs_to_flags(attrs, is_dir);

            if is_dir {
                if !is_reparse {
                    let node_local = arena.push_node(
                        task.parent_worker,
                        task.parent_local,
                        name_u16,
                        flags,
                        0,
                        0,
                        mtime,
                    );
                    wprog.add_dir();
                    let mut child_path = Vec::with_capacity(base_len + 1 + name_u16.len());
                    child_path.extend_from_slice(&task.full_path_u16);
                    append_child_path_u16(&mut child_path, name_u16);
                    pool.outstanding.fetch_add(1, Ordering::Relaxed);
                    local_q.push(StealTask {
                        parent_worker: worker_id,
                        parent_local: node_local,
                        full_path_u16: child_path,
                    });
                }
            } else {
                let apparent = if is_reparse {
                    0
                } else {
                    ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64)
                };
                let alloc = if is_reparse || is_cloud_placeholder(attrs) {
                    0
                } else if needs_compressed_size_query(attrs) {
                    path_scratch.truncate(base_len);
                    append_child_path_u16(path_scratch, name_u16);
                    path_scratch.push(0);
                    let sz =
                        get_compressed_file_size_wide(path_scratch, apparent, pool.cluster_size);
                    path_scratch.truncate(base_len);
                    sz
                } else {
                    round_up_cluster(apparent, pool.cluster_size)
                };
                arena.push_node(
                    task.parent_worker,
                    task.parent_local,
                    name_u16,
                    flags,
                    alloc,
                    apparent,
                    mtime,
                );
                wprog.add_file(!is_reparse, alloc);
            }
        }

        let ok = unsafe { FindNextFileW(handle, &mut data) };
        if ok == 0 {
            let _ =
                unsafe { windows_sys::Win32::Foundation::GetLastError() } == ERROR_NO_MORE_FILES;
            break;
        }
    }

    unsafe {
        FindClose(handle);
    }
}

// ============================================================================
// Strategy 2: CreateFileW + GetFileInformationByHandleEx(FileFullDirectoryInfo)
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn run_handle_ex_dir(
    worker_id: u16,
    task: StealTask,
    pool: &PoolState,
    local_q: &Worker<StealTask>,
    arena: &mut LocalArena,
    buf: &mut AlignedDirBuf,
    wprog: &mut WorkerProgress<'_>,
    path_scratch: &mut Vec<u16>,
    rel_scratch: &mut String,
    name_scratch: &mut String,
) {
    path_scratch.clear();
    path_scratch.extend_from_slice(&task.full_path_u16);
    let base_len = path_scratch.len();
    path_scratch.push(0);

    let handle: HANDLE = unsafe {
        CreateFileW(
            path_scratch.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    path_scratch.truncate(base_len);

    if handle == INVALID_HANDLE_VALUE {
        arena.push_skip_u16(&task.full_path_u16);
        return;
    }

    let (mtime_off, eof_off, alloc_off, attrs_off, name_len_off, name_off) =
        nt_info_offsets(FILE_FULL_DIR_INFO_CLASS_NT);

    loop {
        if wprog.is_cancelled() {
            break;
        }
        let ok = unsafe {
            GetFileInformationByHandleEx(
                handle,
                FILE_FULL_DIR_INFO_WIN32_CLASS,
                buf.as_mut_ptr(),
                buf.byte_len(),
            )
        };
        if ok == 0 {
            break;
        }

        let bytes = buf.as_bytes();
        let mut offset = 0usize;
        loop {
            if offset + name_off > bytes.len() {
                break;
            }
            let ptr = unsafe { bytes.as_ptr().add(offset) };
            let next_off = unsafe { read_u32_unaligned(ptr, 0) } as usize;
            let name_bytes = unsafe { read_u32_unaligned(ptr, name_len_off) } as usize;
            if offset + name_off + name_bytes <= bytes.len() {
                let name_u16 = unsafe {
                    std::slice::from_raw_parts(ptr.add(name_off).cast::<u16>(), name_bytes / 2)
                };
                if !is_dot_or_dotdot_u16(name_u16)
                    && !check_excluded_u16(
                        pool.globset.as_ref(),
                        &task.full_path_u16,
                        pool.root_prefix_len_u16,
                        name_u16,
                        rel_scratch,
                        name_scratch,
                    )
                {
                    let attrs = unsafe { read_u32_unaligned(ptr, attrs_off) };
                    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                    let is_reparse = is_reparse_point(attrs);
                    let mtime = filetime_to_epoch_secs(unsafe {
                        read_i64_unaligned(ptr, mtime_off) as u64
                    });
                    let flags = attrs_to_flags(attrs, is_dir);

                    if is_dir {
                        if !is_reparse {
                            let node_local = arena.push_node(
                                task.parent_worker,
                                task.parent_local,
                                name_u16,
                                flags,
                                0,
                                0,
                                mtime,
                            );
                            wprog.add_dir();
                            let mut child_path = Vec::with_capacity(base_len + 1 + name_u16.len());
                            child_path.extend_from_slice(&task.full_path_u16);
                            append_child_path_u16(&mut child_path, name_u16);
                            pool.outstanding.fetch_add(1, Ordering::Relaxed);
                            local_q.push(StealTask {
                                parent_worker: worker_id,
                                parent_local: node_local,
                                full_path_u16: child_path,
                            });
                        }
                    } else {
                        let eof = unsafe { read_i64_unaligned(ptr, eof_off) }.max(0) as u64;
                        let alloc_raw = unsafe { read_i64_unaligned(ptr, alloc_off) }.max(0) as u64;
                        let apparent = if is_reparse { 0 } else { eof };
                        let alloc = if is_reparse || is_cloud_placeholder(attrs) {
                            0
                        } else if !pool.config.trust_allocation_size
                            && needs_compressed_size_query(attrs)
                        {
                            path_scratch.truncate(base_len);
                            append_child_path_u16(path_scratch, name_u16);
                            path_scratch.push(0);
                            let sz = get_compressed_file_size_wide(
                                path_scratch,
                                apparent,
                                pool.cluster_size,
                            );
                            path_scratch.truncate(base_len);
                            sz
                        } else {
                            alloc_raw
                        };
                        arena.push_node(
                            task.parent_worker,
                            task.parent_local,
                            name_u16,
                            flags,
                            alloc,
                            apparent,
                            mtime,
                        );
                        wprog.add_file(!is_reparse, alloc);
                    }
                }
            }
            if next_off == 0 {
                break;
            }
            offset += next_off;
        }
    }

    unsafe {
        CloseHandle(handle);
    }
}

// ============================================================================
// Strategy 3: NtCreateFile (full NT path) + NtQueryDirectoryFile
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn run_nt_direct_dir(
    worker_id: u16,
    task: StealTask,
    pool: &PoolState,
    local_q: &Worker<StealTask>,
    arena: &mut LocalArena,
    buf: &mut AlignedDirBuf,
    wprog: &mut WorkerProgress<'_>,
    _path_scratch: &mut Vec<u16>,
    rel_scratch: &mut String,
    name_scratch: &mut String,
) {
    let dir_handle = match nt_open_dir(0, &task.full_path_u16) {
        Ok(h) => h,
        Err(_) => {
            arena.push_skip_u16(&task.full_path_u16);
            return;
        }
    };

    enumerate_nt_dir(
        dir_handle.0,
        FILE_DIRECTORY_INFORMATION_CLASS,
        worker_id,
        task.parent_worker,
        task.parent_local,
        &task.full_path_u16,
        pool,
        arena,
        buf,
        wprog,
        rel_scratch,
        name_scratch,
        |node_local, name_u16| {
            let mut child_path = Vec::with_capacity(task.full_path_u16.len() + 1 + name_u16.len());
            child_path.extend_from_slice(&task.full_path_u16);
            append_child_path_u16(&mut child_path, name_u16);
            pool.outstanding.fetch_add(1, Ordering::Relaxed);
            local_q.push(StealTask {
                parent_worker: worker_id,
                parent_local: node_local,
                full_path_u16: child_path,
            });
        },
    );
}

// ============================================================================
// Strategies 4-7: NtCreateFile (relative RootDirectory on local DFS!) + NtQueryDirectoryFile
// ============================================================================

struct LocalRelFrame {
    handle: NtDirHandle,
    parent_worker: u16,
    parent_local: u32,
    path_saved_len: usize,
    child_names_buf: Vec<u16>,
    /// Each child: (name_off, name_len, node_local)
    children: Vec<(u32, u32, u32)>,
    cursor: usize,
}

#[allow(clippy::too_many_arguments)]
fn run_nt_relative_subtree(
    worker_id: u16,
    root_task: StealTask,
    info_class: u32,
    pool: &PoolState,
    local_q: &Worker<StealTask>,
    arena: &mut LocalArena,
    buf: &mut AlignedDirBuf,
    wprog: &mut WorkerProgress<'_>,
    path_scratch: &mut Vec<u16>,
    rel_scratch: &mut String,
    name_scratch: &mut String,
) {
    let root_handle = match nt_open_dir(0, &root_task.full_path_u16) {
        Ok(h) => h,
        Err(_) => {
            arena.push_skip_u16(&root_task.full_path_u16);
            return;
        }
    };

    path_scratch.clear();
    path_scratch.extend_from_slice(&root_task.full_path_u16);

    const MAX_REL_HANDLE_DEPTH: usize = 48;
    // Share work aggressively while stealable backlog is small, then run zero-alloc relative DFS.
    let steal_threshold = pool.config.num_threads.saturating_mul(6);

    let mut frames: Vec<LocalRelFrame> = Vec::with_capacity(24);
    let mut cur_dir = Some((
        root_handle,
        root_task.parent_worker,
        root_task.parent_local,
        0usize,
    ));

    loop {
        if wprog.is_cancelled() {
            break;
        }

        if let Some((handle, dw, dl, saved_len)) = cur_dir.take() {
            let mut child_names_buf = Vec::<u16>::new();
            let mut children = Vec::<(u32, u32, u32)>::new();
            let spill_to_queue = frames.len() >= MAX_REL_HANDLE_DEPTH
                || (frames.len() <= 2
                    && pool.outstanding.load(Ordering::Relaxed) < steal_threshold);

            enumerate_nt_dir(
                handle.0,
                info_class,
                worker_id,
                dw,
                dl,
                path_scratch,
                pool,
                arena,
                buf,
                wprog,
                rel_scratch,
                name_scratch,
                |node_local, name_u16| {
                    if (spill_to_queue
                        && pool.outstanding.load(Ordering::Relaxed) < steal_threshold)
                        || frames.len() >= MAX_REL_HANDLE_DEPTH
                    {
                        let mut cp = Vec::with_capacity(path_scratch.len() + 1 + name_u16.len());
                        cp.extend_from_slice(path_scratch);
                        append_child_path_u16(&mut cp, name_u16);
                        pool.outstanding.fetch_add(1, Ordering::Relaxed);
                        local_q.push(StealTask {
                            parent_worker: worker_id,
                            parent_local: node_local,
                            full_path_u16: cp,
                        });
                    } else {
                        let off = child_names_buf.len() as u32;
                        child_names_buf.extend_from_slice(name_u16);
                        children.push((off, name_u16.len() as u32, node_local));
                    }
                },
            );

            if !children.is_empty() {
                frames.push(LocalRelFrame {
                    handle,
                    parent_worker: dw,
                    parent_local: dl,
                    path_saved_len: saved_len,
                    child_names_buf,
                    children,
                    cursor: 0,
                });
            } else if saved_len > 0 {
                path_scratch.truncate(saved_len);
            }
        }

        // Advance top DFS frame using relative `NtCreateFile(RootDirectory = frame.handle, name)`
        let Some(top) = frames.last_mut() else {
            break;
        };
        if top.cursor < top.children.len() {
            let (off, len, child_node_local) = top.children[top.cursor];
            top.cursor += 1;
            let name_slice = &top.child_names_buf[off as usize..(off + len) as usize];

            // If global outstanding work drops low, push remaining siblings to steal queue!
            if top.cursor < top.children.len()
                && pool.outstanding.load(Ordering::Relaxed) < pool.config.num_threads
            {
                let remaining = top.children.len() - top.cursor;
                let share = (remaining / 2).clamp(1, 8);
                for _ in 0..share {
                    if top.cursor >= top.children.len() {
                        break;
                    }
                    let (so, sl, snode) = top.children.pop().unwrap();
                    let sname = &top.child_names_buf[so as usize..(so + sl) as usize];
                    let mut cp = Vec::with_capacity(path_scratch.len() + 1 + sname.len());
                    cp.extend_from_slice(path_scratch);
                    append_child_path_u16(&mut cp, sname);
                    pool.outstanding.fetch_add(1, Ordering::Relaxed);
                    local_q.push(StealTask {
                        parent_worker: worker_id,
                        parent_local: snode,
                        full_path_u16: cp,
                    });
                }
            }

            let saved_len = path_scratch.len();
            append_child_path_u16(path_scratch, name_slice);
            match nt_open_dir(top.handle.0, name_slice) {
                Ok(child_handle) => {
                    let _ = (top.parent_worker, top.parent_local);
                    cur_dir = Some((child_handle, worker_id, child_node_local, saved_len));
                }
                Err(_) => {
                    arena.push_skip_u16(path_scratch);
                    path_scratch.truncate(saved_len);
                }
            }
        } else {
            let finished = frames.pop().unwrap();
            if finished.path_saved_len > 0 {
                path_scratch.truncate(finished.path_saved_len);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[inline]
fn enumerate_nt_dir<F>(
    dir_handle: isize,
    info_class: u32,
    _worker_id: u16,
    parent_worker: u16,
    parent_local: u32,
    cur_full_path_u16: &[u16],
    pool: &PoolState,
    arena: &mut LocalArena,
    buf: &mut AlignedDirBuf,
    wprog: &mut WorkerProgress<'_>,
    rel_scratch: &mut String,
    name_scratch: &mut String,
    mut on_subdir: F,
) where
    F: FnMut(u32, &[u16]),
{
    let (mtime_off, eof_off, alloc_off, attrs_off, name_len_off, name_off) =
        nt_info_offsets(info_class);
    let mut iosb = IoStatusBlock {
        status: 0,
        _pad: 0,
        information: 0,
    };
    let mut restart: u8 = 1;
    let mut tmp_wide_for_comp = Vec::<u16>::new();

    loop {
        if wprog.is_cancelled() {
            break;
        }
        let status = unsafe {
            NtQueryDirectoryFile(
                dir_handle,
                0,
                std::ptr::null(),
                std::ptr::null(),
                &mut iosb,
                buf.as_mut_ptr(),
                buf.byte_len(),
                info_class,
                0, // batched!
                std::ptr::null(),
                restart,
            )
        };
        restart = 0;

        if status == STATUS_NO_MORE_FILES || status == STATUS_NO_SUCH_FILE {
            break;
        }
        if status < 0 || iosb.information == 0 {
            break;
        }

        let valid_len = iosb.information.min(buf.words.len() * 8);
        let bytes = &buf.as_bytes()[..valid_len];
        let mut offset = 0usize;

        loop {
            if offset + name_off > bytes.len() {
                break;
            }
            let ptr = unsafe { bytes.as_ptr().add(offset) };
            let next_off = unsafe { read_u32_unaligned(ptr, 0) } as usize;
            let name_bytes = unsafe { read_u32_unaligned(ptr, name_len_off) } as usize;
            if offset + name_off + name_bytes <= bytes.len() {
                let name_u16 = unsafe {
                    std::slice::from_raw_parts(ptr.add(name_off).cast::<u16>(), name_bytes / 2)
                };
                if !is_dot_or_dotdot_u16(name_u16)
                    && !check_excluded_u16(
                        pool.globset.as_ref(),
                        cur_full_path_u16,
                        pool.root_prefix_len_u16,
                        name_u16,
                        rel_scratch,
                        name_scratch,
                    )
                {
                    let attrs = unsafe { read_u32_unaligned(ptr, attrs_off) };
                    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                    let is_reparse = is_reparse_point(attrs);
                    let mtime = filetime_to_epoch_secs(unsafe {
                        read_i64_unaligned(ptr, mtime_off) as u64
                    });
                    let flags = attrs_to_flags(attrs, is_dir);

                    if is_dir {
                        if !is_reparse {
                            let node_local = arena.push_node(
                                parent_worker,
                                parent_local,
                                name_u16,
                                flags,
                                0,
                                0,
                                mtime,
                            );
                            wprog.add_dir();
                            on_subdir(node_local, name_u16);
                        }
                    } else {
                        let eof = unsafe { read_i64_unaligned(ptr, eof_off) }.max(0) as u64;
                        let alloc_raw = unsafe { read_i64_unaligned(ptr, alloc_off) }.max(0) as u64;
                        let apparent = if is_reparse { 0 } else { eof };
                        let alloc = if is_reparse || is_cloud_placeholder(attrs) {
                            0
                        } else if !pool.config.trust_allocation_size
                            && needs_compressed_size_query(attrs)
                        {
                            tmp_wide_for_comp.clear();
                            // Strip "\??\" -> "\\?\" for Win32 GetCompressedFileSizeW
                            tmp_wide_for_comp.extend(r"\\?\".encode_utf16());
                            let tail = if cur_full_path_u16.len() >= 4
                                && cur_full_path_u16[0] == b'\\' as u16
                                && cur_full_path_u16[1] == b'?' as u16
                            {
                                &cur_full_path_u16[4..]
                            } else {
                                cur_full_path_u16
                            };
                            tmp_wide_for_comp.extend_from_slice(tail);
                            append_child_path_u16(&mut tmp_wide_for_comp, name_u16);
                            tmp_wide_for_comp.push(0);
                            get_compressed_file_size_wide(
                                &tmp_wide_for_comp,
                                apparent,
                                pool.cluster_size,
                            )
                        } else {
                            alloc_raw
                        };
                        arena.push_node(
                            parent_worker,
                            parent_local,
                            name_u16,
                            flags,
                            alloc,
                            apparent,
                            mtime,
                        );
                        wprog.add_file(!is_reparse, alloc);
                    }
                }
            }
            if next_off == 0 {
                break;
            }
            offset += next_off;
        }
    }
}
