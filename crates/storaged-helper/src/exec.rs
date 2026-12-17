use std::path::{Component, Path, PathBuf};

use storage_core::error::{Result, StorageError};
use storage_core::mountinfo::{is_system_protected_mount, parse_mountinfo};
use tokio::process::Command;

pub const BIN_BTRFS: &str = "/usr/bin/btrfs";
pub const BIN_SNAPPER: &str = "/usr/bin/snapper";
pub const BIN_PACCACHE: &str = "/usr/bin/paccache";
pub const BIN_JOURNALCTL: &str = "/usr/bin/journalctl";
pub const BIN_SMARTCTL: &str = "/usr/bin/smartctl";
pub const BIN_COMPSIZE: &str = "/usr/bin/compsize";
pub const BIN_PACMAN: &str = "/usr/bin/pacman";

pub const ALLOWED_BINARIES: &[&str] = &[
    BIN_BTRFS,
    BIN_SNAPPER,
    BIN_PACCACHE,
    BIN_JOURNALCTL,
    BIN_SMARTCTL,
    BIN_COMPSIZE,
    BIN_PACMAN,
];

const FORBIDDEN_METACHARS: &[char] = &[
    ';', '&', '|', '$', '`', '\n', '\r', '\0', '<', '>', '(', ')', '{', '}', '*', '?', '~', '\'',
    '"', '\\',
];

pub fn validate_no_shell_metachars(input: &str, field: &str) -> Result<()> {
    if input.is_empty() {
        return Err(StorageError::InvalidArgument(format!(
            "{field} must not be empty"
        )));
    }
    if input
        .chars()
        .any(|c| FORBIDDEN_METACHARS.contains(&c) || c.is_control())
    {
        return Err(StorageError::InvalidArgument(format!(
            "{field} contains forbidden characters"
        )));
    }
    Ok(())
}

pub fn validate_path_token(raw: &str, field: &str) -> Result<()> {
    validate_no_shell_metachars(raw, field)?;
    let p = Path::new(raw);
    for comp in p.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(StorageError::InvalidArgument(format!(
                "{field} must not contain '..' path traversal"
            )));
        }
    }
    Ok(())
}

