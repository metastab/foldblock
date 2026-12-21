#[cfg(target_os = "linux")]
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::time::Duration;

use storage_core::analyzer::{
    is_protected_analyzer_path as core_is_protected_analyzer_path, scan_path_with_mode, ScanMode,
    ScanOptions, ScanReport,
};
use storage_core::apps::{
    clear_app_paths_checked, discover_installed_apps, AppDiscoveryEnv, InstalledApp,
};
#[cfg(target_os = "linux")]
use storage_core::apps::{validate_flatpak_app_id, validate_pacman_package_name, AppSourceKind};
use storage_core::build_local_snapshot;
#[cfg(not(target_os = "windows"))]
use storage_core::cleanup::{allowed_user_cleanup_roots, clear_directory_contents_checked};
use storage_core::cleanup::{scan_cleanup_plan, verify_action_plan, CleanupScanEnv};
use storage_core::error::{Result, StorageError};
#[cfg(target_os = "linux")]
use storage_core::find_blocking_processes;
use storage_core::ipc::default_plan_dir;
#[cfg(target_os = "linux")]
use storage_core::ipc::{default_user_socket_path, UserDaemonRequest, UserDaemonResponse};
use storage_core::lsblk::{filter_removable_devices, flatten_devices, read_lsblk_devices};
#[cfg(target_os = "linux")]
use storage_core::model::MountStatus;
use storage_core::model::{
    now_epoch_secs, ActionPlan, BlockDevice, BtrfsSummary, CleanupExecutionResult,
    CleanupTargetKind, SmartHealth, SnapperSnapshot, StorageSnapshot, ThresholdConfig,
    WaybarOutput,
};
#[cfg(target_os = "linux")]
use storage_core::mountinfo::is_system_protected_mount;
use storage_core::render_waybar_output;
#[cfg(target_os = "linux")]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(target_os = "linux")]
use tokio::net::UnixStream;
#[cfg(target_os = "linux")]
use zbus::zvariant::{OwnedObjectPath, Value};
#[cfg(target_os = "linux")]
use zbus::Connection;

#[cfg(target_os = "linux")]
const DAEMON_WAYBAR_TIMEOUT: Duration = Duration::from_millis(35);
#[cfg(target_os = "linux")]
const DAEMON_REQ_TIMEOUT: Duration = Duration::from_millis(250);

