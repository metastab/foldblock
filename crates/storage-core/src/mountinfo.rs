use std::collections::HashSet;
use std::path::Path;

use crate::error::{Result, StorageError};
use crate::model::{
    capabilities_for_fs, format_bytes_iec, HealthSeverity, MountInfo, MountStatus, StorageAlert,
    ThresholdConfig,
};

const IGNORED_FS_TYPES: &[&str] = &[
    "autofs",
    "binfmt_misc",
    "bpf",
    "cgroup",
    "cgroup2",
    "configfs",
    "debugfs",
    "devpts",
    "devtmpfs",
    "efivarfs",
    "erofs",
    "fusectl",
    "hugetlbfs",
    "iso9660",
    "mqueue",
    "nsfs",
    "overlay",
    "proc",
    "pstore",
    "ramfs",
    "rpc_pipefs",
    "securityfs",
    "selinuxfs",
    "squashfs",
    "sysfs",
    "tracefs",
    "tmpfs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
];

pub fn unescape_mountinfo_field(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            let d0 = bytes[i + 1];
            let d1 = bytes[i + 2];
            let d2 = bytes[i + 3];
            if (b'0'..=b'7').contains(&d0)
                && (b'0'..=b'7').contains(&d1)
                && (b'0'..=b'7').contains(&d2)
            {
                let val = ((d0 - b'0') << 6) | ((d1 - b'0') << 3) | (d2 - b'0');
                out.push(val);
                i += 4;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn parse_mountinfo(content: &str) -> Result<Vec<MountInfo>> {
    let mut mounts = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((left, right)) = trimmed.split_once(" - ") else {
            return Err(StorageError::Parse {
                context: "mountinfo".to_string(),
                message: format!("line {} missing ' - ' separator", idx + 1),
            });
        };

        let left_fields: Vec<&str> = left.split(' ').collect();
        if left_fields.len() < 6 {
            return Err(StorageError::Parse {
                context: "mountinfo".to_string(),
                message: format!("line {} has fewer than 6 left fields", idx + 1),
            });
        }

        let right_fields: Vec<&str> = right.split(' ').collect();
        if right_fields.len() < 3 {
            return Err(StorageError::Parse {
                context: "mountinfo".to_string(),
                message: format!("line {} has fewer than 3 right fields", idx + 1),
            });
        }

        let mount_id = left_fields[0]
            .parse::<u64>()
            .map_err(|e| StorageError::Parse {
                context: "mountinfo".to_string(),
                message: format!("line {} invalid mount_id: {e}", idx + 1),
            })?;
        let parent_id = left_fields[1]
            .parse::<u64>()
            .map_err(|e| StorageError::Parse {
                context: "mountinfo".to_string(),
                message: format!("line {} invalid parent_id: {e}", idx + 1),
            })?;

        let major_minor = left_fields[2].to_string();
        let root = unescape_mountinfo_field(left_fields[3]);
        let mount_point = unescape_mountinfo_field(left_fields[4]);
        let mount_options: Vec<String> = left_fields[5]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

        let fs_type = unescape_mountinfo_field(right_fields[0]);
        let source = unescape_mountinfo_field(right_fields[1]);
        let super_options: Vec<String> = right_fields[2]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

        let subvolume = super_options
            .iter()
            .find_map(|opt| opt.strip_prefix("subvol="))
            .map(ToString::to_string);

        mounts.push(MountInfo {
            mount_id,
            parent_id,
            major_minor,
            root,
            mount_point,
            mount_options,
            fs_type,
            source,
            super_options,
            subvolume,
        });
    }
    Ok(mounts)
}

#[cfg(target_os = "linux")]
pub fn read_proc_mountinfo() -> Result<Vec<MountInfo>> {
    let content = std::fs::read_to_string("/proc/self/mountinfo")?;
    parse_mountinfo(&content)
}

#[cfg(target_os = "windows")]
pub fn read_proc_mountinfo() -> Result<Vec<MountInfo>> {
    crate::windows::enumerate_windows_mounts()
}

#[cfg(target_os = "android")]
pub fn read_proc_mountinfo() -> Result<Vec<MountInfo>> {
    crate::platform::android::enumerate_android_mounts()
}

pub fn is_virtual_fs(fs_type: &str, mount_point: &str) -> bool {
    let fs_lower = fs_type.to_ascii_lowercase();
    if IGNORED_FS_TYPES.contains(&fs_lower.as_str()) {
        return true;
    }
    if fs_lower.ends_with(".appimage") || mount_point.starts_with("/tmp/.mount_") {
        return true;
    }
    mount_point.starts_with("/sys/")
        || mount_point.starts_with("/proc/")
        || mount_point.starts_with("/dev/")
        || mount_point.starts_with("/run/credentials")
}

pub fn is_boot_mount(mount_point: &str) -> bool {
    matches!(mount_point, "/boot" | "/efi" | "/boot/efi")
}

#[cfg(target_os = "linux")]
pub fn is_system_protected_mount(mount_point: &str) -> bool {
    matches!(mount_point, "/" | "/boot" | "/efi" | "/boot/efi")
}

#[cfg(target_os = "windows")]
pub fn is_system_protected_mount(mount_point: &str) -> bool {
    crate::windows::is_windows_system_drive(mount_point)
}

#[cfg(target_os = "android")]
pub fn is_system_protected_mount(mount_point: &str) -> bool {
    crate::platform::android::is_protected_android_path(Path::new(mount_point))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StatVfsBytes {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub reserved_bytes: u64,
    pub total_inodes: u64,
    pub free_inodes: u64,
    pub used_inodes: u64,
}

#[cfg(target_os = "linux")]
pub fn statvfs_bytes(path: &Path) -> Result<StatVfsBytes> {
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
    let total_inodes = st.f_files;
    let free_inodes = st.f_favail;
    let used_inodes = st.f_files.saturating_sub(st.f_ffree);
    Ok(StatVfsBytes {
        total_bytes,
        used_bytes,
        available_bytes,
        reserved_bytes,
        total_inodes,
        free_inodes,
        used_inodes,
    })
}

#[cfg(target_os = "windows")]
pub fn statvfs_bytes(path: &Path) -> Result<StatVfsBytes> {
    crate::windows::statvfs_bytes_windows(path)
}

#[cfg(target_os = "android")]
pub fn statvfs_bytes(path: &Path) -> Result<StatVfsBytes> {
    crate::platform::android::statvfs_bytes_android(path)
}

pub fn evaluate_mount_status(
    mount: &MountInfo,
    usage: StatVfsBytes,
    thresholds: &ThresholdConfig,
) -> MountStatus {
    let boot = is_boot_mount(&mount.mount_point);
    let protected = is_system_protected_mount(&mount.mount_point);
    let (used_percent, free_percent) = if usage.total_bytes > 0 {
        let free_pct =
            ((usage.available_bytes as f64 / usage.total_bytes as f64) * 100.0).clamp(0.0, 100.0);
        let used_pct =
            ((usage.used_bytes as f64 / usage.total_bytes as f64) * 100.0).clamp(0.0, 100.0);
        (used_pct, free_pct)
    } else {
        (0.0, 100.0)
    };

    let mut severity = HealthSeverity::Ok;
    let mut alerts = Vec::new();
    let is_ro = mount.mount_options.iter().any(|o| o == "ro");
    let suppress_space_alerts = mount.mount_point == "/boot/efi";

    if !is_ro && !suppress_space_alerts && !mount.mount_point.is_empty() && usage.total_bytes > 0 {
        let is_crit_pct = free_percent < thresholds.critical_free_pct;
        let is_warn_pct = !is_crit_pct && free_percent < thresholds.warning_free_pct;
        let is_crit_boot = boot && usage.available_bytes < thresholds.boot_critical_free_bytes;
        let is_warn_boot =
            boot && !is_crit_boot && usage.available_bytes < thresholds.boot_warning_free_bytes;

        if is_crit_pct || is_crit_boot {
            severity = HealthSeverity::Critical;
            alerts.push(format!(
                "critical low space on {}: {} free ({:.1}%)",
                mount.mount_point,
                format_bytes_iec(usage.available_bytes),
                free_percent
            ));
        } else if is_warn_pct || is_warn_boot {
            severity = HealthSeverity::Warning;
            alerts.push(format!(
                "low space on {}: {} free ({:.1}%)",
                mount.mount_point,
                format_bytes_iec(usage.available_bytes),
                free_percent
            ));
        }
    }

    let mut mount_options = mount.mount_options.clone();
    for opt in &mount.super_options {
        if !mount_options.contains(opt) {
            mount_options.push(opt.clone());
        }
    }

    MountStatus {
        mount_point: mount.mount_point.clone(),
        source: mount.source.clone(),
        fs_type: mount.fs_type.clone(),
        subvolume: mount.subvolume.clone(),
        total_bytes: usage.total_bytes,
        used_bytes: usage.used_bytes,
        available_bytes: usage.available_bytes,
        reserved_bytes: usage.reserved_bytes,
        total_inodes: usage.total_inodes,
        free_inodes: usage.free_inodes,
        used_inodes: usage.used_inodes,
        mount_options,
        used_percent,
        free_percent,
        is_boot_mount: boot,
        is_system_protected: protected,
        severity,
        alerts,
        capabilities: capabilities_for_fs(&mount.fs_type),
    }
}

pub fn collect_real_mounts(
    thresholds: &ThresholdConfig,
) -> Result<(Vec<MountStatus>, Vec<StorageAlert>)> {
    let raw_mounts = read_proc_mountinfo()?;
    collect_mounts_with(&raw_mounts, thresholds, statvfs_bytes)
}

pub fn collect_mounts_with<F>(
    raw_mounts: &[MountInfo],
    thresholds: &ThresholdConfig,
    mut stat_fn: F,
) -> Result<(Vec<MountStatus>, Vec<StorageAlert>)>
where
    F: FnMut(&Path) -> Result<StatVfsBytes>,
{
    let mut seen_mountpoints = HashSet::new();
    let mut statuses = Vec::new();
    let mut all_alerts = Vec::new();

    for m in raw_mounts.iter().rev() {
        if is_virtual_fs(&m.fs_type, &m.mount_point) {
            continue;
        }
        if !seen_mountpoints.insert(m.mount_point.clone()) {
            continue;
        }
        let Ok(usage) = stat_fn(Path::new(&m.mount_point)) else {
            continue;
        };
        if usage.total_bytes == 0 {
            continue;
        }
        let st = evaluate_mount_status(m, usage, thresholds);
        for (i, msg) in st.alerts.iter().enumerate() {
            all_alerts.push(StorageAlert {
                id: format!("space:{}:{i}", st.mount_point),
                severity: st.severity,
                mount_point: Some(st.mount_point.clone()),
                message: msg.clone(),
            });
        }
        statuses.push(st);
    }

    statuses.reverse();
    statuses.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    Ok((statuses, all_alerts))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CACHYOS_MOUNTINFO: &str = "\
43 1 259:4 /@ / rw,noatime shared:1 - btrfs /dev/nvme0n1p2 rw,compress=zstd:3,ssd,discard=async,space_cache=v2,subvolid=256,subvol=/@
44 43 259:4 /@home /home rw,noatime shared:2 - btrfs /dev/nvme0n1p2 rw,compress=zstd:3,subvol=/@home
45 43 259:1 / /boot rw,relatime shared:3 - vfat /dev/nvme0n1p1 rw,fmask=0077,dmask=0077
46 43 0:27 / /sys rw,nosuid,nodev,noexec,relatime shared:5 - sysfs sysfs rw
47 43 0:30 / /run rw,nosuid,nodev shared:12 - tmpfs tmpfs rw,size=3205052k
48 43 8:17 / /mnt/My\\040Drive rw,relatime shared:15 - ext4 /dev/sdb1 rw
";

    #[test]
    fn parses_cachyos_mountinfo_and_unescapes() {
        let mounts = parse_mountinfo(CACHYOS_MOUNTINFO).expect("parse");
        assert_eq!(mounts.len(), 6);
        assert_eq!(mounts[0].fs_type, "btrfs");
        assert_eq!(mounts[0].subvolume.as_deref(), Some("/@"));
        assert_eq!(mounts[1].subvolume.as_deref(), Some("/@home"));
        assert_eq!(mounts[5].mount_point, "/mnt/My Drive");
    }

    #[test]
    fn detects_boot_warning_and_critical_thresholds() {
        let mounts = parse_mountinfo(CACHYOS_MOUNTINFO).expect("parse");
        let thresholds = ThresholdConfig::default();

        let (statuses, alerts) = collect_mounts_with(&mounts, &thresholds, |path| {
            let s = path.to_string_lossy();
            if s == "/" {
                Ok(StatVfsBytes {
                    total_bytes: 500 * 1024 * 1024 * 1024,
                    used_bytes: 200 * 1024 * 1024 * 1024,
                    available_bytes: 300 * 1024 * 1024 * 1024,
                    ..Default::default()
                })
            } else if s == "/boot" {
                Ok(StatVfsBytes {
                    total_bytes: 512 * 1024 * 1024,
                    used_bytes: 450 * 1024 * 1024,
                    available_bytes: 62 * 1024 * 1024,
                    ..Default::default()
                })
            } else if s == "/home" {
                Ok(StatVfsBytes {
                    total_bytes: 100 * 1024 * 1024 * 1024,
                    used_bytes: 88 * 1024 * 1024 * 1024,
                    available_bytes: 12 * 1024 * 1024 * 1024,
                    ..Default::default()
                })
            } else {
                Ok(StatVfsBytes {
                    total_bytes: 100 * 1024 * 1024 * 1024,
                    used_bytes: 40 * 1024 * 1024 * 1024,
                    available_bytes: 60 * 1024 * 1024 * 1024,
                    ..Default::default()
                })
            }
        })
        .expect("collect");

        assert_eq!(statuses.len(), 4);
        let boot = statuses.iter().find(|m| m.mount_point == "/boot").unwrap();
        assert_eq!(boot.severity, HealthSeverity::Critical);
        assert!(boot.is_boot_mount);
        #[cfg(target_os = "linux")]
        assert!(boot.is_system_protected);

        let home = statuses.iter().find(|m| m.mount_point == "/home").unwrap();
        assert_eq!(home.severity, HealthSeverity::Warning);
        assert!(home.capabilities.supports_subvolumes);

        let ext4_drive = statuses
            .iter()
            .find(|m| m.mount_point == "/mnt/My Drive")
            .unwrap();
        assert!(!ext4_drive.capabilities.supports_subvolumes);
        assert_eq!(alerts.len(), 2);
    }

    #[test]
    fn filters_appimage_and_ignores_ro_alerts() {
        let content = "\
49 43 0:42 / /tmp/.mount_app123 ro,nosuid,nodev - fuse.demo.AppImage demo.AppImage rw
50 43 8:32 / /mnt/rodata ro,relatime - ext4 /dev/sdc1 ro
";
        let mounts = parse_mountinfo(content).expect("parse");
        let (statuses, alerts) = collect_mounts_with(&mounts, &ThresholdConfig::default(), |_| {
            Ok(StatVfsBytes {
                total_bytes: 100_000_000,
                used_bytes: 100_000_000,
                available_bytes: 0,
                ..Default::default()
            })
        })
        .expect("collect");

        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0].mount_point, "/mnt/rodata");
        assert_eq!(statuses[0].severity, HealthSeverity::Ok);
        assert!(alerts.is_empty());
    }

    #[test]
    fn suppresses_low_space_alerts_only_for_boot_efi() {
        let content = "\
45 43 259:1 / /boot/efi rw,relatime - vfat /dev/nvme0n1p1 rw
46 43 259:2 / /boot rw,relatime - vfat /dev/nvme0n1p2 rw
";
        let mounts = parse_mountinfo(content).expect("parse");
        let (statuses, alerts) = collect_mounts_with(&mounts, &ThresholdConfig::default(), |_| {
            Ok(StatVfsBytes {
                total_bytes: 256 * 1024 * 1024,
                used_bytes: 76 * 1024 * 1024,
                available_bytes: 180 * 1024 * 1024,
                ..Default::default()
            })
        })
        .expect("collect");

        let boot_efi = statuses
            .iter()
            .find(|m| m.mount_point == "/boot/efi")
            .unwrap();
        assert_eq!(boot_efi.severity, HealthSeverity::Ok);
        assert!(boot_efi.alerts.is_empty());
        #[cfg(target_os = "linux")]
        assert!(boot_efi.is_system_protected);

        let boot = statuses.iter().find(|m| m.mount_point == "/boot").unwrap();
        assert_eq!(boot.severity, HealthSeverity::Warning);
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].mount_point.as_deref(), Some("/boot"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn marks_windows_system_drive_protected() {
        let sys = MountInfo {
            mount_id: 1,
            parent_id: 0,
            major_minor: "0:0".into(),
            root: r"C:\".into(),
            mount_point: r"C:\".into(),
            mount_options: vec!["rw".into()],
            fs_type: "ntfs".into(),
            source: "Windows".into(),
            super_options: vec![],
            subvolume: None,
        };
        let status = evaluate_mount_status(
            &sys,
            StatVfsBytes {
                total_bytes: 100 * 1024 * 1024 * 1024,
                used_bytes: 50 * 1024 * 1024 * 1024,
                available_bytes: 50 * 1024 * 1024 * 1024,
                ..Default::default()
            },
            &ThresholdConfig::default(),
        );
        assert!(status.is_system_protected);
        assert!(!status.is_boot_mount);
    }
}
