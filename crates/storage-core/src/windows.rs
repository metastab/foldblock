use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::apps::{AppPathKind, AppSourceKind, AppStoragePath, InstalledApp};
use crate::cleanup::directory_size_bytes;
use crate::error::{Result, StorageError};
use crate::model::{BlockDevice, SmartHealth};

/// Removes Windows verbatim `\\?\` UNC prefix from canonicalized paths.
pub fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}

pub fn windows_system_drive_root() -> String {
    let drive = std::env::var("SystemDrive")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "C:".to_string());
    let trimmed = drive.trim().trim_end_matches(['\\', '/']);
    format!(r"{trimmed}\")
}

pub fn is_windows_system_drive(mount_point: &str) -> bool {
    let sys_root = windows_system_drive_root();
    let norm = format!(r"{}\", mount_point.trim().trim_end_matches(['\\', '/']));
    norm.eq_ignore_ascii_case(&sys_root) || norm.eq_ignore_ascii_case(r"C:\")
}

pub fn is_windows_protected_analyzer_path(path: &Path) -> bool {
    let clean = strip_windows_verbatim_prefix(path);
    let raw = clean
        .to_string_lossy()
        .replace('/', r"\")
        .trim_end_matches('\\')
        .to_ascii_lowercase();

    // Drive roots like "c:"
    if raw.len() == 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return true;
    }

    let sys_drive = windows_system_drive_root()
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    let protected = [
        format!(r"{sys_drive}\windows"),
        format!(r"{sys_drive}\windows\system32"),
        format!(r"{sys_drive}\windows\syswow64"),
        format!(r"{sys_drive}\program files"),
        format!(r"{sys_drive}\program files (x86)"),
        format!(r"{sys_drive}\programdata"),
        format!(r"{sys_drive}\users"),
        r"c:\windows".to_string(),
        r"c:\windows\system32".to_string(),
        r"c:\program files".to_string(),
        r"c:\program files (x86)".to_string(),
        r"c:\programdata".to_string(),
        r"c:\users".to_string(),
    ];

    protected.iter().any(|p| p == &raw)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    One(T),
    Many(Vec<T>),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(item) => vec![item],
            Self::Many(items) => items,
        }
    }
}