#[cfg(target_os = "linux")]
async fn request_user_daemon(
    req: &UserDaemonRequest,
    timeout: Duration,
) -> Result<UserDaemonResponse> {
    let sock_path = std::env::var_os("STORAGED_USER_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(default_user_socket_path);

    let fut = async {
        let stream = UnixStream::connect(&sock_path)
            .await
            .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
        let (reader, mut writer) = stream.into_split();
        let mut line = serde_json::to_string(req).map_err(|e| StorageError::Parse {
            context: "IPC request".to_string(),
            message: e.to_string(),
        })?;
        line.push('\n');
        writer.write_all(line.as_bytes()).await?;
        writer.flush().await?;

        let mut lines = BufReader::new(reader).lines();
        let resp_line = lines.next_line().await?.ok_or_else(|| {
            StorageError::DaemonUnavailable("storaged-user closed connection".to_string())
        })?;
        serde_json::from_str::<UserDaemonResponse>(&resp_line).map_err(|e| StorageError::Parse {
            context: "IPC response".to_string(),
            message: e.to_string(),
        })
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| StorageError::DaemonUnavailable("storaged-user timed out".to_string()))?
}

pub async fn fetch_snapshot(no_daemon: bool) -> Result<StorageSnapshot> {
    #[cfg(target_os = "linux")]
    if !no_daemon {
        if let Ok(UserDaemonResponse::Snapshot { snapshot }) =
            request_user_daemon(&UserDaemonRequest::GetSnapshot, DAEMON_REQ_TIMEOUT).await
        {
            if snapshot.generated_at_epoch > 0 {
                return Ok(snapshot);
            }
        }
    }
    let _ = no_daemon;
    let thresholds = ThresholdConfig::default();
    tokio::task::spawn_blocking(move || build_local_snapshot(&thresholds))
        .await
        .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

pub async fn fetch_waybar_status(no_daemon: bool) -> Result<WaybarOutput> {
    #[cfg(target_os = "linux")]
    if !no_daemon {
        if let Ok(UserDaemonResponse::Waybar { waybar }) =
            request_user_daemon(&UserDaemonRequest::GetWaybarStatus, DAEMON_WAYBAR_TIMEOUT).await
        {
            return Ok(waybar);
        }
    }
    let _ = no_daemon;
    let thresholds = ThresholdConfig::default();
    let snap = tokio::task::spawn_blocking(move || build_local_snapshot(&thresholds))
        .await
        .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
    Ok(render_waybar_output(&snap))
}

pub async fn fetch_devices(no_daemon: bool, removable_only: bool) -> Result<Vec<BlockDevice>> {
    let devices = if !no_daemon {
        if let Ok(snap) = fetch_snapshot(false).await {
            if !snap.devices.is_empty() {
                snap.devices
            } else {
                tokio::task::spawn_blocking(read_lsblk_devices)
                    .await
                    .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
            }
        } else {
            tokio::task::spawn_blocking(read_lsblk_devices)
                .await
                .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
        }
    } else {
        tokio::task::spawn_blocking(read_lsblk_devices)
            .await
            .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
    };

    if removable_only {
        Ok(filter_removable_devices(&devices))
    } else {
        Ok(devices)
    }
}

pub async fn analyze_path(
    no_daemon: bool,
    opts: &ScanOptions,
    force_refresh: bool,
) -> Result<ScanReport> {
    analyze_path_with_mode(no_daemon, opts, ScanMode::Auto, force_refresh).await
}

pub async fn analyze_path_with_mode(
    no_daemon: bool,
    opts: &ScanOptions,
    mode: ScanMode,
    force_refresh: bool,
) -> Result<ScanReport> {
    #[cfg(target_os = "linux")]
    if !no_daemon {
        let req = UserDaemonRequest::AnalyzePath {
            root: opts.root.to_string_lossy().into_owned(),
            one_file_system: opts.one_file_system,
            excludes: opts.excludes.clone(),
            force_refresh,
        };
        if let Ok(UserDaemonResponse::AnalyzeReport { report }) =
            request_user_daemon(&req, Duration::from_secs(30)).await
        {
            return Ok(report);
        }
    }
    let _ = (no_daemon, force_refresh);
    let cloned = opts.clone();
    tokio::task::spawn_blocking(move || scan_path_with_mode(&cloned, mode, None))
        .await
        .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

pub async fn resolve_mount_target(no_daemon: bool, mount_or_uuid: &str) -> Result<String> {
    let snap = fetch_snapshot(no_daemon).await?;
    let trimmed = mount_or_uuid.trim();
    if let Some(m) = snap
        .mounts
        .iter()
        .find(|m| m.mount_point == trimmed || m.source == trimmed)
    {
        return Ok(m.mount_point.clone());
    }
    for dev in flatten_devices(&snap.devices) {
        if dev.path == trimmed
            || dev.uuid.as_deref() == Some(trimmed)
            || dev.label.as_deref() == Some(trimmed)
        {
            if let Some(mp) = dev.mountpoints.iter().find(|mp| *mp != "[SWAP]") {
                return Ok(mp.clone());
            }
        }
    }
    Err(StorageError::InvalidArgument(format!(
        "no mounted filesystem found for `{mount_or_uuid}`"
    )))
}

pub fn is_protected_analyzer_path(path: &Path) -> bool {
    core_is_protected_analyzer_path(path)
}

pub fn trash_path_checked(target_path: &str) -> Result<()> {
    let canonical = std::fs::canonicalize(target_path)?;
    if is_protected_analyzer_path(&canonical) {
        return Err(StorageError::GuardrailBlocked(format!(
            "refusing to delete protected system path `{}`",
            canonical.display()
        )));
    }
    trash::delete(&canonical).map_err(|e| StorageError::CommandFailed {
        program: "trash".to_string(),
        code: None,
        stderr: e.to_string(),
    })
}

pub async fn scan_cleanup(
    no_daemon: bool,
    targets: Vec<CleanupTargetKind>,
    keep_versions: u32,
) -> Result<ActionPlan> {
    #[cfg(target_os = "linux")]
    let plan = {
        let target_strs: Vec<String> = targets.iter().map(|t| t.as_str().to_string()).collect();
        if !no_daemon {
            if let Ok(UserDaemonResponse::CleanupPlan { plan }) = request_user_daemon(
                &UserDaemonRequest::ScanCleanup {
                    targets: target_strs,
                    keep_versions,
                },
                Duration::from_secs(5),
            )
            .await
            {
                plan
            } else {
                let env = CleanupScanEnv::from_process_env();
                tokio::task::spawn_blocking(move || {
                    scan_cleanup_plan(&targets, keep_versions, &env)
                })
                .await
                .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
            }
        } else {
            let env = CleanupScanEnv::from_process_env();
            tokio::task::spawn_blocking(move || scan_cleanup_plan(&targets, keep_versions, &env))
                .await
                .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
        }
    };
    #[cfg(not(target_os = "linux"))]
    let plan = {
        let _ = no_daemon;
        let env = CleanupScanEnv::from_process_env();
        tokio::task::spawn_blocking(move || scan_cleanup_plan(&targets, keep_versions, &env))
            .await
            .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??
    };

    save_plan_to_disk(&plan)?;
    Ok(plan)
}

fn plan_file_path(digest: &str) -> Result<PathBuf> {
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(StorageError::PlanInvalid(
            "plan digest must be a 64-character SHA-256 hex string".to_string(),
        ));
    }
    Ok(default_plan_dir().join(format!("{}.json", digest.to_ascii_lowercase())))
}

pub fn save_plan_to_disk(plan: &ActionPlan) -> Result<()> {
    let path = plan_file_path(&plan.plan_digest)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(target_os = "linux")]
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    let body = serde_json::to_string_pretty(plan).map_err(|e| StorageError::Parse {
        context: "save cleanup plan".to_string(),
        message: e.to_string(),
    })?;
    std::fs::write(&path, body)?;
    #[cfg(target_os = "linux")]
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

pub fn load_verified_plan(digest: &str) -> Result<ActionPlan> {
    let path = plan_file_path(digest)?;
    if !path.exists() {
        return Err(StorageError::PlanInvalid(format!(
            "no saved cleanup plan found for digest {digest}; run `storagectl clean scan` first"
        )));
    }
    let raw = std::fs::read_to_string(&path)?;
    let plan: ActionPlan =
        serde_json::from_str(&raw).map_err(|e| StorageError::PlanInvalid(e.to_string()))?;
    verify_action_plan(&plan, &digest.to_ascii_lowercase(), now_epoch_secs())?;
    Ok(plan)
}

pub async fn execute_cleanup_plan(
    plan: &ActionPlan,
    interactive: bool,
) -> Result<CleanupExecutionResult> {
    verify_action_plan(plan, &plan.plan_digest, now_epoch_secs())?;

    let mut executed_items = 0usize;
    let mut reclaimed_bytes_estimated = 0u64;
    let mut messages = Vec::new();

    #[cfg(target_os = "linux")]
    let needs_root = plan.items.iter().any(|i| i.requires_root);
    #[cfg(target_os = "linux")]
    if needs_root {
        let plan_json = serde_json::to_string(plan).map_err(|e| StorageError::Parse {
            context: "serialize plan".to_string(),
            message: e.to_string(),
        })?;
        let proxy = helper_proxy().await?;
        let res_json: String = proxy
            .call(
                "ExecutePlan",
                &(plan_json, plan.plan_digest.clone(), interactive),
            )
            .await
            .map_err(map_helper_dbus_error)?;
        let root_res: CleanupExecutionResult =
            serde_json::from_str(&res_json).map_err(|e| StorageError::Parse {
                context: "helper ExecutePlan result".to_string(),
                message: e.to_string(),
            })?;
        executed_items += root_res.executed_items;
        reclaimed_bytes_estimated =
            reclaimed_bytes_estimated.saturating_add(root_res.reclaimed_bytes_estimated);
        messages.extend(root_res.messages);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = interactive;

    let env = CleanupScanEnv::from_process_env();
    #[cfg(not(target_os = "windows"))]
    let allowed_roots = allowed_user_cleanup_roots(&env);
    #[cfg(target_os = "windows")]
    let win_env = storage_core::windows_cleanup::WindowsCleanupEnv::from_process_env();
    for item in &plan.items {
        if !item.requires_root {
            #[cfg(target_os = "windows")]
            {
                let item_clone = item.clone();
                let env_clone = env.clone();
                let wenv_clone = win_env.clone();
                let (removed, remaining) = tokio::task::spawn_blocking(move || {
                    storage_core::windows_cleanup::execute_windows_cleanup_item(
                        &item_clone,
                        &env_clone,
                        &wenv_clone,
                    )
                })
                .await
                .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
                executed_items += 1;
                reclaimed_bytes_estimated = reclaimed_bytes_estimated.saturating_add(removed);
                if remaining > 0 {
                    messages.push(format!(
                        "{}: cleaned ({removed} bytes, {remaining} bytes skipped/in-use)",
                        item.path
                    ));
                } else {
                    messages.push(format!("{}: cleaned ({removed} bytes)", item.path));
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let p = Path::new(&item.path);
                if p.exists() {
                    let removed = clear_directory_contents_checked(p, &allowed_roots)?;
                    executed_items += 1;
                    reclaimed_bytes_estimated = reclaimed_bytes_estimated.saturating_add(removed);
                    messages.push(format!("{}: cleaned ({removed} bytes)", item.path));
                }
            }
        }
    }

    let _ = plan_file_path(&plan.plan_digest).map(std::fs::remove_file);

    Ok(CleanupExecutionResult {
        plan_digest: plan.plan_digest.clone(),
        executed_items,
        reclaimed_bytes_estimated,
        messages,
    })
}

#[cfg(target_os = "linux")]
async fn helper_proxy() -> Result<zbus::Proxy<'static>> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(format!("system D-Bus error: {e}")))?;
    zbus::Proxy::new(
        &conn,
        "org.storagemgr.Helper1",
        "/org/storagemgr/Helper1",
        "org.storagemgr.Helper1",
    )
    .await
    .map_err(map_helper_dbus_error)
}

#[cfg(target_os = "linux")]
fn map_helper_dbus_error(err: zbus::Error) -> StorageError {
    if let zbus::Error::MethodError(name, detail, _) = &err {
        let name_str = name.as_str();
        let msg = detail.clone().unwrap_or_else(|| err.to_string());
        return match name_str {
            "org.storagemgr.Error.AuthDenied" => StorageError::AuthDenied(msg),
            "org.storagemgr.Error.AuthCancelled" => StorageError::AuthCancelled(msg),
            "org.storagemgr.Error.NoPolkitAgent" => StorageError::NoPolkitAgent(msg),
            "org.storagemgr.Error.AuthRequired" => StorageError::AuthRequired(msg),
            "org.storagemgr.Error.InvalidArgument" => StorageError::InvalidArgument(msg),
            "org.storagemgr.Error.GuardrailBlocked" => StorageError::GuardrailBlocked(msg),
            "org.storagemgr.Error.PlanInvalid" => StorageError::PlanInvalid(msg),
            "org.storagemgr.Error.Unsupported" => StorageError::Unsupported {
                filesystem: "target".to_string(),
                operation: msg,
            },
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner" => StorageError::DaemonUnavailable(
                "storaged-helper (org.storagemgr.Helper1) is not installed on the system D-Bus; install data/dbus/* and data/polkit/*".to_string(),
            ),
            "org.freedesktop.DBus.Error.UnknownMethod" => StorageError::DaemonUnavailable(
                "installed storaged-helper D-Bus service is outdated; upgrade the storagemgr system package and reload systemd/dbus".to_string(),
            ),
            _ => StorageError::CommandFailed {
                program: "storaged-helper".to_string(),
                code: None,
                stderr: msg,
            },
        };
    }
    StorageError::DaemonUnavailable(err.to_string())
}

#[cfg(target_os = "linux")]
pub fn ensure_mount_is_btrfs(mounts: &[MountStatus], mount_point: &str) -> Result<()> {
    let canonical = std::fs::canonicalize(mount_point)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| mount_point.to_string());
    if let Some(m) = mounts.iter().find(|m| m.mount_point == canonical) {
        if !m.capabilities.supports_subvolumes {
            return Err(StorageError::Unsupported {
                filesystem: m.fs_type.clone(),
                operation: "btrfs".to_string(),
            });
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn read_smart_health(device_or_uuid: &str, interactive: bool) -> Result<SmartHealth> {
    let proxy = helper_proxy().await?;
    let json: String = proxy
        .call("ReadSmart", &(device_or_uuid, interactive))
        .await
        .map_err(map_helper_dbus_error)?;
    serde_json::from_str(&json).map_err(|e| StorageError::Parse {
        context: "SmartHealth JSON".to_string(),
        message: e.to_string(),
    })
}

#[cfg(target_os = "windows")]
pub async fn read_smart_health(device_or_uuid: &str, _interactive: bool) -> Result<SmartHealth> {
    let dev = device_or_uuid.to_string();
    tokio::task::spawn_blocking(move || storage_core::smart::read_windows_smart(&dev))
        .await
        .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

#[cfg(target_os = "linux")]
pub async fn inspect_btrfs(
    mount_point: &str,
    include_compsize: bool,
    interactive: bool,
) -> Result<BtrfsSummary> {
    let snap = fetch_snapshot(true).await?;
    ensure_mount_is_btrfs(&snap.mounts, mount_point)?;

    let proxy = helper_proxy().await?;
    let json: String = proxy
        .call(
            "InspectBtrfs",
            &(mount_point, include_compsize, interactive),
        )
        .await
        .map_err(map_helper_dbus_error)?;
    serde_json::from_str(&json).map_err(|e| StorageError::Parse {
        context: "BtrfsSummary JSON".to_string(),
        message: e.to_string(),
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn inspect_btrfs(
    _mount_point: &str,
    _include_compsize: bool,
    _interactive: bool,
) -> Result<BtrfsSummary> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Btrfs is Linux-only".to_string(),
    })
}

#[cfg(target_os = "linux")]
pub async fn start_btrfs_job(
    operation: &str,
    mount_point: &str,
    dusage: u8,
    interactive: bool,
) -> Result<String> {
    let snap = fetch_snapshot(true).await?;
    ensure_mount_is_btrfs(&snap.mounts, mount_point)?;

    let proxy = helper_proxy().await?;
    let path: OwnedObjectPath = proxy
        .call(
            "StartBtrfsJob",
            &(operation, mount_point, dusage, interactive),
        )
        .await
        .map_err(map_helper_dbus_error)?;
    Ok(path.to_string())
}

#[cfg(not(target_os = "linux"))]
pub async fn start_btrfs_job(
    _operation: &str,
    _mount_point: &str,
    _dusage: u8,
    _interactive: bool,
) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Btrfs is Linux-only".to_string(),
    })
}

#[cfg(target_os = "linux")]
pub async fn get_btrfs_op_status(
    operation: &str,
    mount_point: &str,
    interactive: bool,
) -> Result<String> {
    let snap = fetch_snapshot(true).await?;
    ensure_mount_is_btrfs(&snap.mounts, mount_point)?;

    let proxy = helper_proxy().await?;
    proxy
        .call("GetBtrfsOpStatus", &(operation, mount_point, interactive))
        .await
        .map_err(map_helper_dbus_error)
}

#[cfg(not(target_os = "linux"))]
pub async fn get_btrfs_op_status(
    _operation: &str,
    _mount_point: &str,
    _interactive: bool,
) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Btrfs is Linux-only".to_string(),
    })
}

