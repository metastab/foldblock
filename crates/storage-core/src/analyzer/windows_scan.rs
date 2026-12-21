use std::path::Path;
use std::time::Instant;

use globset::GlobSet;

use super::windows_common::{
    cancelled_error, is_process_elevated, query_volume_fs_and_cluster, volume_root_drive_letter,
};
use super::windows_mft::{try_scan_mft, MftAttempt};
use super::windows_walker::{scan_directory_windows, WalkerConfig, WalkerStrategy};
use crate::analyzer::{ScanMode, ScanProgressCounters};
use crate::error::Result;

pub struct WindowsScanOutcome {
    pub tree: crate::analyzer::FsNode,
    pub extensions: Vec<crate::analyzer::ExtensionStat>,
    pub skipped_count: u64,
    pub skipped_paths: Vec<String>,
    pub scan_backend: String,
    pub fallback_reason: Option<String>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ElevationStatus {
    pub is_elevated: bool,
    pub is_ntfs_volume_root: bool,
    pub can_use_mft: bool,
    pub drive_letter: Option<String>,
    pub fs_type: Option<String>,
}

/// Checks whether a target path qualifies for elevated NTFS `$MFT` fast scanning.
/// Never elevates or triggers UAC; strictly read-only.
pub fn check_elevation_for_path(path: &Path) -> ElevationStatus {
    let is_elevated = is_process_elevated();
    let drive = volume_root_drive_letter(path);
    let fs_type = drive.and_then(|d| query_volume_fs_and_cluster(d).0);
    let is_ntfs_volume_root = drive.is_some()
        && fs_type
            .as_deref()
            .is_some_and(|s| s.eq_ignore_ascii_case("NTFS"));
    ElevationStatus {
        is_elevated,
        is_ntfs_volume_root,
        can_use_mft: is_elevated && is_ntfs_volume_root,
        drive_letter: drive.map(|d| format!(r"{d}:\")),
        fs_type,
    }
}

pub fn run_windows_scan(
    root_clean: &Path,
    root_name: &str,
    root_mtime_epoch: u64,
    globset: Option<GlobSet>,
    apparent_size_sort: bool,
    mode: ScanMode,
    progress: Option<&ScanProgressCounters>,
) -> Result<WindowsScanOutcome> {
    let t_total = Instant::now();
    let mut fallback_reason: Option<String> = None;

    if matches!(mode, ScanMode::Auto | ScanMode::Mft) {
        let drive = volume_root_drive_letter(root_clean);
        let is_ntfs_root = drive.is_some_and(|d| {
            query_volume_fs_and_cluster(d)
                .0
                .as_deref()
                .is_some_and(|fs| fs.eq_ignore_ascii_case("NTFS"))
        });

        if is_ntfs_root {
            if is_process_elevated() {
                if let Some(p) = progress {
                    p.set_backend_hint("mft");
                }
                match try_scan_mft(
                    root_clean,
                    root_name,
                    globset.as_ref(),
                    apparent_size_sort,
                    progress,
                )? {
                    MftAttempt::Ok { stats, .. } => {
                        return Ok(WindowsScanOutcome {
                            tree: stats.tree,
                            extensions: stats.extensions,
                            skipped_count: stats.skipped_count,
                            skipped_paths: stats.skipped_paths,
                            scan_backend: "mft".to_string(),
                            fallback_reason: None,
                            elapsed_ms: t_total.elapsed().as_millis() as u64,
                        });
                    }
                    MftAttempt::Cancelled => return Err(cancelled_error()),
                    MftAttempt::Unavailable(reason) => {
                        fallback_reason = Some(reason);
                    }
                }
            } else if mode == ScanMode::Mft {
                fallback_reason = Some(
                    "Administrator elevation required for NTFS MFT fast scan; fell back to walker"
                        .to_string(),
                );
            } else {
                fallback_reason =
                    Some("Standard user (non-elevated); using parallel NT walker".to_string());
            }
        } else if mode == ScanMode::Mft {
            fallback_reason = Some(
                "NTFS MFT fast scan requires a local NTFS volume root; fell back to walker"
                    .to_string(),
            );
        }
    }

    if let Some(p) = progress {
        p.set_backend_hint("walker");
    }

    let walker_cfg = default_winning_walker_config();
    let out = scan_directory_windows(
        root_clean,
        root_name,
        root_mtime_epoch,
        globset,
        apparent_size_sort,
        walker_cfg,
        progress,
    )?;

    Ok(WindowsScanOutcome {
        tree: out.stats.tree,
        extensions: out.stats.extensions,
        skipped_count: out.stats.skipped_count,
        skipped_paths: out.stats.skipped_paths,
        scan_backend: "walker".to_string(),
        fallback_reason,
        elapsed_ms: t_total.elapsed().as_millis() as u64,
    })
}

/// Returns the benchmark-winning non-elevated walker configuration.
pub fn default_winning_walker_config() -> WalkerConfig {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8);
    WalkerConfig {
        strategy: WalkerStrategy::NtDirectDir,
        num_threads: (cores / 2).clamp(4, 12),
        dir_buf_bytes: 128 * 1024,
        trust_allocation_size: true,
    }
}