fn de_one_or_many<'de, D, T>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    Ok(Option::<OneOrMany<T>>::deserialize(deserializer)?
        .map(OneOrMany::into_vec)
        .unwrap_or_default())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWinDisk {
    device_id: Option<String>,
    friendly_name: Option<String>,
    media_type: Option<String>,
    bus_type: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    serial_number: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWinPartition {
    disk_number: Option<u32>,
    partition_number: Option<u32>,
    drive_letter: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(rename = "Type")]
    part_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWinVolume {
    drive_letter: Option<String>,
    file_system: Option<String>,
    file_system_label: Option<String>,
    #[serde(default)]
    size: Option<u64>,
    #[serde(default)]
    size_remaining: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawWinDevicesPayload {
    #[serde(default, deserialize_with = "de_one_or_many")]
    disks: Vec<RawWinDisk>,
    #[serde(default, deserialize_with = "de_one_or_many")]
    partitions: Vec<RawWinPartition>,
    #[serde(default, deserialize_with = "de_one_or_many")]
    volumes: Vec<RawWinVolume>,
}

fn normalize_drive_letter(raw: Option<&str>) -> Option<char> {
    raw.and_then(|s| s.trim().chars().next())
        .filter(|c| c.is_ascii_alphabetic())
        .map(|c| c.to_ascii_uppercase())
}

pub fn parse_windows_devices_json(json_str: &str) -> Result<Vec<BlockDevice>> {
    let trimmed = json_str.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    let payload: RawWinDevicesPayload =
        serde_json::from_str(trimmed).map_err(|e| StorageError::Parse {
            context: "Windows Get-PhysicalDisk JSON".to_string(),
            message: e.to_string(),
        })?;

    let mut vol_by_letter: HashMap<char, &RawWinVolume> = HashMap::new();
    for v in &payload.volumes {
        if let Some(ch) = normalize_drive_letter(v.drive_letter.as_deref()) {
            vol_by_letter.insert(ch, v);
        }
    }

    let mut parts_by_disk: HashMap<u32, Vec<&RawWinPartition>> = HashMap::new();
    for p in &payload.partitions {
        if let Some(dn) = p.disk_number {
            parts_by_disk.entry(dn).or_default().push(p);
        }
    }

    let mut disks = Vec::with_capacity(payload.disks.len());
    for d in payload.disks {
        let dev_id = d
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("0")
            .to_string();
        let disk_num = dev_id.parse::<u32>().ok();
        let bus = d
            .bus_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Unknown"))
            .map(|s| s.to_ascii_lowercase());
        let media = d
            .media_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Unspecified"))
            .map(ToString::to_string);
        let is_usb = bus.as_deref() == Some("usb");

        let mut children = Vec::new();
        if let Some(dn) = disk_num {
            if let Some(mut parts) = parts_by_disk.remove(&dn) {
                parts.sort_by_key(|p| p.partition_number.unwrap_or(0));
                for p in parts {
                    let part_num = p.partition_number.unwrap_or(0);
                    let letter = normalize_drive_letter(p.drive_letter.as_deref());
                    let vol = letter.and_then(|c| vol_by_letter.get(&c).copied());
                    let mountpoints = letter.map(|c| vec![format!(r"{c}:\")]).unwrap_or_default();
                    let size = vol.and_then(|v| v.size).or(p.size);
                    let fsavail = vol.and_then(|v| v.size_remaining);
                    let fsused = match (size, fsavail) {
                        (Some(tot), Some(avail)) => Some(tot.saturating_sub(avail)),
                        _ => None,
                    };
                    let part_kname = letter
                        .map(|c| format!("{c}:"))
                        .unwrap_or_else(|| format!("disk{dn}p{part_num}"));

                    children.push(BlockDevice {
                        name: letter
                            .map(|c| format!("{c}:"))
                            .unwrap_or_else(|| format!("Partition {part_num}")),
                        kname: part_kname.clone(),
                        path: letter
                            .map(|c| format!(r"{c}:\"))
                            .unwrap_or_else(|| format!(r"\\.\PhysicalDrive{dn}#p{part_num}")),
                        uuid: None,
                        partuuid: None,
                        fstype: vol
                            .and_then(|v| v.file_system.clone())
                            .or_else(|| p.part_type.clone()),
                        fsver: media.clone(),
                        label: vol
                            .and_then(|v| v.file_system_label.clone())
                            .filter(|s| !s.is_empty()),
                        mountpoints,
                        size,
                        fsused,
                        fsavail,
                        rm: is_usb,
                        ro: false,
                        dev_type: "part".to_string(),
                        tran: bus.clone(),
                        model: None,
                        serial: None,
                        children: Vec::new(),
                    });
                }
            }
        }

        disks.push(BlockDevice {
            name: format!("Disk {dev_id}"),
            kname: format!("PhysicalDrive{dev_id}"),
            path: format!(r"\\.\PhysicalDrive{dev_id}"),
            uuid: None,
            partuuid: None,
            fstype: None,
            fsver: media,
            label: None,
            mountpoints: Vec::new(),
            size: d.size,
            fsused: None,
            fsavail: None,
            rm: is_usb,
            ro: false,
            dev_type: "disk".to_string(),
            tran: bus,
            model: d
                .friendly_name
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            serial: d
                .serial_number
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            children,
        });
    }

    Ok(disks)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawWinSmartPayload {
    device: Option<String>,
    friendly_name: Option<String>,
    serial_number: Option<String>,
    bus_type: Option<String>,
    health_status: Option<String>,
    operational_status: Option<String>,
    temperature: Option<i64>,
    power_on_hours: Option<u64>,
    wear: Option<u8>,
    read_errors_total: Option<u64>,
    write_errors_total: Option<u64>,
}

pub fn parse_windows_smart_json(device_fallback: &str, json_str: &str) -> Result<SmartHealth> {
    let raw: RawWinSmartPayload =
        serde_json::from_str(json_str.trim()).map_err(|e| StorageError::Parse {
            context: "Windows StorageReliabilityCounter JSON".to_string(),
            message: e.to_string(),
        })?;

    let health = raw.health_status.as_deref().unwrap_or("Unknown").trim();
    let passed = health.eq_ignore_ascii_case("Healthy");
    let mut warnings = Vec::new();
    if !passed && !health.is_empty() {
        warnings.push(format!("Windows HealthStatus: {health}"));
    }
    if let Some(op) = raw
        .operational_status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("OK"))
    {
        warnings.push(format!("OperationalStatus: {op}"));
    }

    let wear_level_remaining_pct = raw.wear.map(|w| 100u8.saturating_sub(w.min(100)));
    if let Some(w) = raw.wear {
        if w >= 90 {
            warnings.push(format!("SSD wear at {w}%"));
        }
    }

    let media_errors = match (raw.read_errors_total, raw.write_errors_total) {
        (None, None) => None,
        (r, w) => {
            let total = r.unwrap_or(0).saturating_add(w.unwrap_or(0));
            if total > 0 {
                warnings.push(format!(
                    "Storage reliability counter reported {total} I/O error(s)"
                ));
            }
            Some(total)
        }
    };

    if let Some(temp) = raw.temperature {
        if temp >= 75 {
            warnings.push(format!("High drive temperature: {temp}°C"));
        }
    }

    Ok(SmartHealth {
        device: raw
            .device
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| device_fallback.to_string()),
        model_name: raw
            .friendly_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        serial_number: raw
            .serial_number
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        protocol: raw
            .bus_type
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        passed,
        temperature_celsius: raw.temperature,
        power_on_hours: raw.power_on_hours,
        nvme_percentage_used: raw.wear,
        wear_level_remaining_pct,
        media_errors,
        warnings,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RawWinUninstallEntry {
    pub display_name: Option<String>,
    pub display_version: Option<String>,
    pub publisher: Option<String>,
    #[serde(default)]
    pub estimated_size: Option<u64>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub quiet_uninstall_string: Option<String>,
    #[serde(default)]
    pub system_component: Option<u32>,
    #[serde(rename = "PSChildName")]
    pub child_name: Option<String>,
    #[serde(rename = "PSPath")]
    pub ps_path: Option<String>,
}

fn is_windows_protected_app(name: &str, publisher: Option<&str>) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let pub_lower = publisher.unwrap_or("").to_ascii_lowercase();
    lower.contains("microsoft edge webview2 runtime")
        || lower.contains("microsoft visual c++")
        || lower.starts_with("windows sdk")
        || lower.starts_with("windows driver package")
        || (lower.starts_with("update for") && pub_lower.contains("microsoft"))
}

fn sanitize_slug_tokens(raw: &str) -> Vec<String> {
    let lower = raw.trim().to_ascii_lowercase();
    let mut out = Vec::new();
    if !lower.is_empty() {
        out.push(lower.clone());
    }
    for sep in [' ', '-', '_', ':'] {
        if let Some(first) = lower.split(sep).next() {
            if first.len() >= 4 {
                out.push(first.to_string());
            }
        }
    }
    out
}

pub fn parse_windows_uninstall_json(
    json_str: &str,
    local_appdata: Option<&Path>,
    roaming_appdata: Option<&Path>,
) -> Result<Vec<InstalledApp>> {
    let trimmed = json_str.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    let items: Vec<RawWinUninstallEntry> =
        match serde_json::from_str::<OneOrMany<RawWinUninstallEntry>>(trimmed) {
            Ok(v) => v.into_vec(),
            Err(e) => {
                return Err(StorageError::Parse {
                    context: "Windows Uninstall Registry JSON".to_string(),
                    message: e.to_string(),
                })
            }
        };

    let index_dirs = |base: Option<&Path>| -> BTreeMap<String, (PathBuf, u64)> {
        let mut map = BTreeMap::new();
        let Some(root) = base else {
            return map;
        };
        let Ok(entries) = std::fs::read_dir(root) else {
            return map;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                map.insert(name.to_ascii_lowercase(), (path, 0));
            }
        }
        map
    };

    let mut local_dirs = index_dirs(local_appdata);
    let mut roaming_dirs = index_dirs(roaming_appdata);

    let mut dedup: HashSet<String> = HashSet::new();
    let mut apps = Vec::new();

    for entry in items {
        if entry.system_component == Some(1) {
            continue;
        }
        let Some(name) = entry
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
        else {
            continue;
        };
        let version = entry
            .display_version
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let dedup_key = format!(
            "{}|{}",
            name.to_ascii_lowercase(),
            version.to_ascii_lowercase()
        );
        if !dedup.insert(dedup_key) {
            continue;
        }

        let is_user_scope = entry
            .ps_path
            .as_deref()
            .is_some_and(|p| p.contains("HKEY_CURRENT_USER"));
        let source = if is_user_scope {
            AppSourceKind::LocalDesktop
        } else {
            AppSourceKind::PacmanRepo
        };

        let key_id = entry
            .child_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&name)
            .to_string();

        let mut system_bytes = entry.estimated_size.unwrap_or(0).saturating_mul(1024);
        if system_bytes == 0 {
            if let Some(loc) = entry
                .install_location
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let p = Path::new(loc);
                if p.is_dir() && !is_windows_protected_analyzer_path(p) {
                    system_bytes = directory_size_bytes(p);
                }
            }
        }

        let mut slugs: HashSet<String> = HashSet::new();
        for tok in sanitize_slug_tokens(&name) {
            slugs.insert(tok);
        }

        let mut cache_paths = Vec::new();
        let mut storage_paths = Vec::new();
        let mut matched_paths = HashSet::new();

        for slug in &slugs {
            if let Some((path, cached_sz)) = local_dirs.get_mut(slug) {
                let p_str = path.to_string_lossy().into_owned();
                if matched_paths.insert(p_str.clone()) {
                    if *cached_sz == 0 {
                        *cached_sz = directory_size_bytes(path);
                    }
                    let mut sub_cache_sum = 0u64;
                    for sub_name in ["Cache", "Code Cache", "GPUCache", "Crashpad"] {
                        let sub = path.join(sub_name);
                        if sub.is_dir() {
                            let sub_sz = directory_size_bytes(&sub);
                            sub_cache_sum = sub_cache_sum.saturating_add(sub_sz);
                            cache_paths.push(AppStoragePath {
                                kind: AppPathKind::Cache,
                                path: sub.to_string_lossy().into_owned(),
                                size_bytes: sub_sz,
                            });
                        }
                    }
                    let rem = cached_sz.saturating_sub(sub_cache_sum);
                    if rem > 0 || cache_paths.is_empty() {
                        storage_paths.push(AppStoragePath {
                            kind: AppPathKind::Data,
                            path: p_str,
                            size_bytes: if rem > 0 { rem } else { *cached_sz },
                        });
                    }
                }
            }
            if let Some((path, cached_sz)) = roaming_dirs.get_mut(slug) {
                let p_str = path.to_string_lossy().into_owned();
                if matched_paths.insert(p_str.clone()) {
                    if *cached_sz == 0 {
                        *cached_sz = directory_size_bytes(path);
                    }
                    storage_paths.push(AppStoragePath {
                        kind: AppPathKind::Config,
                        path: p_str,
                        size_bytes: *cached_sz,
                    });
                }
            }
        }

        let cache_bytes: u64 = cache_paths.iter().map(|p| p.size_bytes).sum();
        let storage_bytes: u64 = storage_paths.iter().map(|p| p.size_bytes).sum();
        let total_bytes = system_bytes
            .saturating_add(cache_bytes)
            .saturating_add(storage_bytes);

        let desc = entry
            .publisher
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Installed Windows application")
            .to_string();

        let is_protected = is_windows_protected_app(&name, entry.publisher.as_deref());

        apps.push(InstalledApp {
            id: format!("win:{key_id}"),
            name,
            package_name: Some(key_id),
            version,
            description: desc,
            source,
            is_gui_app: true,
            is_explicit: true,
            is_protected,
            system_bytes,
            cache_bytes,
            storage_bytes,
            total_bytes,
            desktop_files: Vec::new(),
            cache_paths,
            storage_paths,
            local_artifact_paths: Vec::new(),
        });
    }

    Ok(apps)
}

#[cfg(target_os = "windows")]
mod imp {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Component, Path, PathBuf};
    use std::process::Command;

    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::{
        GetCompressedFileSizeW, GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW,
        GetVolumeInformationW, INVALID_FILE_SIZE,
    };
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHQueryRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI,
        SHERB_NOSOUND, SHQUERYRBINFO,
    };

    use super::{
        is_windows_system_drive, parse_windows_devices_json, parse_windows_smart_json,
        parse_windows_uninstall_json, strip_windows_verbatim_prefix, OneOrMany,
        RawWinUninstallEntry,
    };
    use crate::apps::InstalledApp;
    use crate::cleanup::{directory_size_bytes, CleanupScanEnv};
    use crate::error::{Result, StorageError};
    use crate::model::{
        BlockDevice, CleanupItem, CleanupTargetKind, MountInfo, RiskTier, SmartHealth,
    };
    use crate::mountinfo::StatVfsBytes;

    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;
    const DRIVE_UNKNOWN: u32 = 0;
    const DRIVE_NO_ROOT_DIR: u32 = 1;

    pub fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn wide_buf_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    pub fn run_powershell_hidden(script: &str) -> Result<String> {
        let full = format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $ProgressPreference = 'SilentlyContinue'; {script}"
        );
        let out = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &full,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| StorageError::CommandFailed {
                program: "powershell.exe".to_string(),
                code: None,
                stderr: e.to_string(),
            })?;
        if !out.status.success() {
            return Err(StorageError::CommandFailed {
                program: "powershell.exe".to_string(),
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    pub fn enumerate_windows_mounts() -> Result<Vec<MountInfo>> {
        let needed = unsafe { GetLogicalDriveStringsW(0, std::ptr::null_mut()) };
        if needed == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        let mut buf = vec![0u16; (needed as usize) + 2];
        let written = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) };
        if written == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }

        let mut mounts = Vec::new();
        let mut offset = 0usize;
        let limit = written as usize;
        let mut idx = 1u64;

        while offset < limit {
            let slice = &buf[offset..limit];
            let Some(nul) = slice.iter().position(|&c| c == 0) else {
                break;
            };
            if nul == 0 {
                break;
            }
            let drive_wide = &slice[..=nul];
            let drive_root = String::from_utf16_lossy(&slice[..nul]);
            offset += nul + 1;

            let dtype = unsafe { GetDriveTypeW(drive_wide.as_ptr()) };
            if dtype == DRIVE_UNKNOWN || dtype == DRIVE_NO_ROOT_DIR {
                continue;
            }

            let mut avail: u64 = 0;
            let mut total: u64 = 0;
            let mut free: u64 = 0;
            let ok_space = unsafe {
                GetDiskFreeSpaceExW(drive_wide.as_ptr(), &mut avail, &mut total, &mut free)
            };
            if ok_space == 0 || total == 0 {
                continue;
            }

            let mut vol_name_buf = [0u16; 260];
            let mut fs_name_buf = [0u16; 64];
            let mut fs_flags: u32 = 0;
            let ok_vol = unsafe {
                GetVolumeInformationW(
                    drive_wide.as_ptr(),
                    vol_name_buf.as_mut_ptr(),
                    vol_name_buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut fs_flags,
                    fs_name_buf.as_mut_ptr(),
                    fs_name_buf.len() as u32,
                )
            };

            let label = if ok_vol != 0 {
                wide_buf_to_string(&vol_name_buf).trim().to_string()
            } else {
                String::new()
            };
            let fs_type = if ok_vol != 0 {
                let f = wide_buf_to_string(&fs_name_buf).trim().to_string();
                if f.is_empty() {
                    "NTFS".to_string()
                } else {
                    f
                }
            } else {
                "NTFS".to_string()
            };

            let is_ro = ok_vol != 0 && (fs_flags & FILE_READ_ONLY_VOLUME) != 0;
            let mount_options = vec![if is_ro { "ro" } else { "rw" }.to_string()];
            let source = if label.is_empty() {
                format!("Volume ({})", drive_root.trim_end_matches('\\'))
            } else {
                format!("{label} ({})", drive_root.trim_end_matches('\\'))
            };

            mounts.push(MountInfo {
                mount_id: idx,
                parent_id: 0,
                major_minor: format!("{dtype}:0"),
                root: r"\".to_string(),
                mount_point: drive_root,
                mount_options,
                fs_type,
                source,
                super_options: Vec::new(),
                subvolume: None,
            });
            idx += 1;
        }

        Ok(mounts)
    }

    pub fn statvfs_bytes_windows(path: &Path) -> Result<StatVfsBytes> {
        let clean = strip_windows_verbatim_prefix(path);
        let wide = to_wide_null(&clean.to_string_lossy());
        let mut avail: u64 = 0;
        let mut total: u64 = 0;
        let mut free: u64 = 0;
        let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        if ok == 0 {
            return Err(StorageError::Io(std::io::Error::last_os_error()));
        }
        let used_bytes = total.saturating_sub(free);
        let reserved_bytes = free.saturating_sub(avail);
        Ok(StatVfsBytes {
            total_bytes: total,
            used_bytes,
            available_bytes: avail,
            reserved_bytes,
            total_inodes: 0,
            free_inodes: 0,
            used_inodes: 0,
        })
    }

    pub fn windows_allocated_bytes(path: &Path, apparent_len: u64) -> u64 {
        let clean = strip_windows_verbatim_prefix(path);
        let wide = to_wide_null(&clean.to_string_lossy());
        let mut high: u32 = 0;
        let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
        if low == INVALID_FILE_SIZE {
            let err = unsafe { GetLastError() };
            if err != 0 {
                return if apparent_len == 0 {
                    0
                } else {
                    apparent_len.div_ceil(4096) * 4096
                };
            }
        }
        ((high as u64) << 32) | (low as u64)
    }

    pub fn windows_is_reparse_point(meta: &std::fs::Metadata) -> bool {
        (meta.file_attributes() & 0x400) != 0
    }

    pub fn windows_same_volume(root: &Path, candidate: &Path) -> bool {
        let p1 = strip_windows_verbatim_prefix(root);
        let p2 = strip_windows_verbatim_prefix(candidate);
        match (p1.components().next(), p2.components().next()) {
            (Some(Component::Prefix(a)), Some(Component::Prefix(b))) => a
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
            _ => true,
        }
    }

    pub fn read_windows_devices() -> Result<Vec<BlockDevice>> {
        let script = r#"
$disks = @(Get-PhysicalDisk | Select-Object DeviceId, FriendlyName, @{N='MediaType';E={$_.MediaType.ToString()}}, @{N='BusType';E={$_.BusType.ToString()}}, Size, SerialNumber)
$parts = @(Get-Partition | Select-Object DiskNumber, PartitionNumber, @{N='DriveLetter';E={if ($_.DriveLetter -match '[A-Za-z]') { [string]$_.DriveLetter } else { $null }}}, Size, @{N='Type';E={$_.Type.ToString()}})
$vols = @(Get-Volume | Where-Object { $_.DriveLetter -match '[A-Za-z]' } | Select-Object @{N='DriveLetter';E={[string]$_.DriveLetter}}, FileSystem, FileSystemLabel, Size, SizeRemaining)
[PSCustomObject]@{ disks = $disks; partitions = $parts; volumes = $vols } | ConvertTo-Json -Depth 4 -Compress
"#;
        match run_powershell_hidden(script).and_then(|out| parse_windows_devices_json(&out)) {
            Ok(devs) if !devs.is_empty() => Ok(devs),
            _ => {
                // Fast Win32 fallback if Storage CIM module is restricted
                let mounts = enumerate_windows_mounts()?;
                Ok(mounts
                    .into_iter()
                    .map(|m| {
                        let st =
                            statvfs_bytes_windows(Path::new(&m.mount_point)).unwrap_or_default();
                        let short = m.mount_point.trim_end_matches('\\').to_string();
                        BlockDevice {
                            name: short.clone(),
                            kname: short,
                            path: m.mount_point.clone(),
                            uuid: None,
                            partuuid: None,
                            fstype: Some(m.fs_type),
                            fsver: None,
                            label: Some(m.source),
                            mountpoints: vec![m.mount_point],
                            size: Some(st.total_bytes),
                            fsused: Some(st.used_bytes),
                            fsavail: Some(st.available_bytes),
                            rm: false,
                            ro: m.mount_options.iter().any(|o| o == "ro"),
                            dev_type: "part".to_string(),
                            tran: None,
                            model: None,
                            serial: None,
                            children: Vec::new(),
                        }
                    })
                    .collect())
            }
        }
    }

    pub fn read_windows_smart(device_or_kname: &str) -> Result<SmartHealth> {
        let trimmed = device_or_kname.trim();
        let disk_id: Option<String> = trimmed
            .strip_prefix(r"\\.\PhysicalDrive")
            .or_else(|| trimmed.strip_prefix("PhysicalDrive"))
            .or_else(|| trimmed.strip_prefix("Disk "))
            .map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect())
            .filter(|s: &String| !s.is_empty());

        let filter = if let Some(id) = disk_id {
            format!("$d = Get-PhysicalDisk | Where-Object {{ $_.DeviceId -eq '{id}' }} | Select-Object -First 1;")
        } else {
            let letter = trimmed.chars().next().filter(|c| c.is_ascii_alphabetic());
            if let Some(ch) = letter {
                format!(
                    "$p = Get-Partition -DriveLetter '{ch}' -ErrorAction SilentlyContinue | Select-Object -First 1; $d = if ($p) {{ Get-PhysicalDisk | Where-Object {{ $_.DeviceId -eq $p.DiskNumber }} | Select-Object -First 1 }} else {{ Get-PhysicalDisk | Select-Object -First 1 }};"
                )
            } else {
                "$d = Get-PhysicalDisk | Select-Object -First 1;".to_string()
            }
        };

        let script = format!(
            r#"
{filter}
if (-not $d) {{ throw 'Physical disk not found' }}
$rel = $d | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue | Select-Object -First 1
[PSCustomObject]@{{
  Device = "\\.\PhysicalDrive$($d.DeviceId)"
  FriendlyName = $d.FriendlyName
  SerialNumber = $d.SerialNumber
  BusType = $d.BusType.ToString()
  HealthStatus = $d.HealthStatus.ToString()
  OperationalStatus = ($d.OperationalStatus | ForEach-Object {{ $_.ToString() }}) -join ', '
  Temperature = if ($rel) {{ $rel.Temperature }} else {{ $null }}
  PowerOnHours = if ($rel) {{ $rel.PowerOnHours }} else {{ $null }}
  Wear = if ($rel) {{ $rel.Wear }} else {{ $null }}
  ReadErrorsTotal = if ($rel) {{ $rel.ReadErrorsTotal }} else {{ $null }}
  WriteErrorsTotal = if ($rel) {{ $rel.WriteErrorsTotal }} else {{ $null }}
}} | ConvertTo-Json -Compress
"#
        );
        let out = run_powershell_hidden(&script)?;
        parse_windows_smart_json(device_or_kname, &out)
    }

    pub fn windows_eject_volume(target: &str) -> Result<String> {
        let drive_ch = target
            .trim()
            .chars()
            .next()
            .filter(|c| c.is_ascii_alphabetic())
            .ok_or_else(|| {
                StorageError::InvalidArgument(format!(
                    "Select a drive letter partition to eject (`{target}`)"
                ))
            })?
            .to_ascii_uppercase();
        let mount = format!(r"{drive_ch}:\");
        if is_windows_system_drive(&mount) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to eject protected Windows system drive `{mount}`"
            )));
        }
        let drive_spec = format!("{drive_ch}:");
        let script = format!(
            r#"
$shell = New-Object -ComObject Shell.Application
$ns = $shell.NameSpace(17)
$item = $ns.ParseName('{drive_spec}')
if (-not $item) {{ throw 'Drive {drive_spec} not found in Shell namespace' }}
$item.InvokeVerb('Eject')
"#
        );
        run_powershell_hidden(&script)?;
        Ok(format!("Sent eject request for {drive_spec}"))
    }

    pub fn query_windows_recycle_bin_bytes() -> u64 {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        let hr = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
        if hr == 0 && info.i64Size > 0 {
            info.i64Size as u64
        } else {
            0
        }
    }

    pub fn empty_windows_recycle_bin() -> Result<u64> {
        let before = query_windows_recycle_bin_bytes();
        if before == 0 {
            return Ok(0);
        }
        let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
        let hr = unsafe { SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags) };
        // S_OK (0) or E_UNEXPECTED (already empty)
        if hr == 0 || hr == -2147418113i32 {
            Ok(before)
        } else {
            Err(StorageError::CommandFailed {
                program: "SHEmptyRecycleBinW".to_string(),
                code: Some(hr),
                stderr: format!("Win32 HRESULT 0x{:08X}", hr as u32),
            })
        }
    }

    fn windows_local_appdata() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    }

    fn windows_userprofile() -> Option<PathBuf> {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }

    pub fn windows_cleanup_target_dirs(
        env: &CleanupScanEnv,
    ) -> Vec<(CleanupTargetKind, &'static str, PathBuf, RiskTier)> {
        let mut dirs = Vec::new();
        let temp_dir = std::env::temp_dir();
        dirs.push((
            CleanupTargetKind::Temp,
            "Windows user temporary files (%TEMP%)",
            temp_dir,
            RiskTier::Low,
        ));

        if let Some(local) = windows_local_appdata() {
            let local_temp = local.join("Temp");
            if local_temp != std::env::temp_dir() {
                dirs.push((
                    CleanupTargetKind::Temp,
                    "LocalAppData Temp folder",
                    local_temp,
                    RiskTier::Low,
                ));
            }
            dirs.push((
                CleanupTargetKind::Shaders,
                "NVIDIA DXCache shader cache",
                local.join(r"NVIDIA\DXCache"),
                RiskTier::Low,
            ));
            dirs.push((
                CleanupTargetKind::Shaders,
                "AMD DxCache shader cache",
                local.join(r"AMD\DxCache"),
                RiskTier::Low,
            ));
            dirs.push((
                CleanupTargetKind::Shaders,
                "Direct3D D3DSCache shader cache",
                local.join("D3DSCache"),
                RiskTier::Low,
            ));
            dirs.push((
                CleanupTargetKind::DevCache,
                "Python pip download cache",
                local.join(r"pip\cache"),
                RiskTier::Low,
            ));
        } else {
            dirs.push((
                CleanupTargetKind::Shaders,
                "Shader cache",
                env.xdg_cache_home.join("shaders"),
                RiskTier::Low,
            ));
        }

        if let Some(home) = windows_userprofile() {
            dirs.push((
                CleanupTargetKind::DevCache,
                "Cargo registry crate cache",
                home.join(r".cargo\registry\cache"),
                RiskTier::Low,
            ));
        }
        dirs
    }

    pub fn windows_allowed_cleanup_roots(env: &CleanupScanEnv) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = windows_cleanup_target_dirs(env)
            .into_iter()
            .map(|(_, _, p, _)| p)
            .collect();
        roots.push(env.xdg_cache_home.join("mesa_shader_cache"));
        roots
    }

    pub fn scan_windows_cleanup_items(
        targets: &[CleanupTargetKind],
        env: &CleanupScanEnv,
    ) -> Vec<CleanupItem> {
        let mut items = Vec::new();
        let candidates = windows_cleanup_target_dirs(env);
        let mut seen_paths = std::collections::HashSet::new();

        for target in targets {
            if *target == CleanupTargetKind::RecycleBin {
                let bytes = query_windows_recycle_bin_bytes();
                if bytes > 0 {
                    items.push(CleanupItem {
                        target: CleanupTargetKind::RecycleBin,
                        path: "Recycle Bin".to_string(),
                        description: "Empty Windows Recycle Bin".to_string(),
                        reclaimable_bytes: bytes,
                        risk_tier: RiskTier::Medium,
                        command_hint: "SHEmptyRecycleBinW".to_string(),
                        requires_root: false,
                        keep_versions: None,
                    });
                }
                continue;
            }
            for (kind, desc, dir, risk) in &candidates {
                if kind != target {
                    continue;
                }
                let norm = strip_windows_verbatim_prefix(dir);
                if !seen_paths.insert(norm.clone()) {
                    continue;
                }
                let bytes = directory_size_bytes(&norm);
                if bytes > 0 {
                    items.push(CleanupItem {
                        target: *kind,
                        path: norm.display().to_string(),
                        description: (*desc).to_string(),
                        reclaimable_bytes: bytes,
                        risk_tier: *risk,
                        command_hint: format!("Clear contents of {}", norm.display()),
                        requires_root: false,
                        keep_versions: None,
                    });
                }
            }
        }
        items
    }

    fn query_windows_uninstall_entries() -> Result<Vec<RawWinUninstallEntry>> {
        let script = r#"
$paths = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$items = @(Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName -and $_.SystemComponent -ne 1 } |
  Select-Object DisplayName, DisplayVersion, Publisher, EstimatedSize, InstallLocation, UninstallString, QuietUninstallString, SystemComponent, PSChildName, PSPath)