#[cfg(target_os = "linux")]
pub async fn cancel_btrfs_op(
    operation: &str,
    mount_point: &str,
    interactive: bool,
) -> Result<String> {
    let snap = fetch_snapshot(true).await?;
    ensure_mount_is_btrfs(&snap.mounts, mount_point)?;

    let proxy = helper_proxy().await?;
    proxy
        .call("CancelBtrfsOp", &(operation, mount_point, interactive))
        .await
        .map_err(map_helper_dbus_error)
}

#[cfg(not(target_os = "linux"))]
pub async fn cancel_btrfs_op(
    _operation: &str,
    _mount_point: &str,
    _interactive: bool,
) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Btrfs is Linux-only".to_string(),
    })
}

#[cfg(target_os = "linux")]
pub async fn list_snapshots(
    config: Option<&str>,
    interactive: bool,
) -> Result<Vec<SnapperSnapshot>> {
    let proxy = helper_proxy().await?;
    let cfg = config.unwrap_or("");
    let json: String = proxy
        .call("ListSnapshots", &(cfg, interactive))
        .await
        .map_err(map_helper_dbus_error)?;
    serde_json::from_str(&json).map_err(|e| StorageError::Parse {
        context: "SnapperSnapshot list".to_string(),
        message: e.to_string(),
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn list_snapshots(
    _config: Option<&str>,
    _interactive: bool,
) -> Result<Vec<SnapperSnapshot>> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Snapper is Linux-only".to_string(),
    })
}