pub fn validate_snapper_config(config: &str) -> Result<()> {
    if config.is_empty() || config.len() > 64 {
        return Err(StorageError::InvalidArgument(
            "snapper config name must be 1..=64 chars".to_string(),
        ));
    }
    if !config
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(StorageError::InvalidArgument(
            "snapper config name contains invalid characters".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_snapshot_description(desc: &str) -> Result<()> {
    if desc.len() > 256 {
        return Err(StorageError::InvalidArgument(
            "snapshot description must be <= 256 chars".to_string(),
        ));
    }
    if desc.chars().any(|c| c == '\0' || c.is_control()) {
        return Err(StorageError::InvalidArgument(
            "snapshot description contains control characters".to_string(),
        ));
    }
    Ok(())
}

pub fn resolve_and_validate_device(device_or_uuid: &str) -> Result<PathBuf> {
    validate_path_token(device_or_uuid, "device")?;
    let candidate = if device_or_uuid.starts_with('/') {
        PathBuf::from(device_or_uuid)
    } else if device_or_uuid
        .chars()
        .all(|c| c.is_ascii_hexdigit() || c == '-')
    {
        PathBuf::from("/dev/disk/by-uuid").join(device_or_uuid)
    } else if device_or_uuid
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        PathBuf::from("/dev").join(device_or_uuid)
    } else {
        return Err(StorageError::InvalidArgument(format!(
            "invalid device or UUID specifier: {device_or_uuid}"
        )));
    };

    let canonical = std::fs::canonicalize(&candidate).map_err(|e| {
        StorageError::InvalidArgument(format!(
            "failed to resolve device `{}`: {e}",
            candidate.display()
        ))
    })?;
    if !canonical.starts_with("/dev/") {
        return Err(StorageError::GuardrailBlocked(format!(
            "resolved device {} is outside /dev",
            canonical.display()
        )));
    }
    Ok(canonical)
}

pub fn resolve_btrfs_mount(mount_point: &str) -> Result<PathBuf> {
    let mountinfo = std::fs::read_to_string("/proc/self/mountinfo")?;
    resolve_btrfs_mount_with_mountinfo(mount_point, &mountinfo)
}

pub fn resolve_btrfs_mount_with_mountinfo(
    mount_point: &str,
    mountinfo_content: &str,
) -> Result<PathBuf> {
    validate_path_token(mount_point, "mount_point")?;
    let canonical = std::fs::canonicalize(mount_point).map_err(|e| {
        StorageError::InvalidArgument(format!("invalid mount point `{mount_point}`: {e}"))
    })?;
    let canonical_str = canonical.to_string_lossy();
    let mounts = parse_mountinfo(mountinfo_content)?;
    let matched = mounts
        .iter()
        .rev()
        .find(|m| m.mount_point == canonical_str.as_ref())
        .ok_or_else(|| {
            StorageError::InvalidArgument(format!("`{canonical_str}` is not an active mount point"))
        })?;
    if !matched.fs_type.eq_ignore_ascii_case("btrfs") {
        return Err(StorageError::Unsupported {
            filesystem: matched.fs_type.clone(),
            operation: "btrfs".to_string(),
        });
    }
    Ok(canonical)
}

pub fn ensure_not_protected_for_destructive_op(
    target_path: &str,
    mountinfo_content: &str,
    swaps_content: &str,
) -> Result<()> {
    if is_system_protected_mount(target_path) {
        return Err(StorageError::GuardrailBlocked(format!(
            "destructive operations on system mount `{target_path}` are blocked"
        )));
    }
    let mounts = parse_mountinfo(mountinfo_content)?;
    for m in &mounts {
        if is_system_protected_mount(&m.mount_point) && m.source == target_path {
            return Err(StorageError::GuardrailBlocked(format!(
                "device `{target_path}` backs protected system mount `{}`",
                m.mount_point
            )));
        }
    }
    for line in swaps_content.lines().skip(1) {
        if let Some(dev) = line.split_whitespace().next() {
            if dev == target_path {
                return Err(StorageError::GuardrailBlocked(format!(
                    "device `{target_path}` is an active swap device"
                )));
            }
        }
    }
    Ok(())
}

pub async fn run_allowlisted(binary: &str, args: &[&str]) -> Result<std::process::Output> {
    if !ALLOWED_BINARIES.contains(&binary) {
        return Err(StorageError::GuardrailBlocked(format!(
            "binary `{binary}` is not in allowlist"
        )));
    }
    let output = Command::new(binary)
        .args(args)
        .kill_on_drop(true)
        .output()
        .await?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_shell_metachars_and_path_traversal() {
        assert!(validate_path_token("/mnt/data; rm -rf /", "mount").is_err());
        assert!(validate_path_token("/mnt/$(whoami)", "mount").is_err());
        assert!(validate_path_token("/mnt/../etc/shadow", "mount").is_err());
        assert!(validate_path_token("/mnt/ok_mount-1", "mount").is_ok());

        assert!(validate_snapper_config("root").is_ok());
        assert!(validate_snapper_config("root;id").is_err());
    }

    #[test]
    fn guardrail_blocks_protected_mounts_and_active_swap() {
        let mountinfo = "43 1 259:4 / / rw,noatime - ext4 /dev/nvme0n1p4 rw\n45 43 259:1 / /boot rw - vfat /dev/nvme0n1p1 rw\n";
        let swaps =
            "Filename\tType\tSize\tUsed\tPriority\n/dev/zram0\tpartition\t16024572\t0\t100\n";

        let err_root = ensure_not_protected_for_destructive_op("/", mountinfo, swaps).unwrap_err();
        assert_eq!(err_root.exit_code(), 4);

        let err_src = ensure_not_protected_for_destructive_op("/dev/nvme0n1p1", mountinfo, swaps)
            .unwrap_err();
        assert_eq!(err_src.exit_code(), 4);

        let err_swap =
            ensure_not_protected_for_destructive_op("/dev/zram0", mountinfo, swaps).unwrap_err();
        assert_eq!(err_swap.exit_code(), 4);

        assert!(ensure_not_protected_for_destructive_op("/dev/sdb1", mountinfo, swaps).is_ok());
    }

    #[test]
    fn rejects_non_btrfs_mounts() {
        let tmp = tempfile::tempdir().unwrap();
        let canon = std::fs::canonicalize(tmp.path()).unwrap();
        let mountinfo = format!(
            "43 1 259:4 / {} rw,noatime - ext4 /dev/nvme0n1p4 rw\n",
            canon.display()
        );
        let err =
            resolve_btrfs_mount_with_mountinfo(&canon.to_string_lossy(), &mountinfo).unwrap_err();
        assert_eq!(err.exit_code(), 2);

        let btrfs_mountinfo = format!(
            "43 1 259:4 / {} rw,noatime - btrfs /dev/nvme0n1p4 rw\n",
            canon.display()
        );
        assert!(
            resolve_btrfs_mount_with_mountinfo(&canon.to_string_lossy(), &btrfs_mountinfo).is_ok()
        );
    }
}
