use std::path::Path;
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_HANDLE_EOF, GENERIC_READ, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use super::windows_common::{query_volume_fs_and_cluster, volume_root_drive_letter};

pub const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
pub const FSCTL_ENUM_USN_DATA: u32 = 0x0009_00B0;

#[repr(C)]
struct UsnJournalDataV0 {
    usn_journal_id: u64,
    first_usn: i64,
    next_usn: i64,
    lowest_valid_usn: i64,
    max_usn: i64,
    maximum_size: u64,
    allocation_delta: u64,
}

#[repr(C)]
struct MftEnumDataV0 {
    start_file_reference_number: u64,
    low_usn: i64,
    high_usn: i64,
}

pub struct UsnEnumSummary {
    pub entry_count: u64,
    pub dir_count: u64,
    pub file_count: u64,
    pub hidden_count: u64,
    pub system_count: u64,
    pub reparse_count: u64,
    pub next_usn: i64,
    pub journal_id: u64,
    pub elapsed_ms: u64,
}

pub enum UsnAttempt {
    Ok(UsnEnumSummary),
    Unavailable(String),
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

/// Prototypes NTFS volume enumeration via `FSCTL_ENUM_USN_DATA`.
///
/// NOTE: `FSCTL_ENUM_USN_DATA` returns FRN, parent FRN, attributes, and name *without*
/// file sizes (`EndOfFile` / `AllocationSize`). Building a full disk-usage tree from USN
/// alone would require a follow-up `OpenFileById` + `GetFileInformationByHandleEx` call per
/// file (hundreds of thousands of random syscalls), making it dramatically slower than
/// direct `$MFT` reads (`windows_mft.rs`) for full-drive scans. It is ideal for benchmarking
/// raw enumeration throughput and potential incremental-rescan USN checkpoint experiments.
pub fn try_enum_usn_data(root_clean: &Path) -> UsnAttempt {
    let Some(drive) = volume_root_drive_letter(root_clean) else {
        return UsnAttempt::Unavailable("Target is not a volume root".to_string());
    };
    let (fs_opt, _) = query_volume_fs_and_cluster(drive);
    if !fs_opt
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("NTFS"))
    {
        return UsnAttempt::Unavailable("Volume is not NTFS".to_string());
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
            0,
            std::ptr::null_mut(),
        )
    };
    if raw_handle == INVALID_HANDLE_VALUE {
        let err = unsafe { GetLastError() };
        return UsnAttempt::Unavailable(if err == ERROR_ACCESS_DENIED {
            "Administrator elevation required for FSCTL_ENUM_USN_DATA".to_string()
        } else {
            format!("CreateFileW({dev_path}) failed with Win32 error {err}")
        });
    }
    let handle = OwnedHandle(raw_handle);

    let mut journal: UsnJournalDataV0 = unsafe { std::mem::zeroed() };
    let mut bytes_ret: u32 = 0;
    let ok_q = unsafe {
        DeviceIoControl(
            handle.0,
            FSCTL_QUERY_USN_JOURNAL,
            std::ptr::null(),
            0,
            (&mut journal as *mut UsnJournalDataV0).cast(),
            std::mem::size_of::<UsnJournalDataV0>() as u32,
            &mut bytes_ret,
            std::ptr::null_mut(),
        )
    };
    let high_usn = if ok_q != 0 {
        journal.next_usn
    } else {
        i64::MAX
    };

    let t_start = Instant::now();
    let mut med = MftEnumDataV0 {
        start_file_reference_number: 0,
        low_usn: 0,
        high_usn,
    };
    let mut buf = vec![0u8; 4 * 1024 * 1024]; // 4 MiB output buffer
    let mut entry_count = 0u64;
    let mut dir_count = 0u64;
    let mut file_count = 0u64;
    let mut hidden_count = 0u64;
    let mut system_count = 0u64;
    let mut reparse_count = 0u64;

    loop {
        bytes_ret = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_ENUM_USN_DATA,
                (&med as *const MftEnumDataV0).cast(),
                std::mem::size_of::<MftEnumDataV0>() as u32,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut bytes_ret,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let err = unsafe { GetLastError() };
            if err == ERROR_HANDLE_EOF {
                break;
            }
            return UsnAttempt::Unavailable(format!(
                "FSCTL_ENUM_USN_DATA failed with Win32 error {err}"
            ));
        }
        if bytes_ret <= 8 {
            break;
        }
        let next_start = u64::from_le_bytes(buf[0..8].try_into().unwrap());
        let mut off = 8usize;
        let limit = bytes_ret as usize;
        while off + 60 <= limit {
            let rec_len = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
            if rec_len < 60 || off + rec_len > limit {
                break;
            }
            let major = u16::from_le_bytes(buf[off + 4..off + 6].try_into().unwrap());
            let attrs = if major == 3 && off + 0x48 <= limit {
                u32::from_le_bytes(buf[off + 0x44..off + 0x48].try_into().unwrap())
            } else {
                u32::from_le_bytes(buf[off + 0x34..off + 0x38].try_into().unwrap())
            };
            entry_count += 1;
            if (attrs & 0x10) != 0 {
                dir_count += 1;
            } else {
                file_count += 1;
            }
            if (attrs & 0x02) != 0 {
                hidden_count += 1;
            }
            if (attrs & 0x04) != 0 {
                system_count += 1;
            }
            if (attrs & 0x400) != 0 {
                reparse_count += 1;
            }
            off += rec_len;
        }
        if next_start <= med.start_file_reference_number {
            break;
        }
        med.start_file_reference_number = next_start;
    }

    UsnAttempt::Ok(UsnEnumSummary {
        entry_count,
        dir_count,
        file_count,
        hidden_count,
        system_count,
        reparse_count,
        next_usn: journal.next_usn,
        journal_id: journal.usn_journal_id,
        elapsed_ms: t_start.elapsed().as_millis() as u64,
    })
}