#[cfg(target_os = "linux")]
pub async fn create_snapshot(
    config: Option<&str>,
    description: Option<&str>,
    interactive: bool,
) -> Result<String> {
    let proxy = helper_proxy().await?;
    proxy
        .call(
            "CreateSnapshot",
            &(
                config.unwrap_or("root"),
                description.unwrap_or("storagectl manual snapshot"),
                interactive,
            ),
        )
        .await
        .map_err(map_helper_dbus_error)
}

#[cfg(not(target_os = "linux"))]
pub async fn create_snapshot(
    _config: Option<&str>,
    _description: Option<&str>,
    _interactive: bool,
) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "Snapper is Linux-only".to_string(),
    })
}

pub async fn delete_snapshot(
    config: Option<&str>,
    id: u64,
    dry_run: bool,
    interactive: bool,
) -> Result<String> {
    if id == 0 {
        return Err(StorageError::GuardrailBlocked(
            "refusing to delete snapper snapshot 0 (active current subvolume)".to_string(),
        ));
    }
    #[cfg(target_os = "linux")]
    {
        let proxy = helper_proxy().await?;
        return proxy
            .call(
                "DeleteSnapshot",
                &(config.unwrap_or("root"), id, dry_run, interactive),
            )
            .await
            .map_err(map_helper_dbus_error);
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (config, dry_run, interactive);
        Err(StorageError::Unsupported {
            filesystem: std::env::consts::OS.to_string(),
            operation: "Snapper is Linux-only".to_string(),
        })
    }
}

