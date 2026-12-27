pub mod analyzer;
pub mod apps;
pub mod btrfs;
pub mod cleanup;
pub mod error;
pub mod ipc;
pub mod lsblk;
pub mod model;
pub mod mountinfo;
pub mod platform;
pub mod smart;
pub mod snapper;
pub mod update_check;
#[cfg(any(target_os = "windows", test))]
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_cleanup;

use std::path::Path;

use error::Result;
use model::{
    format_bytes_iec, now_epoch_secs, HealthSeverity, MountStatus, StorageSnapshot,
    ThresholdConfig, WaybarOutput,
};

pub fn build_local_snapshot(thresholds: &ThresholdConfig) -> Result<StorageSnapshot> {
    let (mounts, alerts) = mountinfo::collect_real_mounts(thresholds)?;
    let devices = lsblk::read_lsblk_devices().unwrap_or_default();

    let overall_severity = mounts
        .iter()
        .map(|m| m.severity)
        .fold(HealthSeverity::Ok, HealthSeverity::max_severity);

    Ok(StorageSnapshot {
        generated_at_epoch: now_epoch_secs(),
        overall_severity,
        mounts,
        devices,
        alerts,
        snapshots_count: None,
        smart_summary: None,
        active_jobs: 0,
    })
}

pub fn render_waybar_output(snapshot: &StorageSnapshot) -> WaybarOutput {
    let primary = snapshot
        .mounts
        .iter()
        .find(|m| m.mount_point == "/")
        .or_else(|| snapshot.mounts.first());

    let percentage = primary
        .map(|m| m.used_percent.round().clamp(0.0, 100.0) as u8)
        .unwrap_or(0);

    let class = if snapshot.active_jobs > 0 {
        "busy".to_string()
    } else {
        snapshot.overall_severity.as_str().to_string()
    };

    let text = format!("󰋊 {percentage}%");

    let mut lines: Vec<String> = Vec::new();
    for m in &snapshot.mounts {
        if m.mount_point == "/" || m.is_boot_mount || m.mount_point == "/home" {
            lines.push(format_mount_tooltip_line(m));
        }
    }
    if lines.is_empty() {
        for m in snapshot.mounts.iter().take(4) {
            lines.push(format_mount_tooltip_line(m));
        }
    }

    let snap_part = snapshot
        .snapshots_count
        .map(|c| format!("Snapshots: {c}"))
        .unwrap_or_else(|| "Snapshots: n/a".to_string());
    let smart_part = snapshot
        .smart_summary
        .clone()
        .unwrap_or_else(|| "SMART: n/a".to_string());
    lines.push(format!("{snap_part} | {smart_part}"));

    if !snapshot.alerts.is_empty() {
        for alert in snapshot.alerts.iter().take(3) {
            lines.push(format!("! {}", alert.message));
        }
    }

    WaybarOutput {
        text,
        tooltip: lines.join("\n"),
        percentage,
        class,
    }
}

fn format_mount_tooltip_line(m: &MountStatus) -> String {
    format!(
        "{} ({}): {} / {} ({:.0}%)",
        m.mount_point,
        m.fs_type,
        format_bytes_iec(m.used_bytes),
        format_bytes_iec(m.total_bytes),
        m.used_percent
    )
}

/// Inspect `/proc/*/fd` (with `/usr/bin/fuser -m` fallback if available) for processes
/// holding open file descriptors under `target_path`.
/// Never fails if `/proc` entries are unreadable due to permissions.
#[cfg(target_os = "linux")]
pub fn find_blocking_processes(target_path: &Path) -> Vec<model::BlockingProcess> {
    let mut blockers = Vec::new();
    let target_str = target_path.to_string_lossy();
    let mut seen_pids = std::collections::HashSet::new();

    if let Ok(proc_entries) = std::fs::read_dir("/proc") {
        for entry in proc_entries.flatten() {
            let name = entry.file_name();
            let Some(pid_str) = name.to_str() else {
                continue;
            };
            let Ok(pid) = pid_str.parse::<u32>() else {
                continue;
            };
            let fd_dir = entry.path().join("fd");
            let Ok(fds) = std::fs::read_dir(&fd_dir) else {
                continue;
            };
            for fd in fds.flatten() {
                let Ok(link) = std::fs::read_link(fd.path()) else {
                    continue;
                };
                let link_str = link.to_string_lossy();
                if link_str == target_str.as_ref()
                    || link_str.starts_with(&format!("{}/", target_str.trim_end_matches('/')))
                {
                    if seen_pids.insert(pid) {
                        let comm = std::fs::read_to_string(entry.path().join("comm"))
                            .map(|s| s.trim().to_string())
                            .unwrap_or_else(|_| "unknown".to_string());
                        blockers.push(model::BlockingProcess {
                            pid,
                            comm,
                            fd_target: link_str.into_owned(),
                        });
                    }
                    break;
                }
            }
        }
    }

    if blockers.is_empty() && Path::new("/usr/bin/fuser").exists() {
        if let Ok(out) = std::process::Command::new("/usr/bin/fuser")
            .args(["-m", target_str.as_ref()])
            .output()
        {
            let combined = format!(
                "{} {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            for tok in combined.split_whitespace() {
                let digits = tok.trim_end_matches(|c: char| !c.is_ascii_digit());
                if let Ok(pid) = digits.parse::<u32>() {
                    if seen_pids.insert(pid) {
                        let comm = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                            .map(|s| s.trim().to_string())
                            .unwrap_or_else(|_| "unknown".to_string());
                        blockers.push(model::BlockingProcess {
                            pid,
                            comm,
                            fd_target: target_str.clone().into_owned(),
                        });
                    }
                }
            }
        }
    }

    blockers
}

#[cfg(not(target_os = "linux"))]
pub fn find_blocking_processes(_target_path: &Path) -> Vec<model::BlockingProcess> {
    Vec::new()
}
