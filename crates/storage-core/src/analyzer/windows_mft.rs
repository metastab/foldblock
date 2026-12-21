use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use globset::GlobSet;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, SetFilePointerEx, FILE_BEGIN, FILE_FLAG_NO_BUFFERING,
    FILE_FLAG_SEQUENTIAL_SCAN, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::windows_common::{
    attrs_to_flags, cancelled_error, check_cancelled, fast_extract_extension,
    filetime_to_epoch_secs, finalize_extension_stats, is_reparse_point, push_utf16_as_utf8,
    query_volume_fs_and_cluster, volume_root_drive_letter, MaterializeStats, NODE_FLAG_DIR,
    NODE_FLAG_FILE, NO_NODE,
};
use crate::analyzer::{FsNode, ScanProgressCounters};
use crate::error::Result;

pub const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
pub const FSCTL_GET_NTFS_FILE_RECORD: u32 = 0x0009_0068;

const NTFS_ROOT_RECORD_INDEX: u64 = 5;
const MFT_RECORD_IN_USE: u16 = 0x0001;
const MFT_RECORD_IS_DIR: u16 = 0x0002;

const ATTR_STANDARD_INFORMATION: u32 = 0x10;
const ATTR_ATTRIBUTE_LIST: u32 = 0x20;
const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END: u32 = 0xFFFF_FFFF;

const ATTR_FLAG_COMPRESSED: u16 = 0x0001;
const ATTR_FLAG_SPARSE: u16 = 0x8000;

const FN_NAMESPACE_POSIX: u8 = 0;
const FN_NAMESPACE_WIN32: u8 = 1;
const FN_NAMESPACE_DOS: u8 = 2;
const FN_NAMESPACE_WIN32_AND_DOS: u8 = 3;

const FRN_INDEX_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const DEFAULT_MFT_BUF_BYTES: usize = 8 * 1024 * 1024; // 8 MiB aligned buffer

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct NtfsVolumeDataBuffer {
    volume_serial_number: i64,
    number_sectors: i64,
    total_clusters: i64,
    free_clusters: i64,
    total_reserved: i64,
    bytes_per_sector: u32,
    bytes_per_cluster: u32,
    bytes_per_file_record_segment: u32,
    clusters_per_file_record_segment: u32,
    mft_valid_data_length: i64,
    mft_start_lcn: i64,
    mft2_start_lcn: i64,
    mft_zone_start: i64,
    mft_zone_end: i64,
}

const _: () = assert!(std::mem::size_of::<NtfsVolumeDataBuffer>() == 96);

#[repr(C)]
struct NtfsFileRecordInputBuffer {
    file_reference_number: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MftExtent {
    pub vcn_start_byte: u64,
    pub lcn_byte: u64,
    pub len_bytes: u64,
}

pub enum MftAttempt {
    Ok {
        stats: Box<MaterializeStats>,
        read_parse_ms: u64,
        materialize_ms: u64,
        mft_bytes_read: u64,
        records_seen: u64,
    },
    Unavailable(String),
    Cancelled,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Sector-aligned heap buffer required for `FILE_FLAG_NO_BUFFERING` volume reads.
struct SectorAlignedBuf {
    ptr: *mut u8,
    layout: std::alloc::Layout,
    len: usize,
}

impl SectorAlignedBuf {
    fn new(size: usize, align: usize) -> Option<Self> {
        let real_align = align.max(4096).next_power_of_two();
        let real_size = size.max(real_align).div_ceil(real_align) * real_align;
        let layout = std::alloc::Layout::from_size_align(real_size, real_align).ok()?;
        let ptr = unsafe { std::alloc::alloc(layout) };
        if ptr.is_null() {
            return None;
        }
        Some(Self {
            ptr,
            layout,
            len: real_size,
        })
    }

    fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for SectorAlignedBuf {
    fn drop(&mut self) {
        unsafe {
            std::alloc::dealloc(self.ptr, self.layout);
        }
    }
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([buf[off], buf[off + 1]])
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn read_u64_le(buf: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        buf[off],
        buf[off + 1],
        buf[off + 2],
        buf[off + 3],
        buf[off + 4],
        buf[off + 5],
        buf[off + 6],
        buf[off + 7],
    ])
}

#[inline]
fn read_i64_le(buf: &[u8], off: usize) -> i64 {
    read_u64_le(buf, off) as i64
}

/// Applies the NTFS Update Sequence Array (USA) fixup in-place for a single MFT record.
/// Returns `false` if bounds or sequence numbers indicate a torn/corrupt record.
pub fn apply_usa_fixups(rec: &mut [u8], bytes_per_sector: usize) -> bool {
    if rec.len() < 0x30 || bytes_per_sector < 512 || rec.len() % bytes_per_sector != 0 {
        return false;
    }
    if &rec[0..4] != b"FILE" {
        return false;
    }
    let usa_off = read_u16_le(rec, 0x04) as usize;
    let usa_count = read_u16_le(rec, 0x06) as usize;
    if usa_count < 2 || (usa_off & 1) != 0 {
        return false;
    }
    let usa_end = match usa_off.checked_add(usa_count * 2) {
        Some(e) if e <= rec.len() => e,
        _ => return false,
    };
    let sectors = usa_count - 1;
    if sectors * bytes_per_sector > rec.len() {
        return false;
    }
    let _ = usa_end;
    let usn0 = rec[usa_off];
    let usn1 = rec[usa_off + 1];
    for s in 0..sectors {
        let sector_end = (s + 1) * bytes_per_sector;
        if rec[sector_end - 2] != usn0 || rec[sector_end - 1] != usn1 {
            return false;
        }
        let rep_off = usa_off + 2 + s * 2;
        rec[sector_end - 2] = rec[rep_off];
        rec[sector_end - 1] = rec[rep_off + 1];
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataRun {
    pub lcn: Option<u64>, // None = sparse run
    pub clusters: u64,
}

/// Decodes NTFS non-resident attribute mapping pairs (data runs).
pub fn decode_data_runs(runs: &[u8]) -> Vec<DataRun> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut current_lcn: i128 = 0;

    while pos < runs.len() {
        let header = runs[pos];
        if header == 0 {
            break;
        }
        pos += 1;
        let len_size = (header & 0x0F) as usize;
        let off_size = ((header >> 4) & 0x0F) as usize;
        if len_size == 0 || len_size > 8 || off_size > 8 {
            break;
        }
        if pos + len_size + off_size > runs.len() {
            break;
        }

        let mut clusters: u64 = 0;
        for i in 0..len_size {
            clusters |= (runs[pos + i] as u64) << (i * 8);
        }
        pos += len_size;

        if off_size == 0 {
            // Sparse run
            out.push(DataRun {
                lcn: None,
                clusters,
            });
        } else {
            let mut delta_u: u64 = 0;
            for i in 0..off_size {
                delta_u |= (runs[pos + i] as u64) << (i * 8);
            }
            // Sign-extend `off_size` bytes to i64/i128
            let sign_bit = 1u64 << (off_size * 8 - 1);
            let delta: i64 = if (delta_u & sign_bit) != 0 {
                let mask = if off_size == 8 {
                    0u64
                } else {
                    !((1u64 << (off_size * 8)) - 1)
                };
                (delta_u | mask) as i64
            } else {
                delta_u as i64
            };
            pos += off_size;
            current_lcn += delta as i128;
            if current_lcn >= 0 {
                out.push(DataRun {
                    lcn: Some(current_lcn as u64),
                    clusters,
                });
            } else {
                out.push(DataRun {
                    lcn: None,
                    clusters,
                });
            }
        }
    }

    out
}

/// Sums allocated (non-sparse) bytes across a mapping-pairs slice.
fn sum_non_sparse_run_bytes(runs: &[u8], bytes_per_cluster: u64) -> u64 {
    let mut total_clusters: u64 = 0;
    let mut pos = 0usize;
    while pos < runs.len() {
        let header = runs[pos];
        if header == 0 {
            break;
        }
        pos += 1;
        let len_size = (header & 0x0F) as usize;
        let off_size = ((header >> 4) & 0x0F) as usize;
        if len_size == 0 || len_size > 8 || off_size > 8 || pos + len_size + off_size > runs.len() {
            break;
        }
        let mut clusters: u64 = 0;
        for i in 0..len_size {
            clusters |= (runs[pos + i] as u64) << (i * 8);
        }
        pos += len_size + off_size;
        if off_size != 0 {
            total_clusters = total_clusters.saturating_add(clusters);
        }
    }
    total_clusters.saturating_mul(bytes_per_cluster)
}

#[inline]
fn fn_namespace_priority(ns: u8) -> u8 {
    match ns {
        FN_NAMESPACE_WIN32_AND_DOS => 4,
        FN_NAMESPACE_WIN32 => 3,
        FN_NAMESPACE_POSIX => 2,
        FN_NAMESPACE_DOS => 1,
        _ => 0,
    }
}

#[derive(Clone, Copy)]
struct MftEntry {
    parent_record: u64,
    name_off: u32,
    name_len: u32,
    allocated_bytes: u64,
    apparent_bytes: u64,
    mtime_epoch: u64,
    flags: u16,
    has_data_size: bool,
    is_compressed_or_sparse: bool,
    wof_allocated: u64,
    has_wof: bool,
}

#[derive(Default)]
struct ExtContribution {
    extra_non_sparse_alloc: u64,
    data_size_from_vcn0: Option<u64>,
    alloc_size_from_vcn0: Option<u64>,
    is_compressed_or_sparse: bool,
    wof_allocated: Option<u64>,
    best_name: Option<(u8, u64, Vec<u16>, u32, u64)>, // (prio, parent_rec, utf16_name, attrs, mtime)
}

/// Flat-arena NTFS `$MFT` accumulator.
pub struct MftArena {
    bytes_per_sector: usize,
    bytes_per_cluster: u64,
    entries: Vec<MftEntry>,
    names: Vec<u8>,
    record_to_arena: Vec<u32>,
    record_to_arena_overflow: HashMap<u64, u32>,
    pending_ext: HashMap<u64, ExtContribution>,
    max_dense_records: usize,
    name_utf16_scratch: Vec<u16>,
    records_seen: u64,
}

impl MftArena {
    pub fn new(bytes_per_sector: usize, bytes_per_cluster: u64, estimated_records: usize) -> Self {
        let max_dense_records = 16_000_000;
        let dense_cap = estimated_records.min(max_dense_records);
        Self {
            bytes_per_sector,
            bytes_per_cluster,
            entries: Vec::with_capacity(estimated_records / 2 + 1024),
            names: Vec::with_capacity((estimated_records / 2) * 18 + 4096),
            record_to_arena: vec![NO_NODE; dense_cap],
            record_to_arena_overflow: HashMap::new(),
            pending_ext: HashMap::new(),
            max_dense_records,
            name_utf16_scratch: Vec::with_capacity(260),
            records_seen: 0,
        }
    }

    #[inline]
    fn get_arena_idx(&self, record_idx: u64) -> Option<u32> {
        let idx = record_idx as usize;
        if idx < self.record_to_arena.len() {
            let v = self.record_to_arena[idx];
            (v != NO_NODE).then_some(v)
        } else {
            self.record_to_arena_overflow.get(&record_idx).copied()
        }
    }

    #[inline]
    fn set_arena_idx(&mut self, record_idx: u64, arena_idx: u32) {
        let idx = record_idx as usize;
        if idx < self.max_dense_records {
            if idx >= self.record_to_arena.len() {
                let new_len = (idx + 1).next_power_of_two().min(self.max_dense_records);
                self.record_to_arena.resize(new_len, NO_NODE);
            }
            self.record_to_arena[idx] = arena_idx;
        } else {
            self.record_to_arena_overflow.insert(record_idx, arena_idx);
        }
    }

    /// Parses one raw MFT record (mutating `rec` in-place to apply USA fixups).
    pub fn ingest_record(&mut self, record_idx: u64, rec: &mut [u8], fixup_already_applied: bool) {
        if rec.len() < 0x30 || &rec[0..4] != b"FILE" {
            return;
        }
        let header_flags = read_u16_le(rec, 0x16);
        if (header_flags & MFT_RECORD_IN_USE) == 0 {
            return;
        }
        if !fixup_already_applied && !apply_usa_fixups(rec, self.bytes_per_sector) {
            return;
        }
        self.records_seen += 1;

        let base_frn = read_u64_le(rec, 0x20);
        let base_record_idx = base_frn & FRN_INDEX_MASK;
        let is_extension = base_frn != 0 && base_record_idx != record_idx;
        let is_dir = (header_flags & MFT_RECORD_IS_DIR) != 0;

        // Skip NTFS internal metadata records 0..=23 except root (5)
        let target_record_idx = if is_extension {
            base_record_idx
        } else {
            record_idx
        };
        if target_record_idx < 24 && target_record_idx != NTFS_ROOT_RECORD_INDEX {
            return;
        }

        let first_attr = read_u16_le(rec, 0x14) as usize;
        if first_attr < 0x28 || first_attr >= rec.len() {
            return;
        }

        let mut std_attrs: Option<u32> = None;
        let mut std_mtime: Option<u64> = None;
        let mut best_ns_prio: u8 = 0;
        let mut best_parent: u64 = NTFS_ROOT_RECORD_INDEX;
        let mut best_fn_attrs: u32 = 0;
        let mut best_fn_mtime: u64 = 0;
        self.name_utf16_scratch.clear();

        let mut has_data_vcn0 = false;
        let mut apparent_bytes: u64 = 0;
        let mut alloc_bytes_vcn0: u64 = 0;
        let mut non_sparse_run_alloc: u64 = 0;
        let mut is_comp_or_sparse = false;
        let mut wof_allocated: Option<u64> = None;

        let mut off = first_attr;
        while off + 8 <= rec.len() {
            let attr_type = read_u32_le(rec, off);
            if attr_type == ATTR_END {
                break;
            }
            let attr_len = read_u32_le(rec, off + 4) as usize;
            if attr_len < 16 || off + attr_len > rec.len() || (attr_len & 7) != 0 {
                break;
            }
            let attr = &rec[off..off + attr_len];
            let non_resident = attr[8] != 0;
            let name_len_chars = attr[9] as usize;
            let attr_name_off = read_u16_le(attr, 10) as usize;
            let attr_flags = read_u16_le(attr, 12);

            match attr_type {
                ATTR_STANDARD_INFORMATION if !non_resident && !is_extension => {
                    let val_len = read_u32_le(attr, 16) as usize;
                    let val_off = read_u16_le(attr, 20) as usize;
                    if val_len >= 0x24 && val_off + val_len <= attr.len() {
                        let content = &attr[val_off..val_off + val_len];
                        std_mtime = Some(filetime_to_epoch_secs(read_u64_le(content, 0x08)));
                        std_attrs = Some(read_u32_le(content, 0x20));
                    }
                }
                ATTR_FILE_NAME if !non_resident => {
                    let val_len = read_u32_le(attr, 16) as usize;
                    let val_off = read_u16_le(attr, 20) as usize;
                    if val_len >= 0x42 && val_off + val_len <= attr.len() {
                        let content = &attr[val_off..val_off + val_len];
                        let fn_chars = content[0x40] as usize;
                        let ns = content[0x41];
                        let prio = fn_namespace_priority(ns);
                        if 0x42 + fn_chars * 2 <= content.len() && prio >= best_ns_prio {
                            best_ns_prio = prio;
                            best_parent = read_u64_le(content, 0x00) & FRN_INDEX_MASK;
                            best_fn_mtime = filetime_to_epoch_secs(read_u64_le(content, 0x10));
                            best_fn_attrs = read_u32_le(content, 0x38);
                            self.name_utf16_scratch.clear();
                            for i in 0..fn_chars {
                                self.name_utf16_scratch
                                    .push(read_u16_le(content, 0x42 + i * 2));
                            }
                        }
                    }
                }
                ATTR_DATA => {
                    let is_unnamed = name_len_chars == 0;
                    let is_wof_stream = !is_unnamed
                        && name_len_chars == 17
                        && attr_name_off + 34 <= attr.len()
                        && eq_utf16_ascii(
                            &attr[attr_name_off..attr_name_off + 34],
                            b"WofCompressedData",
                        );

                    if is_unnamed {
                        if !non_resident {
                            let val_len = read_u32_le(attr, 16) as u64;
                            has_data_vcn0 = true;
                            apparent_bytes = val_len;
                            alloc_bytes_vcn0 = 0; // Resident in MFT record
                        } else if attr.len() >= 0x40 {
                            let low_vcn = read_i64_le(attr, 0x10);
                            let run_off = read_u16_le(attr, 0x20) as usize;
                            let comp_unit = read_u16_le(attr, 0x22);
                            let compressed_or_sparse =
                                (attr_flags & (ATTR_FLAG_COMPRESSED | ATTR_FLAG_SPARSE)) != 0
                                    || comp_unit != 0;
                            if compressed_or_sparse {
                                is_comp_or_sparse = true;
                            }
                            if low_vcn == 0 {
                                has_data_vcn0 = true;
                                apparent_bytes = read_i64_le(attr, 0x30).max(0) as u64;
                                alloc_bytes_vcn0 =
                                    if comp_unit != 0 && attr.len() >= 0x48 && run_off >= 0x48 {
                                        read_i64_le(attr, 0x40).max(0) as u64
                                    } else {
                                        read_i64_le(attr, 0x28).max(0) as u64
                                    };
                            }
                            if run_off < attr.len() {
                                non_sparse_run_alloc =
                                    non_sparse_run_alloc.saturating_add(sum_non_sparse_run_bytes(
                                        &attr[run_off..],
                                        self.bytes_per_cluster,
                                    ));
                            }
                        }
                    } else if is_wof_stream {
                        let wof_bytes = if !non_resident {
                            read_u32_le(attr, 16) as u64
                        } else if attr.len() >= 0x40 {
                            let run_off = read_u16_le(attr, 0x20) as usize;
                            if run_off < attr.len() {
                                sum_non_sparse_run_bytes(&attr[run_off..], self.bytes_per_cluster)
                            } else {
                                read_i64_le(attr, 0x28).max(0) as u64
                            }
                        } else {
                            0
                        };
                        wof_allocated = Some(wof_allocated.unwrap_or(0).saturating_add(wof_bytes));
                    }
                }
                _ => {}
            }

            off += attr_len;
        }

        if is_extension {
            if let Some(arena_idx) = self.get_arena_idx(base_record_idx) {
                let e = &mut self.entries[arena_idx as usize];
                if has_data_vcn0 && !e.has_data_size {
                    e.apparent_bytes = apparent_bytes;
                    e.allocated_bytes = if is_comp_or_sparse {
                        non_sparse_run_alloc
                    } else {
                        alloc_bytes_vcn0
                    };
                    e.has_data_size = true;
                } else if is_comp_or_sparse || e.is_compressed_or_sparse {
                    e.is_compressed_or_sparse = true;
                    e.allocated_bytes = e.allocated_bytes.saturating_add(non_sparse_run_alloc);
                }
                if let Some(wb) = wof_allocated {
                    e.has_wof = true;
                    e.wof_allocated = e.wof_allocated.saturating_add(wb);
                }
            } else {
                let ext = self.pending_ext.entry(base_record_idx).or_default();
                if has_data_vcn0 {
                    ext.data_size_from_vcn0 = Some(apparent_bytes);
                    ext.alloc_size_from_vcn0 = Some(alloc_bytes_vcn0);
                }
                if is_comp_or_sparse {
                    ext.is_compressed_or_sparse = true;
                }
                ext.extra_non_sparse_alloc = ext
                    .extra_non_sparse_alloc
                    .saturating_add(non_sparse_run_alloc);
                if let Some(wb) = wof_allocated {
                    ext.wof_allocated = Some(ext.wof_allocated.unwrap_or(0).saturating_add(wb));
                }
                if best_ns_prio > 0
                    && ext
                        .best_name
                        .as_ref()
                        .map_or(true, |(p, _, _, _, _)| best_ns_prio > *p)
                {
                    ext.best_name = Some((
                        best_ns_prio,
                        best_parent,
                        self.name_utf16_scratch.clone(),
                        best_fn_attrs,
                        best_fn_mtime,
                    ));
                }
            }
            return;
        }

        // Base record
        let mut attrs = std_attrs.unwrap_or(best_fn_attrs);
        let mut mtime = std_mtime.unwrap_or(best_fn_mtime);
        let mut parent_rec = best_parent;
        let mut has_name = best_ns_prio > 0 || record_idx == NTFS_ROOT_RECORD_INDEX;

        if let Some(ext) = self.pending_ext.remove(&record_idx) {
            if !has_data_vcn0 {
                if let Some(ds) = ext.data_size_from_vcn0 {
                    has_data_vcn0 = true;
                    apparent_bytes = ds;
                    alloc_bytes_vcn0 = ext.alloc_size_from_vcn0.unwrap_or(0);
                }
            }
            if ext.is_compressed_or_sparse {
                is_comp_or_sparse = true;
            }
            non_sparse_run_alloc = non_sparse_run_alloc.saturating_add(ext.extra_non_sparse_alloc);
            if let Some(wb) = ext.wof_allocated {
                wof_allocated = Some(wof_allocated.unwrap_or(0).saturating_add(wb));
            }
            if !has_name {
                if let Some((_, p_rec, utf16_name, fn_a, fn_m)) = ext.best_name {
                    parent_rec = p_rec;
                    self.name_utf16_scratch = utf16_name;
                    if std_attrs.is_none() {
                        attrs = fn_a;
                    }
                    if std_mtime.is_none() {
                        mtime = fn_m;
                    }
                    has_name = true;
                }
            }
        }

        if !has_name {
            return;
        }

        let is_reparse = is_reparse_point(attrs);
        let has_wof = wof_allocated.is_some();
        let final_flags = attrs_to_flags(attrs, is_dir);
        let (final_apparent, final_alloc) = if is_dir || (is_reparse && !has_wof) {
            (0, 0)
        } else if is_comp_or_sparse {
            (apparent_bytes, non_sparse_run_alloc)
        } else {
            (apparent_bytes, alloc_bytes_vcn0)
        };

        let (name_off, name_len) = if record_idx == NTFS_ROOT_RECORD_INDEX {
            (0, 0)
        } else {
            push_utf16_as_utf8(&mut self.names, &self.name_utf16_scratch)
        };

        let arena_idx = self.entries.len() as u32;
        self.entries.push(MftEntry {
            parent_record: if record_idx == NTFS_ROOT_RECORD_INDEX {
                u64::MAX
            } else {
                parent_rec
            },
            name_off,
            name_len,
            allocated_bytes: final_alloc,
            apparent_bytes: final_apparent,
            mtime_epoch: mtime,
            flags: final_flags,
            has_data_size: has_data_vcn0,
            is_compressed_or_sparse: is_comp_or_sparse,
            wof_allocated: wof_allocated.unwrap_or(0),
            has_wof,
        });
        self.set_arena_idx(record_idx, arena_idx);
    }

    pub fn records_seen(&self) -> u64 {
        self.records_seen
    }

    /// Reconstructs the Foldblock `FsNode` tree and `ExtensionStat` aggregation
    /// from the flat `$MFT` arena in a single iterative pass (zero recursion).
    pub fn materialize(
        self,
        root_path: &str,
        root_name: &str,
        globset: Option<&GlobSet>,
        apparent_size_sort: bool,
        cancelled: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<MaterializeStats> {
        let Some(root_arena_idx) = self.get_arena_idx(NTFS_ROOT_RECORD_INDEX) else {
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
                skipped_count: 0,
                skipped_paths: Vec::new(),
            });
        };

        let n = self.entries.len();
        let mut first_child = vec![NO_NODE; n];
        let mut next_sibling = vec![NO_NODE; n];

        for (idx, entry) in self.entries.iter().enumerate() {
            if idx as u32 == root_arena_idx || entry.parent_record == u64::MAX {
                continue;
            }
            let Some(p_idx) = self.get_arena_idx(entry.parent_record) else {
                continue;
            };
            if p_idx as usize == idx {
                continue;
            }
            let p_entry = &self.entries[p_idx as usize];
            if (p_entry.flags & NODE_FLAG_DIR) == 0 {
                continue;
            }
            // Never descend into reparse-point directories (junctions/symlinks).
            if (p_entry.flags & super::windows_common::NODE_FLAG_REPARSE) != 0 {
                continue;
            }
            next_sibling[idx] = first_child[p_idx as usize];
            first_child[p_idx as usize] = idx as u32;
        }

        let mut visited_guard = vec![false; n];
        let mut ext_map: HashMap<String, (u64, u64, u64)> = HashMap::with_capacity(512);
        let mut ext_scratch = String::with_capacity(32);
        let mut child_buf: Vec<FsNode> = Vec::with_capacity(4096);
        let mut path_buf = String::with_capacity(512);
        let mut stack: Vec<(u32, bool, usize, usize)> = Vec::with_capacity(1024);
        stack.push((root_arena_idx, false, 0, 0));

        let mut iter_count: u32 = 0;

        while let Some((idx, visited, child_mark, path_mark)) = stack.pop() {
            iter_count = iter_count.wrapping_add(1);
            if (iter_count & 0x3FFF) == 0
                && cancelled.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
            {
                return Err(cancelled_error());
            }

            let entry = &self.entries[idx as usize];
            let is_root = idx == root_arena_idx;
            let raw_name = unsafe {
                std::str::from_utf8_unchecked(
                    &self.names
                        [entry.name_off as usize..(entry.name_off + entry.name_len) as usize],
                )
            };
            let name_str = if is_root { root_name } else { raw_name };
            let is_dir = (entry.flags & NODE_FLAG_DIR) != 0;
            let is_hidden = (entry.flags & super::windows_common::NODE_FLAG_HIDDEN) != 0;
            let is_system = (entry.flags & super::windows_common::NODE_FLAG_SYSTEM) != 0;
            let is_file = (entry.flags & NODE_FLAG_FILE) != 0 || entry.has_wof;

            if !visited {
                if visited_guard[idx as usize] {
                    continue; // Cycle guard
                }
                visited_guard[idx as usize] = true;

                let p_mark = path_buf.len();
                if is_root {
                    path_buf.push_str(root_path);
                } else {
                    if !path_buf.ends_with('\\') {
                        path_buf.push('\\');
                    }
                    path_buf.push_str(name_str);
                }

                // Exclude check relative to root
                if !is_root {
                    if let Some(gs) = globset {
                        let rel = path_buf
                            .strip_prefix(root_path)
                            .unwrap_or(&path_buf)
                            .trim_start_matches('\\');
                        if gs.is_match(rel) || gs.is_match(name_str) {
                            path_buf.truncate(p_mark);
                            continue;
                        }
                    }
                }

                let fc = first_child[idx as usize];
                if fc == NO_NODE {
                    let alloc = if entry.has_wof && entry.wof_allocated > 0 {
                        entry.wof_allocated
                    } else {
                        entry.allocated_bytes
                    };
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
                        if let Some(agg) = ext_map.get_mut(key_ref) {
                            agg.0 = agg.0.saturating_add(alloc);
                            agg.1 = agg.1.saturating_add(entry.apparent_bytes);
                            agg.2 = agg.2.saturating_add(1);
                        } else {
                            ext_map.insert(key_ref.to_string(), (alloc, entry.apparent_bytes, 1));
                        }
                    }
                    let node = FsNode {
                        name: name_str.to_string(),
                        path: path_buf.clone(),
                        is_dir,
                        allocated_bytes: alloc,
                        apparent_bytes: entry.apparent_bytes,
                        file_count: u64::from(is_file),
                        dir_count: 0,
                        mtime_epoch: entry.mtime_epoch,
                        extension: ext,
                        is_hidden,
                        is_system,
                        children: Vec::new(),
                    };
                    path_buf.truncate(p_mark);
                    child_buf.push(node);
                } else {
                    let c_mark = child_buf.len();
                    stack.push((idx, true, c_mark, p_mark));
                    let mut cur = fc;
                    while cur != NO_NODE {
                        stack.push((cur, false, 0, 0));
                        cur = next_sibling[cur as usize];
                    }
                }
            } else {
                let mut alloc = entry.allocated_bytes;
                let mut apparent = entry.apparent_bytes;
                let mut files = u64::from(is_file);
                let mut dirs = 0u64;
                let mut mtime = entry.mtime_epoch;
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
                child_buf.push(FsNode {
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
                });
                path_buf.truncate(path_mark);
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
            skipped_count: 0,
            skipped_paths: Vec::new(),
        })
    }
}

#[inline]
fn eq_utf16_ascii(utf16_le: &[u8], ascii: &[u8]) -> bool {
    if utf16_le.len() != ascii.len() * 2 {
        return false;
    }
    for (i, &b) in ascii.iter().enumerate() {
        if utf16_le[i * 2] != b || utf16_le[i * 2 + 1] != 0 {
            return false;
        }
    }
    true
}

fn fetch_ntfs_file_record(handle: HANDLE, record_num: u64, record_size: usize) -> Option<Vec<u8>> {
    let input = NtfsFileRecordInputBuffer {
        file_reference_number: record_num as i64,
    };
    let out_len = 12 + record_size;
    let mut out_buf = vec![0u8; out_len];
    let mut bytes_ret: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_GET_NTFS_FILE_RECORD,
            (&input as *const NtfsFileRecordInputBuffer).cast(),
            std::mem::size_of::<NtfsFileRecordInputBuffer>() as u32,
            out_buf.as_mut_ptr().cast(),
            out_len as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || bytes_ret < 12 {
        return None;
    }
    let rec_len = read_u32_le(&out_buf, 8) as usize;
    let end = (12 + rec_len).min(out_buf.len());
    Some(out_buf[12..end].to_vec())
}

fn extract_mft_extents_from_record0(handle: HANDLE, vol: &NtfsVolumeDataBuffer) -> Vec<MftExtent> {
    let record_size = vol.bytes_per_file_record_segment as usize;
    let bpc = vol.bytes_per_cluster as u64;
    let valid_len = vol.mft_valid_data_length.max(0) as u64;

    let Some(rec0) = fetch_ntfs_file_record(handle, 0, record_size) else {
        return vec![MftExtent {
            vcn_start_byte: 0,
            lcn_byte: (vol.mft_start_lcn.max(0) as u64).saturating_mul(bpc),
            len_bytes: valid_len,
        }];
    };

    let mut runs_all: Vec<(i64, Vec<DataRun>)> = Vec::new();
    let mut ext_records: Vec<u64> = Vec::new();

    let scan_record =
        |rec: &[u8], out_runs: &mut Vec<(i64, Vec<DataRun>)>, out_exts: &mut Vec<u64>| {
            if rec.len() < 0x30 || &rec[0..4] != b"FILE" {
                return;
            }
            let mut off = read_u16_le(rec, 0x14) as usize;
            while off + 8 <= rec.len() {
                let attr_type = read_u32_le(rec, off);
                if attr_type == ATTR_END {
                    break;
                }
                let attr_len = read_u32_le(rec, off + 4) as usize;
                if attr_len < 16 || off + attr_len > rec.len() || (attr_len & 7) != 0 {
                    break;
                }
                let attr = &rec[off..off + attr_len];
                let non_resident = attr[8] != 0;
                let name_len = attr[9];
                if attr_type == ATTR_DATA && non_resident && name_len == 0 && attr.len() >= 0x40 {
                    let low_vcn = read_i64_le(attr, 0x10);
                    let run_off = read_u16_le(attr, 0x20) as usize;
                    if run_off < attr.len() {
                        out_runs.push((low_vcn, decode_data_runs(&attr[run_off..])));
                    }
                } else if attr_type == ATTR_ATTRIBUTE_LIST && !non_resident {
                    let val_len = read_u32_le(attr, 16) as usize;
                    let val_off = read_u16_le(attr, 20) as usize;
                    if val_off + val_len <= attr.len() {
                        let list = &attr[val_off..val_off + val_len];
                        let mut lo = 0usize;
                        while lo + 26 <= list.len() {
                            let e_type = read_u32_le(list, lo);
                            let e_len = read_u16_le(list, lo + 4) as usize;
                            if e_len < 26 || lo + e_len > list.len() {
                                break;
                            }
                            let e_name_len = list[lo + 6];
                            if e_type == ATTR_DATA && e_name_len == 0 {
                                let ref_rec = read_u64_le(list, lo + 16) & FRN_INDEX_MASK;
                                if ref_rec != 0 && !out_exts.contains(&ref_rec) {
                                    out_exts.push(ref_rec);
                                }
                            }
                            lo += e_len;
                        }
                    }
                }
                off += attr_len;
            }
        };

    scan_record(&rec0, &mut runs_all, &mut ext_records);
    for ext_num in ext_records {
        if let Some(ext_rec) = fetch_ntfs_file_record(handle, ext_num, record_size) {
            let mut dummy = Vec::new();
            scan_record(&ext_rec, &mut runs_all, &mut dummy);
        }
    }

    runs_all.sort_by_key(|(low_vcn, _)| *low_vcn);
    let mut extents = Vec::new();
    let mut remaining = valid_len;
    for (low_vcn, runs) in runs_all {
        let mut vcn_byte = (low_vcn.max(0) as u64).saturating_mul(bpc);
        for r in runs {
            if remaining == 0 {
                break;
            }
            let run_bytes = r.clusters.saturating_mul(bpc);
            if let Some(lcn) = r.lcn {
                let byte_len = run_bytes.min(remaining);
                if byte_len > 0 {
                    extents.push(MftExtent {
                        vcn_start_byte: vcn_byte,
                        lcn_byte: lcn.saturating_mul(bpc),
                        len_bytes: byte_len,
                    });
                    remaining = remaining.saturating_sub(byte_len);
                }
            } else {
                remaining = remaining.saturating_sub(run_bytes);
            }
            vcn_byte = vcn_byte.saturating_add(run_bytes);
        }
    }

    if extents.is_empty() && valid_len > 0 {
        extents.push(MftExtent {
            vcn_start_byte: 0,
            lcn_byte: (vol.mft_start_lcn.max(0) as u64).saturating_mul(bpc),
            len_bytes: valid_len,
        });
    }
    extents
}

/// Attempts direct raw NTFS `$MFT` sequential scan of a volume root (`X:\`).
pub fn try_scan_mft(
    root_clean: &Path,
    root_name: &str,
    globset: Option<&GlobSet>,
    apparent_size_sort: bool,
    progress: Option<&ScanProgressCounters>,
) -> Result<MftAttempt> {
    let Some(drive) = volume_root_drive_letter(root_clean) else {
        return Ok(MftAttempt::Unavailable(
            "Target is not a volume root (e.g. C:\\)".to_string(),
        ));
    };

    let (fs_opt, _) = query_volume_fs_and_cluster(drive);
    match fs_opt.as_deref() {
        Some(fs) if fs.eq_ignore_ascii_case("NTFS") => {}
        Some(other) => {
            return Ok(MftAttempt::Unavailable(format!(
                "Filesystem is {other}, not NTFS"
            )));
        }
        None => {
            return Ok(MftAttempt::Unavailable(
                "Could not determine volume filesystem".to_string(),
            ));
        }
    }

    let dev_path = format!(r"\\.\{drive}:");
    let dev_wide: Vec<u16> = dev_path.encode_utf16().chain(std::iter::once(0)).collect();
    let raw_handle = unsafe {
        CreateFileW(
            dev_wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_NO_BUFFERING | FILE_FLAG_SEQUENTIAL_SCAN,
            std::ptr::null_mut(),
        )
    };
    if raw_handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            return Ok(MftAttempt::Unavailable(
                "Administrator elevation required for direct NTFS $MFT access".to_string(),
            ));
        }
        return Ok(MftAttempt::Unavailable(format!(
            "Failed to open volume {dev_path} (Win32 error {err})"
        )));
    }
    let handle = OwnedHandle(raw_handle);

    let mut vol: NtfsVolumeDataBuffer = unsafe { std::mem::zeroed() };
    let mut bytes_ret: u32 = 0;
    let ok_vol = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            (&mut vol as *mut NtfsVolumeDataBuffer).cast(),
            std::mem::size_of::<NtfsVolumeDataBuffer>() as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        )
    };
    if ok_vol == 0 || vol.bytes_per_file_record_segment == 0 || vol.bytes_per_sector == 0 {
        let err = unsafe { GetLastError() };
        return Ok(MftAttempt::Unavailable(format!(
            "FSCTL_GET_NTFS_VOLUME_DATA failed (Win32 error {err})"
        )));
    }

    let record_size = vol.bytes_per_file_record_segment as usize;
    let sector_size = vol.bytes_per_sector as usize;
    let cluster_size = vol.bytes_per_cluster as u64;
    let mft_valid_len = vol.mft_valid_data_length.max(0) as u64;
    if mft_valid_len == 0 || record_size % sector_size != 0 {
        return Ok(MftAttempt::Unavailable(
            "Invalid NTFS MFT geometry reported by volume".to_string(),
        ));
    }

    let t_start = Instant::now();
    let est_records = (mft_valid_len / record_size as u64) as usize;
    if let Some(p) = progress {
        p.estimated_entries
            .store(est_records as u64, std::sync::atomic::Ordering::Relaxed);
    }

    let extents = extract_mft_extents_from_record0(handle.0, &vol);
    let buf_size = DEFAULT_MFT_BUF_BYTES.div_ceil(record_size) * record_size;
    let Some(mut io_buf) = SectorAlignedBuf::new(buf_size, sector_size.max(4096)) else {
        return Ok(MftAttempt::Unavailable(
            "Failed to allocate aligned $MFT read buffer".to_string(),
        ));
    };

    let mut arena = MftArena::new(sector_size, cluster_size, est_records);
    let mut total_bytes_read: u64 = 0;
    let mut last_progress = Instant::now();

    for extent in extents {
        let mut record_idx = extent.vcn_start_byte / record_size as u64;
        let mut ext_pos: u64 = 0;
        while ext_pos < extent.len_bytes {
            if check_cancelled(progress) {
                return Ok(MftAttempt::Cancelled);
            }
            let seek_off = (extent.lcn_byte + ext_pos) as i64;
            let mut new_pos: i64 = 0;
            let ok_seek = unsafe { SetFilePointerEx(handle.0, seek_off, &mut new_pos, FILE_BEGIN) };
            if ok_seek == 0 {
                break;
            }
            let remaining = extent.len_bytes - ext_pos;
            // Keep read length sector-aligned for FILE_FLAG_NO_BUFFERING
            let raw_want = remaining.min(io_buf.len as u64);
            let aligned_want = raw_want.div_ceil(sector_size as u64) * sector_size as u64;
            let read_want = aligned_want.min(io_buf.len as u64) as u32;

            let mut read_got: u32 = 0;
            let ok_read = unsafe {
                ReadFile(
                    handle.0,
                    io_buf.as_mut_slice().as_mut_ptr(),
                    read_want,
                    &mut read_got,
                    std::ptr::null_mut(),
                )
            };
            if ok_read == 0 || read_got == 0 {
                break;
            }
            let usable = (read_got as u64).min(remaining) as usize;
            let slice = &mut io_buf.as_mut_slice()[..usable];

            let mut rec_off = 0usize;
            while rec_off + record_size <= usable {
                arena.ingest_record(
                    record_idx,
                    &mut slice[rec_off..rec_off + record_size],
                    false,
                );
                record_idx += 1;
                rec_off += record_size;
            }

            ext_pos += usable as u64;
            total_bytes_read += usable as u64;

            if let Some(p) = progress {
                if last_progress.elapsed().as_millis() >= 64 {
                    p.entries_seen
                        .store(arena.records_seen(), std::sync::atomic::Ordering::Relaxed);
                    p.files_seen.store(
                        arena.entries.len() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    last_progress = Instant::now();
                }
            }
        }
    }

    if let Some(p) = progress {
        p.entries_seen
            .store(arena.records_seen(), std::sync::atomic::Ordering::Relaxed);
    }

    let read_parse_ms = t_start.elapsed().as_millis() as u64;
    if check_cancelled(progress) {
        return Ok(MftAttempt::Cancelled);
    }

    let records_seen = arena.records_seen();
    let t_mat = Instant::now();
    let root_str = root_clean.to_string_lossy().into_owned();
    let stats = arena.materialize(
        &root_str,
        root_name,
        globset,
        apparent_size_sort,
        progress.map(|p| &p.cancelled),
    )?;
    let materialize_ms = t_mat.elapsed().as_millis() as u64;

    Ok(MftAttempt::Ok {
        stats: Box::new(stats),
        read_parse_ms,
        materialize_ms,
        mft_bytes_read: total_bytes_read,
        records_seen,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_u16(buf: &mut [u8], off: usize, v: u16) {
        buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }
    fn write_u32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn write_u64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }
    fn write_i64(buf: &mut [u8], off: usize, v: i64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn apply_test_usa(rec: &mut [u8], usn: u16) {
        let usa_off = 0x30usize;
        write_u16(rec, 0x04, usa_off as u16);
        write_u16(rec, 0x06, 3); // 1 USN + 2 sectors (1024 / 512)
        write_u16(rec, usa_off, usn);
        let s0_end = [rec[510], rec[511]];
        let s1_end = [rec[1022], rec[1023]];
        rec[usa_off + 2..usa_off + 4].copy_from_slice(&s0_end);
        rec[usa_off + 4..usa_off + 6].copy_from_slice(&s1_end);
        write_u16(rec, 510, usn);
        write_u16(rec, 1022, usn);
    }

    fn make_base_record(flags: u16, base_frn: u64) -> Vec<u8> {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        write_u16(&mut rec, 0x14, 0x38); // first_attr_offset after USA
        write_u16(&mut rec, 0x16, flags);
        write_u64(&mut rec, 0x20, base_frn);
        write_u32(&mut rec, 0x38, ATTR_END);
        rec
    }

    fn append_attr(rec: &mut [u8], off: &mut usize, attr: &[u8]) {
        assert!(*off + attr.len() + 4 <= rec.len());
        rec[*off..*off + attr.len()].copy_from_slice(attr);
        *off += attr.len();
        write_u32(rec, *off, ATTR_END);
    }

    fn make_std_info(attrs: u32, mtime_ft: u64) -> Vec<u8> {
        let content_len = 0x30usize;
        let attr_len = (0x18 + content_len + 7) & !7;
        let mut a = vec![0u8; attr_len];
        write_u32(&mut a, 0, ATTR_STANDARD_INFORMATION);
        write_u32(&mut a, 4, attr_len as u32);
        a[8] = 0; // resident
        write_u32(&mut a, 16, content_len as u32);
        write_u16(&mut a, 20, 0x18);
        write_u64(&mut a, 0x18 + 0x08, mtime_ft);
        write_u32(&mut a, 0x18 + 0x20, attrs);
        a
    }

    fn make_file_name(parent_rec: u64, name: &str, ns: u8, attrs: u32) -> Vec<u8> {
        let u16s: Vec<u16> = name.encode_utf16().collect();
        let content_len = 0x42 + u16s.len() * 2;
        let attr_len = (0x18 + content_len + 7) & !7;
        let mut a = vec![0u8; attr_len];
        write_u32(&mut a, 0, ATTR_FILE_NAME);
        write_u32(&mut a, 4, attr_len as u32);
        a[8] = 0;
        write_u32(&mut a, 16, content_len as u32);
        write_u16(&mut a, 20, 0x18);
        write_u64(&mut a, 0x18, parent_rec | (1u64 << 48));
        write_u32(&mut a, 0x18 + 0x38, attrs);
        a[0x18 + 0x40] = u16s.len() as u8;
        a[0x18 + 0x41] = ns;
        for (i, u) in u16s.iter().enumerate() {
            write_u16(&mut a, 0x18 + 0x42 + i * 2, *u);
        }
        a
    }

    fn make_resident_data(bytes: &[u8]) -> Vec<u8> {
        let attr_len = (0x18 + bytes.len() + 7) & !7;
        let mut a = vec![0u8; attr_len];
        write_u32(&mut a, 0, ATTR_DATA);
        write_u32(&mut a, 4, attr_len as u32);
        a[8] = 0; // resident
        write_u32(&mut a, 16, bytes.len() as u32);
        write_u16(&mut a, 20, 0x18);
        a[0x18..0x18 + bytes.len()].copy_from_slice(bytes);
        a
    }

    fn make_non_resident_data(
        low_vcn: i64,
        apparent: i64,
        allocated: i64,
        runs: &[u8],
        flags: u16,
    ) -> Vec<u8> {
        let run_off = if flags != 0 { 0x48usize } else { 0x40usize };
        let attr_len = (run_off + runs.len() + 7) & !7;
        let mut a = vec![0u8; attr_len];
        write_u32(&mut a, 0, ATTR_DATA);
        write_u32(&mut a, 4, attr_len as u32);
        a[8] = 1; // non-resident
        write_u16(&mut a, 12, flags);
        write_i64(&mut a, 0x10, low_vcn);
        write_u16(&mut a, 0x20, run_off as u16);
        if flags != 0 {
            write_u16(&mut a, 0x22, 4); // compression unit
            write_i64(&mut a, 0x40, allocated);
        }
        write_i64(&mut a, 0x28, allocated);
        write_i64(&mut a, 0x30, apparent);
        write_i64(&mut a, 0x38, apparent);
        a[run_off..run_off + runs.len()].copy_from_slice(runs);
        a
    }

    #[test]
    fn decodes_data_runs_including_negative_lcn_and_sparse() {
        // Run 1: len=16 (0x10, 1 byte), lcn=+100 (0x64, 1 byte) -> header 0x11
        // Run 2: len=8 (0x08, 1 byte), sparse -> header 0x01
        // Run 3: len=4 (0x04, 1 byte), lcn_delta=-50 (0xCE, 1 byte signed) -> header 0x11
        let raw = [0x11, 0x10, 0x64, 0x01, 0x08, 0x11, 0x04, 0xCE, 0x00];
        let runs = decode_data_runs(&raw);
        assert_eq!(
            runs,
            vec![
                DataRun {
                    lcn: Some(100),
                    clusters: 16
                },
                DataRun {
                    lcn: None,
                    clusters: 8
                },
                DataRun {
                    lcn: Some(50),
                    clusters: 4
                },
            ]
        );
        assert_eq!(sum_non_sparse_run_bytes(&raw, 4096), (16 + 4) * 4096);
    }

    #[test]
    fn parses_synthetic_mft_with_fixups_namespaces_hidden_reparse_and_extensions() {
        let mut arena = MftArena::new(512, 4096, 128);
        let ft_2025 = 133_800_000_000_000_000u64;

        // Record 5: root directory
        let mut root = make_base_record(MFT_RECORD_IN_USE | MFT_RECORD_IS_DIR, 0);
        let mut off = 0x38;
        append_attr(&mut root, &mut off, &make_std_info(0x10, ft_2025));
        append_attr(
            &mut root,
            &mut off,
            &make_file_name(5, ".", FN_NAMESPACE_WIN32_AND_DOS, 0x10),
        );
        apply_test_usa(&mut root, 7);
        arena.ingest_record(5, &mut root, false);

        // Record 30: normal directory "Data"
        let mut dir_data = make_base_record(MFT_RECORD_IN_USE | MFT_RECORD_IS_DIR, 0);
        off = 0x38;
        append_attr(&mut dir_data, &mut off, &make_std_info(0x10, ft_2025));
        append_attr(
            &mut dir_data,
            &mut off,
            &make_file_name(5, "Data", FN_NAMESPACE_WIN32, 0x10),
        );
        apply_test_usa(&mut dir_data, 8);
        arena.ingest_record(30, &mut dir_data, false);

        // Record 31: file with DOS 8.3 name listed first, then Win32 long name
        // Also resident $DATA (120 bytes -> apparent=120, alloc=0)
        let mut small = make_base_record(MFT_RECORD_IN_USE, 0);
        off = 0x38;
        append_attr(&mut small, &mut off, &make_std_info(0x02 | 0x04, ft_2025)); // HIDDEN | SYSTEM
        append_attr(
            &mut small,
            &mut off,
            &make_file_name(30, "SHORTN~1.TXT", FN_NAMESPACE_DOS, 0x06),
        );
        append_attr(
            &mut small,
            &mut off,
            &make_file_name(30, "pagefile_meta.txt", FN_NAMESPACE_WIN32, 0x06),
        );
        append_attr(&mut small, &mut off, &make_resident_data(&[b'a'; 120]));
        apply_test_usa(&mut small, 9);
        arena.ingest_record(31, &mut small, false);

        // Record 32: fragmented/sparse non-resident file with extension record 33
        // Run 1 in base: 2 real clusters (8192 B) + 4 sparse clusters
        let mut big = make_base_record(MFT_RECORD_IN_USE, 0);
        off = 0x38;
        append_attr(&mut big, &mut off, &make_std_info(0x200, ft_2025)); // SPARSE
        append_attr(
            &mut big,
            &mut off,
            &make_file_name(30, "sparse.bin", FN_NAMESPACE_WIN32, 0x200),
        );
        append_attr(
            &mut big,
            &mut off,
            &make_non_resident_data(
                0,
                40_000,
                40_960,
                &[0x11, 0x02, 0x10, 0x01, 0x04, 0x00],
                ATTR_FLAG_SPARSE,
            ),
        );
        apply_test_usa(&mut big, 10);
        arena.ingest_record(32, &mut big, false);

        // Record 33: extension record belonging to base record 32 (+1 real cluster = 4096 B)
        let mut ext = make_base_record(MFT_RECORD_IN_USE, 32 | (1u64 << 48));
        off = 0x38;
        append_attr(
            &mut ext,
            &mut off,
            &make_non_resident_data(6, 0, 0, &[0x11, 0x01, 0x20, 0x00], ATTR_FLAG_SPARSE),
        );
        apply_test_usa(&mut ext, 11);
        arena.ingest_record(33, &mut ext, false);

        // Record 34: reparse-point junction dir "Junction" with a child 35 that MUST NOT be counted
        let mut junc = make_base_record(MFT_RECORD_IN_USE | MFT_RECORD_IS_DIR, 0);
        off = 0x38;
        append_attr(&mut junc, &mut off, &make_std_info(0x10 | 0x400, ft_2025));
        append_attr(
            &mut junc,
            &mut off,
            &make_file_name(5, "Junction", FN_NAMESPACE_WIN32, 0x410),
        );
        apply_test_usa(&mut junc, 12);
        arena.ingest_record(34, &mut junc, false);

        let mut junc_child = make_base_record(MFT_RECORD_IN_USE, 0);
        off = 0x38;
        append_attr(&mut junc_child, &mut off, &make_std_info(0x20, ft_2025));
        append_attr(
            &mut junc_child,
            &mut off,
            &make_file_name(34, "ignored.dat", FN_NAMESPACE_WIN32, 0x20),
        );
        append_attr(
            &mut junc_child,
            &mut off,
            &make_non_resident_data(0, 999_999, 1_000_000, &[0x11, 0x10, 0x30, 0x00], 0),
        );
        apply_test_usa(&mut junc_child, 13);
        arena.ingest_record(35, &mut junc_child, false);

        let stats = arena
            .materialize(r"C:\", r"C:\", None, false, None)
            .unwrap();
        assert_eq!(stats.tree.file_count, 2);
        assert_eq!(stats.tree.apparent_bytes, 40_120);
        // 0 (resident) + (2 + 1) * 4096 (sparse base + extension) = 12_288
        assert_eq!(stats.tree.allocated_bytes, 12_288);

        let data_dir = stats
            .tree
            .children
            .iter()
            .find(|c| c.name == "Data")
            .unwrap();
        let small_node = data_dir
            .children
            .iter()
            .find(|c| c.name == "pagefile_meta.txt")
            .unwrap();
        assert!(small_node.is_hidden);
        assert!(small_node.is_system);
        assert_eq!(small_node.apparent_bytes, 120);
        assert_eq!(small_node.allocated_bytes, 0);
        let big_node = data_dir
            .children
            .iter()
            .find(|c| c.name == "sparse.bin")
            .unwrap();
        assert_eq!(big_node.allocated_bytes, 12_288);
    }
}