#[cfg(target_os = "linux")]
pub async fn watch_events() -> Result<()> {
    let sock_path = std::env::var_os("STORAGED_USER_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(default_user_socket_path);

    let stream = UnixStream::connect(&sock_path).await.map_err(|e| {
        StorageError::DaemonUnavailable(format!(
            "cannot connect to storaged-user at {}: {e}",
            sock_path.display()
        ))
    })?;
    let (reader, mut writer) = stream.into_split();
    let req_line = format!(
        "{}\n",
        serde_json::to_string(&UserDaemonRequest::SubscribeEvents).map_err(|e| {
            StorageError::Parse {
                context: "watch request".to_string(),
                message: e.to_string(),
            }
        })?
    );
    writer.write_all(req_line.as_bytes()).await?;
    writer.flush().await?;

    let mut lines = BufReader::new(reader).lines();
    while let Some(line) = lines.next_line().await? {
        if let Ok(UserDaemonResponse::Event { event }) = serde_json::from_str(&line) {
            println!(
                "{}",
                serde_json::to_string(&event).unwrap_or_else(|_| line.clone())
            );
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub async fn watch_events() -> Result<()> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "storaged-user event stream is Linux-only".to_string(),
    })
}

// --- UDisks2 Delegation ---

#[cfg(target_os = "linux")]
async fn resolve_udisks_object(conn: &Connection, uuid_or_path: &str) -> Result<OwnedObjectPath> {
    let manager = zbus::Proxy::new(
        conn,
        "org.freedesktop.UDisks2",
        "/org/freedesktop/UDisks2/Manager",
        "org.freedesktop.UDisks2.Manager",
    )
    .await
    .map_err(map_udisks_error)?;

    let mut devspec: HashMap<&str, Value<'_>> = HashMap::new();
    let trimmed = uuid_or_path.trim();
    let dev_candidate = format!("/dev/{trimmed}");
    if trimmed.starts_with('/') {
        devspec.insert("path", Value::from(trimmed));
    } else if let Some(uuid) = trimmed.strip_prefix("UUID=") {
        devspec.insert("uuid", Value::from(uuid));
    } else if Path::new(&dev_candidate).exists() {
        devspec.insert("path", Value::from(dev_candidate));
    } else {
        devspec.insert("uuid", Value::from(trimmed));
    }

    let options: HashMap<&str, Value<'_>> = HashMap::new();
    let paths: Vec<OwnedObjectPath> = manager
        .call("ResolveDevice", &(devspec, options))
        .await
        .map_err(map_udisks_error)?;

    paths.into_iter().next().ok_or_else(|| {
        StorageError::InvalidArgument(format!(
            "no UDisks2 block device found for `{uuid_or_path}`"
        ))
    })
}

#[cfg(target_os = "linux")]
fn udisks_options(interactive: bool) -> HashMap<&'static str, Value<'static>> {
    let mut opts = HashMap::new();
    opts.insert("auth.no_user_interaction", Value::Bool(!interactive));
    opts
}

#[cfg(target_os = "linux")]
async fn read_udisks_mountpoints(conn: &Connection, obj_path: &OwnedObjectPath) -> Vec<String> {
    let Ok(proxy) = zbus::Proxy::new(
        conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Filesystem",
    )
    .await
    else {
        return Vec::new();
    };
    let Ok(raw): std::result::Result<Vec<Vec<u8>>, _> = proxy.get_property("MountPoints").await
    else {
        return Vec::new();
    };
    raw.into_iter()
        .filter_map(|mut bytes| {
            while bytes.last() == Some(&0) {
                bytes.pop();
            }
            String::from_utf8(bytes).ok()
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn map_udisks_error(err: zbus::Error) -> StorageError {
    if let zbus::Error::MethodError(name, detail, _) = &err {
        let n = name.as_str();
        let msg = detail.clone().unwrap_or_else(|| err.to_string());
        return match n {
            "org.freedesktop.UDisks2.Error.NotAuthorized" => StorageError::AuthDenied(msg),
            "org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain" => {
                StorageError::AuthRequired(msg)
            }
            "org.freedesktop.UDisks2.Error.NotAuthorizedDismissed" => {
                StorageError::AuthCancelled(msg)
            }
            "org.freedesktop.UDisks2.Error.DeviceBusy" => StorageError::DeviceBusy {
                target: "device".to_string(),
                blockers: Vec::new(),
            },
            _ => StorageError::CommandFailed {
                program: "udisks2".to_string(),
                code: None,
                stderr: msg,
            },
        };
    }
    StorageError::DaemonUnavailable(format!("UDisks2 D-Bus error: {err}"))
}

#[cfg(target_os = "linux")]
fn enrich_busy_error(err: StorageError, target: &str, mountpoints: &[String]) -> StorageError {
    if let StorageError::DeviceBusy { .. } = err {
        let mut blockers = Vec::new();
        for mp in mountpoints {
            blockers.extend(find_blocking_processes(Path::new(mp)));
        }
        return StorageError::DeviceBusy {
            target: target.to_string(),
            blockers,
        };
    }
    err
}

#[cfg(target_os = "linux")]
pub async fn udisks_mount(uuid_or_path: &str, interactive: bool) -> Result<String> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
    let obj_path = resolve_udisks_object(&conn, uuid_or_path).await?;
    let fs_proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Filesystem",
    )
    .await
    .map_err(map_udisks_error)?;

    let mount_path: String = fs_proxy
        .call("Mount", &(udisks_options(interactive),))
        .await
        .map_err(map_udisks_error)?;
    Ok(mount_path)
}

#[cfg(target_os = "linux")]
pub async fn udisks_unmount(uuid_or_path: &str, interactive: bool) -> Result<()> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
    let obj_path = resolve_udisks_object(&conn, uuid_or_path).await?;
    let mountpoints = read_udisks_mountpoints(&conn, &obj_path).await;
    for mp in &mountpoints {
        if is_system_protected_mount(mp) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to unmount protected system partition `{mp}`"
            )));
        }
    }

    let fs_proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Filesystem",
    )
    .await
    .map_err(map_udisks_error)?;

    fs_proxy
        .call::<_, _, ()>("Unmount", &(udisks_options(interactive),))
        .await
        .map_err(|e| enrich_busy_error(map_udisks_error(e), uuid_or_path, &mountpoints))?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn udisks_unlock(
    uuid_or_path: &str,
    passphrase: &str,
    interactive: bool,
) -> Result<String> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
    let obj_path = resolve_udisks_object(&conn, uuid_or_path).await?;
    let enc_proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Encrypted",
    )
    .await
    .map_err(map_udisks_error)?;

    let cleartext: OwnedObjectPath = enc_proxy
        .call("Unlock", &(passphrase, udisks_options(interactive)))
        .await
        .map_err(map_udisks_error)?;
    Ok(cleartext.to_string())
}