$items | ConvertTo-Json -Depth 3 -Compress
"#;
        let json = run_powershell_hidden(script)?;
        let trimmed = json.trim();
        if trimmed.is_empty() || trimmed == "null" {
            return Ok(Vec::new());
        }
        serde_json::from_str::<OneOrMany<RawWinUninstallEntry>>(trimmed)
            .map(OneOrMany::into_vec)
            .map_err(|e| StorageError::Parse {
                context: "Windows Uninstall Registry JSON".to_string(),
                message: e.to_string(),
            })
    }

    pub fn discover_windows_installed_apps() -> Result<Vec<InstalledApp>> {
        let script = r#"
$paths = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$items = @(Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName -and $_.SystemComponent -ne 1 } |
  Select-Object DisplayName, DisplayVersion, Publisher, EstimatedSize, InstallLocation, UninstallString, QuietUninstallString, SystemComponent, PSChildName, PSPath)
$items | ConvertTo-Json -Depth 3 -Compress
"#;
        let json = run_powershell_hidden(script)?;
        let local = windows_local_appdata();
        let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
        let mut apps = parse_windows_uninstall_json(&json, local.as_deref(), roaming.as_deref())?;
        crate::apps::sort_apps(&mut apps, crate::apps::AppSortMode::TotalSize, false);
        Ok(apps)
    }

    pub fn windows_uninstall_app(app: &InstalledApp) -> Result<String> {
        if app.is_protected {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to uninstall protected Windows component `{}`",
                app.name
            )));
        }
        let target_key = app.package_name.as_deref().unwrap_or(&app.name);
        let entries = query_windows_uninstall_entries()?;
        let matched = entries
            .into_iter()
            .find(|e| {
                e.child_name.as_deref() == Some(target_key)
                    || e.display_name
                        .as_deref()
                        .is_some_and(|n| n.trim() == app.name)
            })
            .ok_or_else(|| {
                StorageError::InvalidArgument(format!(
                    "Registry entry for `{}` no longer exists",
                    app.name
                ))
            })?;

        let raw_cmd = matched
            .quiet_uninstall_string
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                matched
                    .uninstall_string
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .ok_or_else(|| {
                StorageError::InvalidArgument(format!(
                    "`{}` does not expose an UninstallString",
                    app.name
                ))
            })?;

        let cmd_str = if raw_cmd.to_ascii_lowercase().starts_with("msiexec")
            && !raw_cmd.to_ascii_lowercase().contains("/passive")
            && !raw_cmd.to_ascii_lowercase().contains("/qn")
        {
            let replaced = raw_cmd.replace("/I", "/X").replace("/i", "/X");
            format!("{replaced} /passive")
        } else {
            raw_cmd.to_string()
        };

        let status = Command::new("cmd.exe")
            .args(["/C", &cmd_str])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| StorageError::CommandFailed {
                program: "cmd.exe".to_string(),
                code: None,
                stderr: e.to_string(),
            })?;
        if !status.success() {
            return Err(StorageError::CommandFailed {
                program: app.name.clone(),
                code: status.code(),
                stderr: format!("Uninstaller exited with status {}", status),
            });
        }
        Ok(format!("Uninstalled `{}`", app.name))
    }
}