#[cfg(target_os = "linux")]
pub async fn udisks_lock(uuid_or_path: &str, interactive: bool) -> Result<()> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
    let obj_path = resolve_udisks_object(&conn, uuid_or_path).await?;
    let enc_proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Encrypted",
    )
    .await
    .map_err(map_udisks_error)?;

    enc_proxy
        .call::<_, _, ()>("Lock", &(udisks_options(interactive),))
        .await
        .map_err(|e| enrich_busy_error(map_udisks_error(e), uuid_or_path, &[]))?;
    Ok(())
}

#[cfg(target_os = "linux")]
pub async fn udisks_eject(uuid_or_path: &str, interactive: bool) -> Result<()> {
    let conn = Connection::system()
        .await
        .map_err(|e| StorageError::DaemonUnavailable(e.to_string()))?;
    let obj_path = resolve_udisks_object(&conn, uuid_or_path).await?;

    let mountpoints = read_udisks_mountpoints(&conn, &obj_path).await;
    for mp in &mountpoints {
        if is_system_protected_mount(mp) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to eject protected system mount `{mp}`"
            )));
        }
    }

    if !mountpoints.is_empty() {
        let fs_proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.UDisks2",
            obj_path.as_str(),
            "org.freedesktop.UDisks2.Filesystem",
        )
        .await
        .map_err(map_udisks_error)?;
        fs_proxy
            .call::<_, _, ()>("Unmount", &(udisks_options(interactive),))
            .await
            .map_err(|e| enrich_busy_error(map_udisks_error(e), uuid_or_path, &mountpoints))?;
    }

    let blk_proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        obj_path.as_str(),
        "org.freedesktop.UDisks2.Block",
    )
    .await
    .map_err(map_udisks_error)?;
    let drive_path: OwnedObjectPath = blk_proxy
        .get_property("Drive")
        .await
        .map_err(map_udisks_error)?;

    if drive_path.as_str() != "/" {
        let drive_proxy = zbus::Proxy::new(
            &conn,
            "org.freedesktop.UDisks2",
            drive_path.as_str(),
            "org.freedesktop.UDisks2.Drive",
        )
        .await
        .map_err(map_udisks_error)?;
        let ejectable: bool = drive_proxy.get_property("Ejectable").await.unwrap_or(false);
        if ejectable {
            let _ = drive_proxy
                .call::<_, _, ()>("Eject", &(udisks_options(interactive),))
                .await;
        }
        drive_proxy
            .call::<_, _, ()>("PowerOff", &(udisks_options(interactive),))
            .await
            .map_err(|e| enrich_busy_error(map_udisks_error(e), uuid_or_path, &mountpoints))?;
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub async fn udisks_mount(_uuid_or_path: &str, _interactive: bool) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "UDisks2 mount is Linux-only".to_string(),
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn udisks_unmount(_uuid_or_path: &str, _interactive: bool) -> Result<()> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "UDisks2 unmount is Linux-only".to_string(),
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn udisks_unlock(
    _uuid_or_path: &str,
    _passphrase: &str,
    _interactive: bool,
) -> Result<String> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "LUKS unlock is Linux-only".to_string(),
    })
}

#[cfg(not(target_os = "linux"))]
pub async fn udisks_lock(_uuid_or_path: &str, _interactive: bool) -> Result<()> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "LUKS lock is Linux-only".to_string(),
    })
}

#[cfg(target_os = "windows")]
pub async fn udisks_eject(uuid_or_path: &str, _interactive: bool) -> Result<()> {
    let target = uuid_or_path.to_string();
    tokio::task::spawn_blocking(move || storage_core::windows::windows_eject_volume(&target))
        .await
        .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub async fn udisks_eject(_uuid_or_path: &str, _interactive: bool) -> Result<()> {
    Err(StorageError::Unsupported {
        filesystem: std::env::consts::OS.to_string(),
        operation: "device eject unavailable".to_string(),
    })
}

// --- Installed Applications ---

#[derive(Debug, Clone, serde::Serialize)]
pub struct AppRemovalResult {
    pub app_id: String,
    pub app_name: String,
    pub package_removed: Option<String>,
    pub user_paths_removed: usize,
    pub user_bytes_freed: u64,
    pub total_bytes_reclaimed: u64,
    pub messages: Vec<String>,
}

pub async fn fetch_installed_apps() -> Result<Vec<InstalledApp>> {
    tokio::task::spawn_blocking(|| {
        let env = AppDiscoveryEnv::from_process_env();
        discover_installed_apps(&env)
    })
    .await
    .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

pub fn find_installed_app<'a>(apps: &'a [InstalledApp], query: &str) -> Result<&'a InstalledApp> {
    let q = query.trim();
    if let Some(app) = apps.iter().find(|a| a.id == q) {
        return Ok(app);
    }
    if let Some(app) = apps
        .iter()
        .find(|a| a.package_name.as_deref().is_some_and(|p| p == q))
    {
        return Ok(app);
    }
    if let Some(app) = apps.iter().find(|a| a.name.eq_ignore_ascii_case(q)) {
        return Ok(app);
    }
    Err(StorageError::InvalidArgument(format!(
        "no installed application found matching `{query}`"
    )))
}

pub async fn clean_app_cache(app: &InstalledApp) -> Result<(usize, u64)> {
    let paths = app.cache_paths.clone();
    tokio::task::spawn_blocking(move || {
        let env = AppDiscoveryEnv::from_process_env();
        clear_app_paths_checked(&paths, &env)
    })
    .await
    .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

pub async fn clean_app_storage(app: &InstalledApp) -> Result<(usize, u64)> {
    let mut paths = app.cache_paths.clone();
    paths.extend(app.storage_paths.clone());
    tokio::task::spawn_blocking(move || {
        let env = AppDiscoveryEnv::from_process_env();
        clear_app_paths_checked(&paths, &env)
    })
    .await
    .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))?
}