#[cfg(target_os = "windows")]
pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_windows_verbatim_prefix_cleanly() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Users\alice")),
            PathBuf::from(r"C:\Users\alice")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\nas\share")),
            PathBuf::from(r"\\nas\share")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"D:\Games")),
            PathBuf::from(r"D:\Games")
        );
    }

    #[test]
    fn parses_windows_devices_and_partitions() {
        let json = r#"{
          "disks": {
            "DeviceId": "0",
            "FriendlyName": "Samsung SSD 990 PRO 1TB",
            "MediaType": "SSD",
            "BusType": "NVMe",
            "Size": 1000204886016,
            "SerialNumber": "S6Z2"
          },
          "partitions": [
            { "DiskNumber": 0, "PartitionNumber": 1, "DriveLetter": null, "Size": 104857600, "Type": "System" },
            { "DiskNumber": 0, "PartitionNumber": 3, "DriveLetter": "C", "Size": 999000000000, "Type": "Basic" }
          ],
          "volumes": {
            "DriveLetter": "C",
            "FileSystem": "NTFS",
            "FileSystemLabel": "Windows",
            "Size": 999000000000,
            "SizeRemaining": 600000000000
          }
        }"#;
        let devs = parse_windows_devices_json(json).expect("parse devices");
        assert_eq!(devs.len(), 1);
        assert_eq!(devs[0].kname, "PhysicalDrive0");
        assert_eq!(devs[0].tran.as_deref(), Some("nvme"));
        assert_eq!(devs[0].children.len(), 2);
        let c_part = &devs[0].children[1];
        assert_eq!(c_part.mountpoints, vec![r"C:\"]);
        assert_eq!(c_part.fstype.as_deref(), Some("NTFS"));
        assert_eq!(c_part.fsused, Some(399_000_000_000));
    }

    #[test]
    fn parses_windows_smart_json_payload() {
        let json = r#"{
          "Device": "\\\\.\\PhysicalDrive0",
          "FriendlyName": "WD_BLACK SN850X",
          "SerialNumber": "2345ABCD",
          "BusType": "NVMe",
          "HealthStatus": "Healthy",
          "OperationalStatus": "OK",
          "Temperature": 38,
          "PowerOnHours": 412,
          "Wear": 4,
          "ReadErrorsTotal": 0,
          "WriteErrorsTotal": 0
        }"#;
        let smart = parse_windows_smart_json("PhysicalDrive0", json).expect("parse smart");
        assert!(smart.passed);
        assert_eq!(smart.temperature_celsius, Some(38));
        assert_eq!(smart.wear_level_remaining_pct, Some(96));
        assert!(smart.warnings.is_empty());
    }

    #[test]
    fn parses_windows_uninstall_entries_and_matches_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let local = tmp.path().join("Local");
        let roaming = tmp.path().join("Roaming");
        std::fs::create_dir_all(local.join("discord/Cache")).unwrap();
        std::fs::write(local.join("discord/Cache/data.bin"), vec![1u8; 4096]).unwrap();
        std::fs::create_dir_all(roaming.join("discord")).unwrap();
        std::fs::write(roaming.join("discord/settings.json"), vec![2u8; 2048]).unwrap();

        let json = r#"[
          {
            "DisplayName": "Discord",
            "DisplayVersion": "1.0.9016",
            "Publisher": "Discord Inc.",
            "EstimatedSize": 150000,
            "PSChildName": "Discord",
            "PSPath": "Microsoft.PowerShell.Core\\Registry::HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Discord"
          },
          {
            "DisplayName": "Microsoft Edge WebView2 Runtime",
            "DisplayVersion": "131.0",
            "Publisher": "Microsoft Corporation",
            "EstimatedSize": 500000,
            "PSChildName": "Microsoft EdgeWebView",
            "PSPath": "Microsoft.PowerShell.Core\\Registry::HKEY_LOCAL_MACHINE\\SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Microsoft EdgeWebView"
          }
        ]"#;
        let apps =
            parse_windows_uninstall_json(json, Some(&local), Some(&roaming)).expect("parse apps");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Discord");
        assert_eq!(apps[0].cache_bytes, 4096);
        assert_eq!(apps[0].storage_bytes, 2048);
        assert!(!apps[0].is_protected);
        assert!(apps[1].is_protected);
    }

    #[test]
    fn windows_protected_paths_block_os_dirs() {
        assert!(is_windows_protected_analyzer_path(Path::new(r"C:\")));
        assert!(is_windows_protected_analyzer_path(Path::new(
            r"C:\Windows\System32"
        )));
        assert!(is_windows_protected_analyzer_path(Path::new(r"D:\")));
        assert!(!is_windows_protected_analyzer_path(Path::new(
            r"D:\Games\Temp"
        )));
    }
}