pub async fn remove_app_completely(
    app: &InstalledApp,
    keep_data: bool,
    interactive: bool,
) -> Result<AppRemovalResult> {
    if app.is_protected {
        return Err(StorageError::GuardrailBlocked(format!(
            "refusing to uninstall protected core package `{}`",
            app.package_name.as_deref().unwrap_or(&app.name)
        )));
    }

    let mut messages = Vec::new();
    #[allow(unused_assignments)]
    let (package_removed, system_freed): (Option<String>, u64) = {
        #[cfg(target_os = "linux")]
        {
            let mut pkg_rem = None;
            let mut sys_freed = 0u64;
            match app.source {
                AppSourceKind::PacmanRepo | AppSourceKind::AurForeign => {
                    if let Some(ref pkg) = app.package_name {
                        validate_pacman_package_name(pkg)?;
                        let proxy = helper_proxy().await?;
                        let msg: String = match proxy
                            .call::<_, _, String>("RemovePackage", &(pkg.clone(), interactive))
                            .await
                        {
                            Ok(m) => m,
                            Err(zbus::Error::MethodError(ref name, _, _))
                                if interactive
                                    && matches!(
                                        name.as_str(),
                                        "org.freedesktop.DBus.Error.UnknownMethod"
                                            | "org.freedesktop.DBus.Error.ServiceUnknown"
                                            | "org.freedesktop.DBus.Error.NameHasNoOwner"
                                    ) =>
                            {
                                let out = tokio::process::Command::new("/usr/bin/pkexec")
                                    .args(["/usr/bin/pacman", "-Rns", "--noconfirm", "--", pkg])
                                    .output()
                                    .await?;
                                if out.status.code() == Some(126) {
                                    return Err(StorageError::AuthCancelled(
                                        "Polkit authentication cancelled".to_string(),
                                    ));
                                }
                                if out.status.code() == Some(127) {
                                    return Err(StorageError::AuthDenied(
                                        "Polkit authorization failed or no agent running"
                                            .to_string(),
                                    ));
                                }
                                if !out.status.success() {
                                    return Err(StorageError::CommandFailed {
                                        program: "pacman".to_string(),
                                        code: out.status.code(),
                                        stderr: String::from_utf8_lossy(&out.stderr)
                                            .trim()
                                            .to_string(),
                                    });
                                }
                                format!("removed package `{pkg}` via pacman -Rns")
                            }
                            Err(err) => return Err(map_helper_dbus_error(err)),
                        };
                        messages.push(msg);
                        pkg_rem = Some(pkg.clone());
                        sys_freed = app.system_bytes;
                    }
                }
                AppSourceKind::Flatpak => {
                    if let Some(ref app_id) = app.package_name {
                        validate_flatpak_app_id(app_id)?;
                        let mut cmd = tokio::process::Command::new("/usr/bin/flatpak");
                        cmd.args(["uninstall", "-y"]);
                        if !keep_data {
                            cmd.arg("--delete-data");
                        }
                        cmd.arg(app_id);
                        let out = cmd.output().await?;
                        if !out.status.success() {
                            return Err(StorageError::CommandFailed {
                                program: "flatpak".to_string(),
                                code: out.status.code(),
                                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
                            });
                        }
                        messages.push(format!("uninstalled Flatpak `{app_id}`"));
                        pkg_rem = Some(app_id.clone());
                        sys_freed = app.system_bytes;
                    }
                }
                AppSourceKind::LocalDesktop => {
                    let local_paths = app.local_artifact_paths.clone();
                    let (cnt, freed) = tokio::task::spawn_blocking(move || {
                        let env = AppDiscoveryEnv::from_process_env();
                        clear_app_paths_checked(&local_paths, &env)
                    })
                    .await
                    .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
                    messages.push(format!("removed {cnt} local desktop/binary artifact(s)"));
                    sys_freed = freed;
                }
            }
            (pkg_rem, sys_freed)
        }
        #[cfg(target_os = "windows")]
        {
            let _ = interactive;
            let cloned_app = app.clone();
            let msg = tokio::task::spawn_blocking(move || {
                storage_core::windows::windows_uninstall_app(&cloned_app)
            })
            .await
            .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
            messages.push(msg);
            (app.package_name.clone(), app.system_bytes)
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = interactive;
            (None, 0)
        }
    };

    let mut user_paths_removed = 0usize;
    let mut user_bytes_freed = 0u64;
    if !keep_data {
        let mut user_paths = app.cache_paths.clone();
        user_paths.extend(app.storage_paths.clone());
        if !user_paths.is_empty() {
            let (cnt, freed) = tokio::task::spawn_blocking(move || {
                let env = AppDiscoveryEnv::from_process_env();
                clear_app_paths_checked(&user_paths, &env)
            })
            .await
            .map_err(|e| StorageError::Io(std::io::Error::other(e.to_string())))??;
            user_paths_removed = cnt;
            user_bytes_freed = freed;
            messages.push(format!("cleared {cnt} user cache/storage directory(s)"));
        }
    }

    Ok(AppRemovalResult {
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        package_removed,
        user_paths_removed,
        user_bytes_freed,
        total_bytes_reclaimed: system_freed.saturating_add(user_bytes_freed),
        messages,
    })
}
