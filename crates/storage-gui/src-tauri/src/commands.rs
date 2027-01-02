use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::path::Component;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::desktop::{
    copy_text_wayland, list_open_with_apps_for_path, open_path_with_custom_command,
    open_path_with_desktop_app, open_terminal_at_path, read_entry_metadata,
    reveal_path_in_file_manager, EntryMetadataDto, OpenWithResponse,
};
#[cfg(target_os = "linux")]
use crate::polkit_agent::{
    ensure_desktop_polkit_agent, use_external_polkit_agent, PkttyAgentGuard, PolkitAuthBroker,
};
#[cfg(not(target_os = "android"))]
use storage_core::analyzer::is_protected_analyzer_path;
use storage_core::analyzer::{
    delete_analyzer_path_checked, scan_path_with_mode, ScanMode, ScanOptions, ScanProgressCounters,
    ScanReport,
};
use storage_core::apps::{
    clear_app_paths_checked, discover_installed_apps, AppDiscoveryEnv, AppSourceKind, InstalledApp,
};
#[cfg(target_os = "linux")]
use storage_core::apps::{validate_flatpak_app_id, validate_pacman_package_name};
use storage_core::build_local_snapshot;
#[cfg(not(any(target_os = "windows", target_os = "android")))]
use storage_core::cleanup::{allowed_user_cleanup_roots, clear_directory_contents_checked};
use storage_core::cleanup::{
    build_action_plan, default_cleanup_targets, scan_cleanup_plan, verify_action_plan,
    CleanupScanEnv, DEFAULT_PLAN_TTL_SECS,
};
#[cfg(target_os = "linux")]
use storage_core::find_blocking_processes;
#[cfg(target_os = "linux")]
use storage_core::ipc::{default_user_socket_path, UserDaemonRequest, UserDaemonResponse};
use storage_core::lsblk::read_lsblk_devices;
#[cfg(target_os = "linux")]
use storage_core::model::CleanupTargetKind;
use storage_core::model::{
    now_epoch_secs, ActionPlan, BlockDevice, CleanupExecutionResult, HealthSeverity, MountStatus,
    SmartHealth, StorageAlert, ThresholdConfig,
};
#[cfg(target_os = "linux")]
use storage_core::model::{BtrfsSummary, SnapperSnapshot};
#[cfg(target_os = "linux")]
use storage_core::mountinfo::{collect_real_mounts, is_system_protected_mount};
#[cfg(target_os = "linux")]
use storage_core::smart::parse_smartctl_json;
use tauri::{AppHandle, Emitter, State};
#[cfg(target_os = "linux")]
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(target_os = "linux")]
use tokio::net::UnixStream;
use tokio::sync::Mutex;
#[cfg(target_os = "linux")]
use zbus::zvariant::{OwnedObjectPath, Value};
#[cfg(target_os = "linux")]
use zbus::Connection;

#[tauri::command]
pub fn get_platform() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    }
}

#[derive(Default)]
pub struct GuiState {
    pub cleanup_plans: Mutex<HashMap<String, ActionPlan>>,
    pub analyze_cache: Mutex<HashMap<String, ScanReport>>,
    pub active_scan: Mutex<Option<Arc<ScanProgressCounters>>>,
    pub active_cleanup_scan: Mutex<Option<Arc<ScanProgressCounters>>>,
    #[cfg(not(target_os = "android"))]
    pub desktop_recent:
        Mutex<HashMap<String, Vec<storage_core::analyzer::recent::DesktopRecentFile>>>,
    #[cfg(not(target_os = "android"))]
    pub media_cache: crate::desktop_media::DesktopMediaCache,
    #[cfg(target_os = "linux")]
    pub polkit_broker: Arc<PolkitAuthBroker>,
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn submit_polkit_auth(
    state: State<'_, GuiState>,
    request_id: u64,
    password: Option<String>,
) -> Result<bool, String> {
    Ok(state.polkit_broker.submit(request_id, password).await)
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub async fn submit_polkit_auth(
    _state: State<'_, GuiState>,
    _request_id: u64,
    _password: Option<String>,
) -> Result<bool, String> {
    Ok(false)
}

#[derive(Debug, Clone, Serialize)]
pub struct OverviewSnapshot {
    pub generated_at_epoch: u64,
    pub overall_severity: HealthSeverity,
    pub mounts: Vec<MountStatus>,
    pub devices: Vec<BlockDevice>,
    pub alerts: Vec<StorageAlert>,
    pub snapshots_count: Option<usize>,
    pub smart_summary: Option<String>,
    pub active_jobs: usize,
    pub daemon_connected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SysfsDeviceInfo {
    pub rotational: Option<bool>,
    pub trim_supported: bool,
    pub scheduler: Option<String>,
    pub temp_celsius: Option<i64>,
}

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Serialize)]
pub struct BtrfsSummaryPlaceholder {}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Serialize)]
pub struct BtrfsStatus {
    pub supported: bool,
    pub btrfs_mounts: Vec<MountStatus>,
    pub selected_mount: Option<String>,
    pub summary: Option<BtrfsSummary>,
    pub snapshots: Vec<SnapperSnapshot>,
    pub active_jobs: Vec<String>,
    pub note: Option<String>,
}

#[cfg(not(target_os = "linux"))]
#[derive(Debug, Clone, Serialize)]
pub struct BtrfsStatus {
    pub supported: bool,
    pub btrfs_mounts: Vec<MountStatus>,
    pub selected_mount: Option<String>,
    pub summary: Option<BtrfsSummaryPlaceholder>,
    pub snapshots: Vec<serde_json::Value>,
    pub active_jobs: Vec<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScanOptionsDto {
    pub one_file_system: bool,
    pub apparent_size: bool,
    pub excludes: Vec<String>,
    pub force_refresh: Option<bool>,
    pub scan_mode: Option<ScanMode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalyzeProgressEvent {
    pub path: String,
    pub files_seen: u64,
    pub entries_seen: u64,
    pub files_total: Option<u64>,
    pub bytes_seen: u64,
    pub bytes_total: Option<u64>,
    pub percent: Option<f64>,
    pub scan_backend: String,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AnalyzeElevationStatusDto {
    pub is_elevated: bool,
    pub is_ntfs_volume_root: bool,
    pub can_use_mft: bool,
    pub drive_letter: Option<String>,
    pub fs_type: Option<String>,
    pub prompt_dismissed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupProgressEvent {
    pub percent: u8,
    pub message: String,
    pub current_item: Option<String>,
}

#[cfg(target_os = "linux")]
async fn try_user_daemon(req: &UserDaemonRequest, timeout: Duration) -> Option<UserDaemonResponse> {
    let sock_path = std::env::var_os("STORAGED_USER_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(default_user_socket_path);

    let fut = async {
        let stream = UnixStream::connect(&sock_path).await.ok()?;
        let (reader, mut writer) = stream.into_split();
        let mut line = serde_json::to_string(req).ok()?;
        line.push('\n');
        writer.write_all(line.as_bytes()).await.ok()?;
        writer.flush().await.ok()?;
        let mut lines = BufReader::new(reader).lines();
        let resp_line = lines.next_line().await.ok()??;
        serde_json::from_str::<UserDaemonResponse>(&resp_line).ok()
    };
    tokio::time::timeout(timeout, fut).await.ok().flatten()
}

#[cfg(target_os = "linux")]
async fn helper_proxy() -> Result<zbus::Proxy<'static>, String> {
    let conn = Connection::system()
        .await
        .map_err(|e| format!("System D-Bus connection failed: {e}"))?;
    zbus::Proxy::new(
        &conn,
        "org.storagemgr.Helper1",
        "/org/storagemgr/Helper1",
        "org.storagemgr.Helper1",
    )
    .await
    .map_err(|e| format!("Helper1 D-Bus proxy error: {e}"))
}

#[cfg(target_os = "linux")]
fn format_dbus_error(err: zbus::Error) -> String {
    if let zbus::Error::MethodError(name, detail, _) = &err {
        let n = name.as_str();
        let msg = detail.clone().unwrap_or_else(|| err.to_string());
        return match n {
            "org.storagemgr.Error.NoPolkitAgent" => {
                "No Polkit authentication agent is running. Start `plasma-polkit-agent` or `hyprpolkitagent`."
                    .to_string()
            }
            "org.storagemgr.Error.AuthCancelled" => "Authentication cancelled by user.".to_string(),
            "org.storagemgr.Error.AuthDenied" => format!("Authorization denied: {msg}"),
            "org.freedesktop.DBus.Error.ServiceUnknown"
            | "org.freedesktop.DBus.Error.NameHasNoOwner" => {
                "Privileged helper `org.storagemgr.Helper1` is not installed on system D-Bus."
                    .to_string()
            }
            "org.freedesktop.DBus.Error.UnknownMethod" => {
                "Installed `storaged-helper` is outdated; upgrade the `storagemgr` system package."
                    .to_string()
            }
            _ => msg,
        };
    }
    err.to_string()
}

#[tauri::command]
pub async fn get_overview() -> Result<OverviewSnapshot, String> {
    #[cfg(target_os = "linux")]
    if let Some(UserDaemonResponse::Snapshot { snapshot }) =
        try_user_daemon(&UserDaemonRequest::GetSnapshot, Duration::from_millis(200)).await
    {
        if snapshot.generated_at_epoch > 0 {
            return Ok(OverviewSnapshot {
                generated_at_epoch: snapshot.generated_at_epoch,
                overall_severity: snapshot.overall_severity,
                mounts: snapshot.mounts,
                devices: snapshot.devices,
                alerts: snapshot.alerts,
                snapshots_count: snapshot.snapshots_count,
                smart_summary: snapshot.smart_summary,
                active_jobs: snapshot.active_jobs,
                daemon_connected: true,
            });
        }
    }

    let snapshot = tokio::task::spawn_blocking(|| {
        let thresholds = ThresholdConfig::default();
        build_local_snapshot(&thresholds)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    Ok(OverviewSnapshot {
        generated_at_epoch: snapshot.generated_at_epoch,
        overall_severity: snapshot.overall_severity,
        mounts: snapshot.mounts,
        devices: snapshot.devices,
        alerts: snapshot.alerts,
        snapshots_count: snapshot.snapshots_count,
        smart_summary: snapshot.smart_summary,
        active_jobs: snapshot.active_jobs,
        daemon_connected: false,
    })
}

#[tauri::command]
pub async fn list_devices() -> Result<Vec<BlockDevice>, String> {
    tokio::task::spawn_blocking(read_lsblk_devices)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn get_device_sysfs(kname: String) -> Result<SysfsDeviceInfo, String> {
    if kname.contains('/') || kname.contains("..") || kname.is_empty() {
        return Err("invalid kernel device name".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let base = Path::new("/sys/block").join(&kname);
        let rotational = std::fs::read_to_string(base.join("queue/rotational"))
            .ok()
            .map(|s| s.trim() != "0");
        let trim_supported = std::fs::read_to_string(base.join("queue/discard_max_bytes"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0)
            > 0;
        let scheduler = std::fs::read_to_string(base.join("queue/scheduler"))
            .ok()
            .and_then(|s| {
                s.split_whitespace()
                    .find(|tok| tok.starts_with('[') && tok.ends_with(']'))
                    .map(|tok| tok.trim_matches(&['[', ']'][..]).to_string())
            });

        let mut temp_celsius = None;
        let hwmon_dir = base.join("device/hwmon");
        if let Ok(entries) = std::fs::read_dir(&hwmon_dir) {
            for ent in entries.flatten() {
                if let Ok(raw) = std::fs::read_to_string(ent.path().join("temp1_input")) {
                    if let Ok(millideg) = raw.trim().parse::<i64>() {
                        temp_celsius = Some(millideg / 1000);
                        break;
                    }
                }
            }
        }

        SysfsDeviceInfo {
            rotational,
            trim_supported,
            scheduler,
            temp_celsius,
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn get_device_sysfs(kname: String) -> Result<SysfsDeviceInfo, String> {
    if kname.is_empty() || kname.contains("..") {
        return Err("invalid device identifier".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let devices = read_lsblk_devices().unwrap_or_default();
        let matched = devices.into_iter().find(|d| {
            d.kname.eq_ignore_ascii_case(&kname)
                || d.name.eq_ignore_ascii_case(&kname)
                || d.path.eq_ignore_ascii_case(&kname)
        });
        match matched {
            Some(d) => {
                let is_nvme = d
                    .tran
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("nvme"));
                SysfsDeviceInfo {
                    rotational: is_nvme.then_some(false),
                    trim_supported: is_nvme,
                    scheduler: Some("Windows Storage Stack".to_string()),
                    temp_celsius: None,
                }
            }
            None => SysfsDeviceInfo {
                rotational: None,
                trim_supported: false,
                scheduler: Some("Windows Storage Stack".to_string()),
                temp_celsius: None,
            },
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
enum HelperOutcome<T> {
    Ok(T),
    FallbackPkexec,
}

#[cfg(target_os = "linux")]
fn is_appimage_runtime() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

#[cfg(target_os = "linux")]
fn resolve_host_binary(candidates: &[&str]) -> Option<PathBuf> {
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

#[cfg(target_os = "linux")]
fn missing_optional_tool_msg(tool: &str, pkg_hint: &str) -> String {
    format!("Optional host tool `{tool}` is not installed ({pkg_hint}).")
}

#[cfg(target_os = "linux")]
fn is_helper_unavailable_dbus_error(err: &zbus::Error) -> bool {
    matches!(
        err,
        zbus::Error::MethodError(name, _, _)
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
                    | "org.freedesktop.DBus.Error.UnknownMethod"
            )
    )
}

#[cfg(target_os = "linux")]
fn classify_helper_call<T>(res: Result<T, zbus::Error>) -> Result<HelperOutcome<T>, String> {
    match res {
        Ok(val) => Ok(HelperOutcome::Ok(val)),
        Err(err) if is_helper_unavailable_dbus_error(&err) => Ok(HelperOutcome::FallbackPkexec),
        Err(err) => Err(format_dbus_error(err)),
    }
}

#[cfg(target_os = "linux")]
async fn connect_helper_optional() -> Result<Option<zbus::Proxy<'static>>, String> {
    match helper_proxy().await {
        Ok(proxy) => Ok(Some(proxy)),
        Err(err)
            if err.contains("Helper1 D-Bus proxy error")
                || err.contains("System D-Bus connection failed") =>
        {
            Ok(None)
        }
        Err(err) => Err(err),
    }
}

#[cfg(target_os = "linux")]
fn validate_no_forbidden_chars(raw: &str, field: &str) -> Result<(), String> {
    const FORBIDDEN: &[char] = &[
        ';', '&', '|', '$', '`', '\n', '\r', '\0', '<', '>', '(', ')', '{', '}', '*', '?', '~',
        '\'', '"', '\\',
    ];
    if raw.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    if raw
        .chars()
        .any(|c| FORBIDDEN.contains(&c) || c.is_control())
    {
        return Err(format!("{field} contains forbidden characters"));
    }
    if Path::new(raw)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(format!("{field} must not contain '..'"));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn resolve_block_device_for_pkexec(device_or_uuid: &str) -> Result<PathBuf, String> {
    validate_no_forbidden_chars(device_or_uuid, "device")?;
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
        return Err(format!("Invalid device specifier `{device_or_uuid}`"));
    };

    let canonical = std::fs::canonicalize(&candidate)
        .map_err(|e| format!("Failed to resolve device `{}`: {e}", candidate.display()))?;
    if !canonical.starts_with("/dev/") {
        return Err(format!(
            "Blocked device `{}` outside /dev",
            canonical.display()
        ));
    }
    Ok(canonical)
}

#[cfg(target_os = "linux")]
async fn run_with_polkit_guard<T, F, Fut>(
    app: &AppHandle,
    broker: &Arc<PolkitAuthBroker>,
    mut make_call: F,
) -> Result<HelperOutcome<T>, String>
where
    F: FnMut(zbus::Proxy<'static>) -> Fut,
    Fut: std::future::Future<Output = Result<T, zbus::Error>>,
{
    let mut _guard = if use_external_polkit_agent() {
        None
    } else {
        match PkttyAgentGuard::start(app, broker.clone()) {
            Ok(g) => Some(g),
            Err(_) => {
                if !ensure_desktop_polkit_agent().await {
                    return Ok(HelperOutcome::FallbackPkexec);
                }
                None
            }
        }
    };

    let Some(proxy) = connect_helper_optional().await? else {
        return Ok(HelperOutcome::FallbackPkexec);
    };

    match make_call(proxy.clone()).await {
        Ok(val) => Ok(HelperOutcome::Ok(val)),
        Err(err) if is_helper_unavailable_dbus_error(&err) => Ok(HelperOutcome::FallbackPkexec),
        Err(zbus::Error::MethodError(ref name, _, _))
            if name.as_str() == "org.storagemgr.Error.NoPolkitAgent" =>
        {
            if _guard.is_none() {
                if let Ok(g) = PkttyAgentGuard::start(app, broker.clone()) {
                    _guard = Some(g);
                    match make_call(proxy).await {
                        Ok(res) => return Ok(HelperOutcome::Ok(res)),
                        Err(e)
                            if is_helper_unavailable_dbus_error(&e)
                                || matches!(
                                    &e,
                                    zbus::Error::MethodError(n, _, _)
                                        if n.as_str() == "org.storagemgr.Error.NoPolkitAgent"
                                ) =>
                        {
                            return Ok(HelperOutcome::FallbackPkexec);
                        }
                        Err(e) => return Err(format_dbus_error(e)),
                    }
                }
            }
            // If D-Bus subject matching still lacks an agent, fall back to controlling-PTY pkexec.
            Ok(HelperOutcome::FallbackPkexec)
        }
        Err(err) => Err(format_dbus_error(err)),
    }
}

#[cfg(target_os = "linux")]
async fn run_pkexec_allowlisted(
    app: &AppHandle,
    broker: &Arc<PolkitAuthBroker>,
    host_bin: &Path,
    args: &[&str],
) -> Result<std::process::Output, String> {
    let pkexec = resolve_host_binary(&["/usr/bin/pkexec", "/bin/pkexec"]).ok_or_else(|| {
        "Privilege escalation tool `pkexec` (polkit) was not found on this host.".to_string()
    })?;

    if use_external_polkit_agent() {
        let out = tokio::process::Command::new(&pkexec)
            .arg(host_bin)
            .args(args)
            .output()
            .await
            .map_err(|e| format!("Failed to run pkexec {}: {e}", host_bin.display()))?;

        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if out.stdout.is_empty() && out.status.code() == Some(126) {
            return Err("Authentication cancelled by user.".to_string());
        }
        if out.stdout.is_empty() && out.status.code() == Some(127) {
            let lower = stderr.to_ascii_lowercase();
            let missing_agent = lower.contains("no authentication agent")
                || lower.contains("cannot get controlling terminal");
            if !missing_agent {
                return Err(if stderr.is_empty() {
                    "Polkit authorization failed (check password or permissions).".to_string()
                } else {
                    format!("Polkit authorization failed: {stderr}")
                });
            }
        } else {
            return Ok(out);
        }
    }

    // Run UID-matched `pkttyagent` (rather than pkexec's SUID-0 internal agent, which
    // triggers `No session for cookie` under socket-activated polkit-agent-helper).
    let guard = PkttyAgentGuard::start(app, broker.clone())?;
    let out = tokio::process::Command::new(&pkexec)
        .arg("--disable-internal-agent")
        .arg(host_bin)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Failed to run pkexec {}: {e}", host_bin.display()))?;

    let cancelled = guard.was_cancelled();
    drop(guard);

    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.stdout.is_empty() && (cancelled || out.status.code() == Some(126)) {
        return Err("Authentication cancelled by user.".to_string());
    }
    if out.stdout.is_empty() && out.status.code() == Some(127) {
        return Err(if stderr.is_empty() {
            "Polkit authorization failed (incorrect password or account locked).".to_string()
        } else {
            format!("Polkit authorization failed: {stderr}")
        });
    }

    Ok(out)
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn read_device_smart(
    app: AppHandle,
    state: State<'_, GuiState>,
    device_or_uuid: String,
) -> Result<SmartHealth, String> {
    let broker = state.polkit_broker.clone();
    let dev_arg = device_or_uuid.clone();
    let outcome = run_with_polkit_guard(&app, &broker, move |proxy| {
        let target = dev_arg.clone();
        async move {
            proxy
                .call::<_, _, String>("ReadSmart", &(target, true))
                .await
        }
    })
    .await?;

    match outcome {
        HelperOutcome::Ok(json) => {
            serde_json::from_str(&json).map_err(|e| format!("Invalid SMART JSON: {e}"))
        }
        HelperOutcome::FallbackPkexec => {
            let smartctl =
                resolve_host_binary(&["/usr/bin/smartctl", "/usr/sbin/smartctl", "/sbin/smartctl"])
                    .ok_or_else(|| {
                        missing_optional_tool_msg(
                            "smartctl",
                            "install the `smartmontools` package to inspect SMART health",
                        )
                    })?;
            let dev_path = resolve_block_device_for_pkexec(&device_or_uuid)?;
            let dev_str = dev_path.to_string_lossy().into_owned();
            let out =
                run_pkexec_allowlisted(&app, &broker, &smartctl, &["-j", "-H", "-A", &dev_str])
                    .await?;
            let stdout = String::from_utf8_lossy(&out.stdout);
            if stdout.trim().is_empty() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    format!("smartctl returned no telemetry for `{dev_str}`")
                } else {
                    stderr
                });
            }
            parse_smartctl_json(&dev_str, &stdout).map_err(|e| e.to_string())
        }
    }
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn read_device_smart(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    device_or_uuid: String,
) -> Result<SmartHealth, String> {
    tokio::task::spawn_blocking(move || storage_core::smart::read_windows_smart(&device_or_uuid))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn device_action(
    app: AppHandle,
    state: State<'_, GuiState>,
    action: String,
    target: String,
    passphrase: Option<String>,
) -> Result<String, String> {
    let _udisks_polkit_guard = if use_external_polkit_agent() {
        None
    } else {
        PkttyAgentGuard::start(&app, state.polkit_broker.clone()).ok()
    };

    let conn = Connection::system()
        .await
        .map_err(|e| format!("System D-Bus error: {e}"))?;

    let manager = zbus::Proxy::new(
        &conn,
        "org.freedesktop.UDisks2",
        "/org/freedesktop/UDisks2/Manager",
        "org.freedesktop.UDisks2.Manager",
    )
    .await
    .map_err(format_dbus_error)?;

    let mut devspec: HashMap<&str, Value<'_>> = HashMap::new();
    let trimmed = target.trim();
    if trimmed.starts_with('/') {
        devspec.insert("path", Value::from(trimmed));
    } else if Path::new(&format!("/dev/{trimmed}")).exists() {
        devspec.insert("path", Value::from(format!("/dev/{trimmed}")));
    } else {
        devspec.insert("uuid", Value::from(trimmed));
    }

    let empty_opts: HashMap<&str, Value<'_>> = HashMap::new();
    let paths: Vec<OwnedObjectPath> = manager
        .call("ResolveDevice", &(devspec, empty_opts))
        .await
        .map_err(format_dbus_error)?;
    let obj_path = paths
        .into_iter()
        .next()
        .ok_or_else(|| format!("No UDisks2 device found for `{target}`"))?;

    let mut opts: HashMap<&str, Value<'_>> = HashMap::new();
    opts.insert("auth.no_user_interaction", Value::Bool(false));

    let read_mountpoints = || async {
        let Ok(fs_proxy) = zbus::Proxy::new(
            &conn,
            "org.freedesktop.UDisks2",
            obj_path.as_str(),
            "org.freedesktop.UDisks2.Filesystem",
        )
        .await
        else {
            return Vec::new();
        };
        let Ok(raw): std::result::Result<Vec<Vec<u8>>, _> =
            fs_proxy.get_property("MountPoints").await
        else {
            return Vec::new();
        };
        raw.into_iter()
            .filter_map(|mut b| {
                while b.last() == Some(&0) {
                    b.pop();
                }
                String::from_utf8(b).ok()
            })
            .collect::<Vec<_>>()
    };

    match action.as_str() {
        "mount" => {
            let fs = zbus::Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                obj_path.as_str(),
                "org.freedesktop.UDisks2.Filesystem",
            )
            .await
            .map_err(format_dbus_error)?;
            let mp: String = fs
                .call("Mount", &(opts,))
                .await
                .map_err(format_dbus_error)?;
            Ok(format!("Mounted at {mp}"))
        }
        "unmount" => {
            let mps = read_mountpoints().await;
            for mp in &mps {
                if is_system_protected_mount(mp) {
                    return Err(format!("Blocked unmounting protected system mount `{mp}`"));
                }
            }
            let fs = zbus::Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                obj_path.as_str(),
                "org.freedesktop.UDisks2.Filesystem",
            )
            .await
            .map_err(format_dbus_error)?;
            if let Err(e) = fs.call::<_, _, ()>("Unmount", &(opts,)).await {
                let mut msg = format_dbus_error(e);
                for mp in &mps {
                    let blockers = find_blocking_processes(Path::new(mp));
                    if !blockers.is_empty() {
                        let summary = blockers
                            .iter()
                            .take(4)
                            .map(|b| format!("{} ({})", b.comm, b.pid))
                            .collect::<Vec<_>>()
                            .join(", ");
                        msg = format!("{msg}; held by: {summary}");
                    }
                }
                return Err(msg);
            }
            Ok(format!("Unmounted {target}"))
        }
        "unlock" => {
            let pass = passphrase
                .ok_or_else(|| "Passphrase required to unlock LUKS device".to_string())?;
            let enc = zbus::Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                obj_path.as_str(),
                "org.freedesktop.UDisks2.Encrypted",
            )
            .await
            .map_err(format_dbus_error)?;
            let unlocked: OwnedObjectPath = enc
                .call("Unlock", &(pass, opts))
                .await
                .map_err(format_dbus_error)?;
            Ok(format!("Unlocked -> {unlocked}"))
        }
        "lock" => {
            let enc = zbus::Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                obj_path.as_str(),
                "org.freedesktop.UDisks2.Encrypted",
            )
            .await
            .map_err(format_dbus_error)?;
            enc.call::<_, _, ()>("Lock", &(opts,))
                .await
                .map_err(format_dbus_error)?;
            Ok(format!("Locked {target}"))
        }
        "eject" => {
            let mps = read_mountpoints().await;
            for mp in &mps {
                if is_system_protected_mount(mp) {
                    return Err(format!("Blocked ejecting protected system mount `{mp}`"));
                }
            }
            if !mps.is_empty() {
                let fs = zbus::Proxy::new(
                    &conn,
                    "org.freedesktop.UDisks2",
                    obj_path.as_str(),
                    "org.freedesktop.UDisks2.Filesystem",
                )
                .await
                .map_err(format_dbus_error)?;
                fs.call::<_, _, ()>("Unmount", &(opts.clone(),))
                    .await
                    .map_err(format_dbus_error)?;
            }
            let blk = zbus::Proxy::new(
                &conn,
                "org.freedesktop.UDisks2",
                obj_path.as_str(),
                "org.freedesktop.UDisks2.Block",
            )
            .await
            .map_err(format_dbus_error)?;
            let drive_path: OwnedObjectPath =
                blk.get_property("Drive").await.map_err(format_dbus_error)?;
            if drive_path.as_str() != "/" {
                let drive = zbus::Proxy::new(
                    &conn,
                    "org.freedesktop.UDisks2",
                    drive_path.as_str(),
                    "org.freedesktop.UDisks2.Drive",
                )
                .await
                .map_err(format_dbus_error)?;
                let ejectable: bool = drive.get_property("Ejectable").await.unwrap_or(false);
                if ejectable {
                    let _ = drive.call::<_, _, ()>("Eject", &(opts.clone(),)).await;
                }
                drive
                    .call::<_, _, ()>("PowerOff", &(opts,))
                    .await
                    .map_err(format_dbus_error)?;
            }
            Ok(format!("Safely ejected {target}"))
        }
        other => Err(format!("Unsupported device action `{other}`")),
    }
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn device_action(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    action: String,
    target: String,
    _passphrase: Option<String>,
) -> Result<String, String> {
    match action.as_str() {
        "eject" => tokio::task::spawn_blocking(move || {
            storage_core::windows::windows_eject_volume(&target)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string()),
        other => Err(format!(
            "Device action `{other}` is managed by Windows Disk Management / BitLocker."
        )),
    }
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn get_btrfs_status(mount: Option<String>) -> Result<BtrfsStatus, String> {
    let (mounts, _) = tokio::task::spawn_blocking(|| {
        let t = ThresholdConfig::default();
        collect_real_mounts(&t)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let btrfs_mounts: Vec<MountStatus> = mounts
        .into_iter()
        .filter(|m| m.capabilities.supports_subvolumes)
        .collect();

    if btrfs_mounts.is_empty() {
        return Ok(BtrfsStatus {
            supported: false,
            btrfs_mounts: Vec::new(),
            selected_mount: None,
            summary: None,
            snapshots: Vec::new(),
            active_jobs: Vec::new(),
            note: Some(
                "No mounted Btrfs filesystems detected on this system. Mounted volumes use ext4/vfat."
                    .to_string(),
            ),
        });
    }

    let selected_mount = mount
        .filter(|m| btrfs_mounts.iter().any(|bm| &bm.mount_point == m))
        .unwrap_or_else(|| btrfs_mounts[0].mount_point.clone());

    let proxy = match connect_helper_optional().await {
        Ok(Some(p)) => p,
        Ok(None) | Err(_) => {
            return Ok(BtrfsStatus {
                supported: true,
                btrfs_mounts,
                selected_mount: Some(selected_mount),
                summary: None,
                snapshots: Vec::new(),
                active_jobs: Vec::new(),
                note: Some(btrfs_fallback_note()),
            });
        }
    };

    let summary = match classify_helper_call(
        proxy
            .call::<_, _, String>("InspectBtrfs", &(selected_mount.clone(), true, true))
            .await,
    ) {
        Ok(HelperOutcome::Ok(json)) => serde_json::from_str::<BtrfsSummary>(&json).ok(),
        Ok(HelperOutcome::FallbackPkexec) => {
            return Ok(BtrfsStatus {
                supported: true,
                btrfs_mounts,
                selected_mount: Some(selected_mount),
                summary: None,
                snapshots: Vec::new(),
                active_jobs: Vec::new(),
                note: Some(btrfs_fallback_note()),
            });
        }
        Err(e) => {
            return Ok(BtrfsStatus {
                supported: true,
                btrfs_mounts,
                selected_mount: Some(selected_mount),
                summary: None,
                snapshots: Vec::new(),
                active_jobs: Vec::new(),
                note: Some(e),
            });
        }
    };

    let snapshots = match proxy
        .call::<_, _, String>("ListSnapshots", &("", false))
        .await
    {
        Ok(json) => serde_json::from_str::<Vec<SnapperSnapshot>>(&json).unwrap_or_default(),
        Err(_) => Vec::new(),
    };

    let active_jobs = proxy
        .call::<_, _, Vec<String>>("ListActiveJobs", &())
        .await
        .unwrap_or_default();

    Ok(BtrfsStatus {
        supported: true,
        btrfs_mounts,
        selected_mount: Some(selected_mount),
        summary,
        snapshots,
        active_jobs,
        note: None,
    })
}

#[cfg(target_os = "linux")]
fn btrfs_fallback_note() -> String {
    if resolve_host_binary(&[
        "/usr/bin/btrfs",
        "/bin/btrfs",
        "/usr/sbin/btrfs",
        "/sbin/btrfs",
    ])
    .is_none()
    {
        return missing_optional_tool_msg(
            "btrfs",
            "install `btrfs-progs` for Btrfs telemetry and maintenance",
        );
    }
    if is_appimage_runtime() {
        "Portable AppImage mode: `org.storagemgr.Helper1` is not installed on system D-Bus, so read-only Btrfs subvolume telemetry is unavailable. Scrub/balance and snapshot actions still prompt via `pkexec`, or install `foldblock-cli` for full D-Bus support."
            .to_string()
    } else {
        "Privileged helper `org.storagemgr.Helper1` is not installed on system D-Bus; maintenance actions fall back to `pkexec`."
            .to_string()
    }
}

#[cfg(target_os = "linux")]
fn verify_active_btrfs_mount(mount: &str) -> Result<String, String> {
    validate_no_forbidden_chars(mount, "mount")?;
    let canon =
        std::fs::canonicalize(mount).map_err(|e| format!("Invalid mount point `{mount}`: {e}"))?;
    let canon_str = canon.to_string_lossy().into_owned();
    let (mounts, _) =
        collect_real_mounts(&ThresholdConfig::default()).map_err(|e| e.to_string())?;
    if !mounts
        .iter()
        .any(|m| m.mount_point == canon_str && m.capabilities.supports_subvolumes)
    {
        return Err(format!("`{canon_str}` is not an active Btrfs mount point"));
    }
    Ok(canon_str)
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn btrfs_action(
    app: AppHandle,
    state: State<'_, GuiState>,
    action: String,
    mount: String,
    dusage: Option<u8>,
    description: Option<String>,
    snap_id: Option<u64>,
) -> Result<String, String> {
    if !matches!(
        action.as_str(),
        "scrub_start"
            | "balance_start"
            | "scrub_cancel"
            | "balance_cancel"
            | "snap_create"
            | "snap_delete"
    ) {
        return Err(format!("Unknown Btrfs action `{action}`"));
    }

    let broker = state.polkit_broker.clone();
    let act_c = action.clone();
    let mount_c = mount.clone();
    let desc_c = description.clone();

    let outcome = run_with_polkit_guard(&app, &broker, move |proxy| {
        let act = act_c.clone();
        let mnt = mount_c.clone();
        let desc = desc_c.clone();
        async move {
            match act.as_str() {
                "scrub_start" => proxy
                    .call::<_, _, OwnedObjectPath>("StartBtrfsJob", &("scrub", mnt, 0u8, true))
                    .await
                    .map(|job| format!("Started scrub job: {job}")),
                "balance_start" => proxy
                    .call::<_, _, OwnedObjectPath>(
                        "StartBtrfsJob",
                        &("balance", mnt, dusage.unwrap_or(50), true),
                    )
                    .await
                    .map(|job| format!("Started balance job: {job}")),
                "scrub_cancel" => proxy.call("CancelBtrfsOp", &("scrub", mnt, true)).await,
                "balance_cancel" => proxy.call("CancelBtrfsOp", &("balance", mnt, true)).await,
                "snap_create" => {
                    proxy
                        .call(
                            "CreateSnapshot",
                            &(
                                "root",
                                desc.unwrap_or_else(|| "Foldblock manual snapshot".to_string()),
                                true,
                            ),
                        )
                        .await
                }
                "snap_delete" => {
                    let id = snap_id.unwrap_or(0);
                    proxy
                        .call("DeleteSnapshot", &("root", id, false, true))
                        .await
                }
                _ => unreachable!(),
            }
        }
    })
    .await?;

    if let HelperOutcome::Ok(msg) = outcome {
        return Ok(msg);
    }

    match action.as_str() {
        "scrub_start" | "scrub_cancel" | "balance_start" | "balance_cancel" => {
            let btrfs_bin = resolve_host_binary(&[
                "/usr/bin/btrfs",
                "/bin/btrfs",
                "/usr/sbin/btrfs",
                "/sbin/btrfs",
            ])
            .ok_or_else(|| missing_optional_tool_msg("btrfs", "install `btrfs-progs`"))?;
            let canon_mount =
                tokio::task::spawn_blocking(move || verify_active_btrfs_mount(&mount))
                    .await
                    .map_err(|e| e.to_string())??;
            let dusage_flag = format!("-dusage={}", dusage.unwrap_or(50).min(100));
            let args: Vec<&str> = match action.as_str() {
                "scrub_start" => vec!["scrub", "start", "-B", &canon_mount],
                "scrub_cancel" => vec!["scrub", "cancel", &canon_mount],
                "balance_start" => vec!["balance", "start", &dusage_flag, &canon_mount],
                _ => vec!["balance", "cancel", &canon_mount],
            };
            let out = run_pkexec_allowlisted(&app, &broker, &btrfs_bin, &args).await?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    format!("btrfs {action} failed on `{canon_mount}`")
                } else {
                    stderr
                });
            }
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            Ok(if stdout.is_empty() {
                format!("Completed btrfs {action} on {canon_mount}")
            } else {
                stdout
            })
        }
        "snap_create" | "snap_delete" => {
            let snapper_bin = resolve_host_binary(&["/usr/bin/snapper"])
                .ok_or_else(|| missing_optional_tool_msg("snapper", "install `snapper`"))?;
            let desc = description
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Foldblock manual snapshot")
                .to_string();
            if desc.len() > 256 || desc.chars().any(|c| c == '\0' || c.is_control()) {
                return Err("Invalid snapshot description".to_string());
            }
            let out = if action == "snap_create" {
                run_pkexec_allowlisted(
                    &app,
                    &broker,
                    &snapper_bin,
                    &[
                        "-c",
                        "root",
                        "create",
                        "--print-number",
                        "--description",
                        &desc,
                    ],
                )
                .await?
            } else {
                let id = snap_id.ok_or_else(|| "Missing snapshot id".to_string())?;
                if id == 0 {
                    return Err("Guardrail blocked deleting snapshot 0".to_string());
                }
                let id_str = id.to_string();
                run_pkexec_allowlisted(
                    &app,
                    &broker,
                    &snapper_bin,
                    &["-c", "root", "delete", &id_str],
                )
                .await?
            };
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if stderr.is_empty() {
                    format!("snapper {action} failed")
                } else {
                    stderr
                });
            }
            Ok(format!("Completed {action} via pkexec"))
        }
        other => Err(format!("Unknown Btrfs action `{other}`")),
    }
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn get_btrfs_status(_mount: Option<String>) -> Result<BtrfsStatus, String> {
    Ok(BtrfsStatus {
        supported: false,
        btrfs_mounts: Vec::new(),
        selected_mount: None,
        summary: None,
        snapshots: Vec::new(),
        active_jobs: Vec::new(),
        note: Some("Btrfs subvolume management is only available on Linux.".to_string()),
    })
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn btrfs_action(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    _action: String,
    _mount: String,
    _dusage: Option<u8>,
    _description: Option<String>,
    _snap_id: Option<u64>,
) -> Result<String, String> {
    Err("Btrfs actions are only supported on Linux.".to_string())
}

#[tauri::command]
pub async fn scan_cleanup(state: State<'_, GuiState>) -> Result<ActionPlan, String> {
    let targets = default_cleanup_targets();

    #[cfg(target_os = "linux")]
    let plan = {
        let target_strs: Vec<String> = targets.iter().map(|t| t.as_str().to_string()).collect();
        if let Some(UserDaemonResponse::CleanupPlan { plan }) = try_user_daemon(
            &UserDaemonRequest::ScanCleanup {
                targets: target_strs,
                keep_versions: 3,
            },
            Duration::from_secs(5),
        )
        .await
        {
            plan
        } else {
            tokio::task::spawn_blocking(move || {
                let env = CleanupScanEnv::from_process_env();
                scan_cleanup_plan(&targets, 3, &env)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?
        }
    };

    #[cfg(not(target_os = "linux"))]
    let plan = tokio::task::spawn_blocking(move || {
        let env = CleanupScanEnv::from_process_env();
        scan_cleanup_plan(&targets, 3, &env)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    state
        .cleanup_plans
        .lock()
        .await
        .insert(plan.plan_digest.clone(), plan.clone());
    Ok(plan)
}

#[tauri::command]
pub async fn execute_cleanup(
    app: AppHandle,
    state: State<'_, GuiState>,
    plan_digest: String,
    selected_ids: Vec<String>,
) -> Result<CleanupExecutionResult, String> {
    let stored_plan = state
        .cleanup_plans
        .lock()
        .await
        .get(&plan_digest)
        .cloned()
        .ok_or_else(|| "Cleanup plan expired or not found; rescan first.".to_string())?;

    let selected_items: Vec<_> = stored_plan
        .items
        .into_iter()
        .filter(|item| {
            let key = format!("{}:{}", item.target.as_str(), item.path);
            selected_ids.iter().any(|s| s == &item.path || s == &key)
        })
        .collect();

    if selected_items.is_empty() {
        return Err("No cleanup items selected.".to_string());
    }

    let exec_plan = build_action_plan(
        selected_items,
        stored_plan.keep_versions,
        now_epoch_secs(),
        DEFAULT_PLAN_TTL_SECS,
    )
    .map_err(|e| e.to_string())?;

    verify_action_plan(&exec_plan, &exec_plan.plan_digest, now_epoch_secs())
        .map_err(|e| e.to_string())?;

    let _ = app.emit(
        "cleanup-progress",
        CleanupProgressEvent {
            percent: 10,
            message: "Starting cleanup execution...".to_string(),
            current_item: None,
        },
    );

    let mut executed_items = 0usize;
    let mut reclaimed_bytes_estimated = 0u64;
    let mut messages = Vec::new();

    let needs_root = exec_plan.items.iter().any(|i| i.requires_root);
    if needs_root {
        #[cfg(not(target_os = "linux"))]
        {
            return Err(
                "Elevated Linux helper cleanup targets are not supported on this platform."
                    .to_string(),
            );
        }
        #[cfg(target_os = "linux")]
        {
            let _ = app.emit(
                "cleanup-progress",
                CleanupProgressEvent {
                    percent: 25,
                    message: "Authorizing privileged cleanup targets...".to_string(),
                    current_item: Some("storaged-helper".to_string()),
                },
            );
            let broker = state.polkit_broker.clone();
            let plan_json = serde_json::to_string(&exec_plan).map_err(|e| e.to_string())?;
            let digest = exec_plan.plan_digest.clone();
            let outcome = run_with_polkit_guard(&app, &broker, move |proxy| {
                let pj = plan_json.clone();
                let dg = digest.clone();
                async move {
                    proxy
                        .call::<_, _, String>("ExecutePlan", &(pj, dg, true))
                        .await
                }
            })
            .await?;

            match outcome {
                HelperOutcome::Ok(res_json) => {
                    let root_res: CleanupExecutionResult =
                        serde_json::from_str(&res_json).map_err(|e| e.to_string())?;
                    executed_items += root_res.executed_items;
                    reclaimed_bytes_estimated = reclaimed_bytes_estimated
                        .saturating_add(root_res.reclaimed_bytes_estimated);
                    messages.extend(root_res.messages);
                }
                HelperOutcome::FallbackPkexec => {
                    for item in exec_plan.items.iter().filter(|i| i.requires_root) {
                        match item.target {
                            CleanupTargetKind::Pacman => {
                                let paccache = resolve_host_binary(&["/usr/bin/paccache"])
                                    .ok_or_else(|| {
                                        missing_optional_tool_msg(
                                            "paccache",
                                            "install `pacman-contrib`",
                                        )
                                    })?;
                                let keep = item
                                    .keep_versions
                                    .unwrap_or(exec_plan.keep_versions)
                                    .min(50);
                                let arg = format!("-rk{keep}");
                                let out = run_pkexec_allowlisted(&app, &broker, &paccache, &[&arg])
                                    .await?;
                                if !out.status.success() {
                                    let stderr =
                                        String::from_utf8_lossy(&out.stderr).trim().to_string();
                                    return Err(if stderr.is_empty() {
                                        format!("paccache {arg} failed")
                                    } else {
                                        stderr
                                    });
                                }
                                executed_items += 1;
                                reclaimed_bytes_estimated = reclaimed_bytes_estimated
                                    .saturating_add(item.reclaimable_bytes);
                                messages.push(format!("paccache {arg} (pkexec): ok"));
                            }
                            CleanupTargetKind::Journal => {
                                let journalctl = resolve_host_binary(&[
                                    "/usr/bin/journalctl",
                                    "/bin/journalctl",
                                ])
                                .ok_or_else(|| {
                                    missing_optional_tool_msg("journalctl", "systemd not found")
                                })?;
                                let out = run_pkexec_allowlisted(
                                    &app,
                                    &broker,
                                    &journalctl,
                                    &["--vacuum-size=64M"],
                                )
                                .await?;
                                if !out.status.success() {
                                    let stderr =
                                        String::from_utf8_lossy(&out.stderr).trim().to_string();
                                    return Err(if stderr.is_empty() {
                                        "journalctl vacuum failed".to_string()
                                    } else {
                                        stderr
                                    });
                                }
                                executed_items += 1;
                                reclaimed_bytes_estimated = reclaimed_bytes_estimated
                                    .saturating_add(item.reclaimable_bytes);
                                messages
                                    .push("journalctl --vacuum-size=64M (pkexec): ok".to_string());
                            }
                            CleanupTargetKind::Aur | CleanupTargetKind::Shaders => {}
                        }
                    }
                }
            }
        }
    }

    let user_items: Vec<_> = exec_plan
        .items
        .iter()
        .filter(|i| !i.requires_root)
        .cloned()
        .collect();
    let total_user = user_items.len().max(1);
    let env = CleanupScanEnv::from_process_env();
    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    let allowed_roots = allowed_user_cleanup_roots(&env);
    #[cfg(target_os = "windows")]
    let win_env = storage_core::windows_cleanup::WindowsCleanupEnv::from_process_env();

    for (idx, item) in user_items.iter().enumerate() {
        let pct = 40 + (((idx + 1) * 55) / total_user) as u8;
        let _ = app.emit(
            "cleanup-progress",
            CleanupProgressEvent {
                percent: pct.min(95),
                message: format!("Cleaning {}", item.path),
                current_item: Some(item.path.clone()),
            },
        );
        #[cfg(target_os = "android")]
        {
            let _ = &env;
            let item_clone = item.clone();
            let removed = tokio::task::spawn_blocking(move || {
                storage_core::platform::android::execute_android_cleanup_item(&item_clone)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            executed_items += 1;
            reclaimed_bytes_estimated = reclaimed_bytes_estimated.saturating_add(removed);
            messages.push(format!("{}: cleaned ({removed} bytes)", item.path));
        }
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
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            executed_items += 1;
            reclaimed_bytes_estimated = reclaimed_bytes_estimated.saturating_add(removed);
            if remaining > 0 {
                messages.push(format!(
                    "{}: cleaned {} ({} skipped/in-use)",
                    item.path,
                    storage_core::model::format_bytes_iec(removed),
                    storage_core::model::format_bytes_iec(remaining)
                ));
            } else {
                messages.push(format!(
                    "{}: cleaned {}",
                    item.path,
                    storage_core::model::format_bytes_iec(removed)
                ));
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "android")))]
        {
            let p = PathBuf::from(&item.path);
            let roots = allowed_roots.clone();
            let removed = tokio::task::spawn_blocking(move || {
                if p.exists() {
                    clear_directory_contents_checked(&p, &roots)
                } else {
                    Ok(0)
                }
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            executed_items += 1;
            reclaimed_bytes_estimated = reclaimed_bytes_estimated.saturating_add(removed);
            messages.push(format!("{}: cleaned ({removed} bytes)", item.path));
        }
    }

    let _ = app.emit(
        "cleanup-progress",
        CleanupProgressEvent {
            percent: 100,
            message: "Cleanup complete".to_string(),
            current_item: None,
        },
    );

    Ok(CleanupExecutionResult {
        plan_digest: exec_plan.plan_digest,
        executed_items,
        reclaimed_bytes_estimated,
        messages,
    })
}

#[cfg(target_os = "windows")]
fn scan_prefs_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("foldblock").join("scan_prefs.json"))
}

#[cfg(target_os = "windows")]
fn read_uac_prompt_dismissed() -> bool {
    let Some(path) = scan_prefs_path() else {
        return false;
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .and_then(|v| v.get("dismiss_mft_uac_prompt").and_then(|b| b.as_bool()))
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn write_uac_prompt_dismissed(dismissed: bool) -> Result<(), String> {
    let path = scan_prefs_path().ok_or_else(|| "APPDATA is not set".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::json!({ "dismiss_mft_uac_prompt": dismissed });
    std::fs::write(
        path,
        serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_analyze_elevation_status(
    path: String,
) -> Result<AnalyzeElevationStatusDto, String> {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(move || {
            let st =
                storage_core::analyzer::windows_scan::check_elevation_for_path(Path::new(&path));
            AnalyzeElevationStatusDto {
                is_elevated: st.is_elevated,
                is_ntfs_volume_root: st.is_ntfs_volume_root,
                can_use_mft: st.can_use_mft,
                drive_letter: st.drive_letter,
                fs_type: st.fs_type,
                prompt_dismissed: read_uac_prompt_dismissed(),
            }
        })
        .await
        .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Ok(AnalyzeElevationStatusDto {
            is_elevated: false,
            is_ntfs_volume_root: false,
            can_use_mft: false,
            drive_letter: None,
            fs_type: None,
            prompt_dismissed: true,
        })
    }
}

#[tauri::command]
pub async fn set_uac_prompt_dismissed(dismissed: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        tokio::task::spawn_blocking(move || write_uac_prompt_dismissed(dismissed))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dismissed;
        Ok(())
    }
}

#[tauri::command]
pub async fn relaunch_elevated_for_scan(app: AppHandle, path: String) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        let launched = tokio::task::spawn_blocking(move || {
            let Ok(exe) = std::env::current_exe() else {
                return false;
            };
            let exe_s = storage_core::windows::strip_windows_verbatim_prefix(&exe)
                .to_string_lossy()
                .into_owned();
            let clean_path = storage_core::windows::strip_windows_verbatim_prefix(Path::new(&path))
                .to_string_lossy()
                .into_owned();
            let params = format!("--scan \"{}\"", clean_path.trim_end_matches('\\'));
            let verb_w = storage_core::windows::to_wide_null("runas");
            let file_w = storage_core::windows::to_wide_null(&exe_s);
            let params_w = storage_core::windows::to_wide_null(&params);
            let mut sei: windows_sys::Win32::UI::Shell::SHELLEXECUTEINFOW =
                unsafe { std::mem::zeroed() };
            sei.cbSize =
                std::mem::size_of::<windows_sys::Win32::UI::Shell::SHELLEXECUTEINFOW>() as u32;
            sei.lpVerb = verb_w.as_ptr();
            sei.lpFile = file_w.as_ptr();
            sei.lpParameters = params_w.as_ptr();
            sei.nShow = 1; // SW_SHOWNORMAL
            let ok = unsafe { windows_sys::Win32::UI::Shell::ShellExecuteExW(&mut sei) };
            ok != 0
        })
        .await
        .map_err(|e| e.to_string())?;

        if launched {
            app.exit(0);
        }
        Ok(launched)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, path);
        Ok(false)
    }
}

#[tauri::command]
pub fn get_initial_scan_path() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let mut i = 1usize;
    while i + 1 < args.len() {
        if args[i] == "--scan" {
            let p = args[i + 1].clone();
            #[cfg(target_os = "windows")]
            let p =
                if p.len() == 2 && p.as_bytes()[0].is_ascii_alphabetic() && p.as_bytes()[1] == b':'
                {
                    format!("{p}\\")
                } else {
                    p
                };
            return Some(p);
        }
        i += 1;
    }
    None
}

#[tauri::command]
pub async fn cancel_analyze(state: State<'_, GuiState>) -> Result<bool, String> {
    let guard = state.active_scan.lock().await;
    if let Some(counters) = guard.as_ref() {
        counters.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn start_analyze(
    app: AppHandle,
    state: State<'_, GuiState>,
    path: String,
    options: ScanOptionsDto,
) -> Result<ScanReport, String> {
    let force_refresh = options.force_refresh.unwrap_or(false);
    let scan_mode = options.scan_mode.unwrap_or_default();
    let canon = std::fs::canonicalize(&path)
        .map(|p| {
            #[cfg(target_os = "windows")]
            {
                storage_core::windows::strip_windows_verbatim_prefix(&p)
                    .to_string_lossy()
                    .into_owned()
            }
            #[cfg(not(target_os = "windows"))]
            {
                p.to_string_lossy().into_owned()
            }
        })
        .unwrap_or_else(|_| path.clone());
    let cache_key = format!(
        "{}:{}:{}",
        canon,
        options.one_file_system,
        options.excludes.join(",")
    );

    if !force_refresh {
        if let Some(cached) = state.analyze_cache.lock().await.get(&cache_key).cloned() {
            let total_entries = cached.tree.file_count.saturating_add(cached.tree.dir_count);
            let _ = app.emit(
                "analyze-progress",
                AnalyzeProgressEvent {
                    path: canon.clone(),
                    files_seen: cached.tree.file_count,
                    entries_seen: total_entries,
                    files_total: Some(total_entries),
                    bytes_seen: cached.total_scanned_bytes,
                    bytes_total: Some(cached.total_scanned_bytes),
                    percent: Some(100.0),
                    scan_backend: cached.scan_backend.clone(),
                    elapsed_ms: cached.elapsed_ms,
                },
            );
            return Ok(cached);
        }
    }

    let counters = Arc::new(ScanProgressCounters::default());
    {
        let mut active = state.active_scan.lock().await;
        if let Some(prev) = active.as_ref() {
            prev.cancel();
        }
        *active = Some(counters.clone());
    }
    {
        let cache = state.analyze_cache.lock().await;
        if let Some(prev) = cache.get(&cache_key) {
            let prev_entries = prev.tree.file_count.saturating_add(prev.tree.dir_count);
            if prev_entries > 0 {
                counters
                    .estimated_entries
                    .store(prev_entries, Ordering::Relaxed);
            }
            if prev.total_scanned_bytes > 0 {
                counters
                    .estimated_bytes
                    .store(prev.total_scanned_bytes, Ordering::Relaxed);
            }
        }
    }

    let counters_poll = counters.clone();
    let app_poll = app.clone();
    let path_poll = canon.clone();
    let scan_started = std::time::Instant::now();

    let (done_tx, mut done_rx) = tokio::sync::oneshot::channel::<()>();
    let poll_handle = tokio::spawn(async move {
        // Throttled 150ms progress emission (keeps IPC & React overhead minimal).
        let mut interval = tokio::time::interval(Duration::from_millis(150));
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let files_seen = counters_poll.files_seen.load(Ordering::Relaxed);
                    let entries_seen = counters_poll.entries_seen.load(Ordering::Relaxed);
                    let bytes_seen = counters_poll.bytes_seen.load(Ordering::Relaxed);
                    let est_entries = counters_poll.estimated_entries.load(Ordering::Relaxed);
                    let est_bytes = counters_poll.estimated_bytes.load(Ordering::Relaxed);

                    let percent = if est_entries > 0 {
                        Some(((entries_seen as f64 / est_entries as f64) * 100.0).clamp(0.0, 99.0))
                    } else if est_bytes > 0 {
                        Some(((bytes_seen as f64 / est_bytes as f64) * 100.0).clamp(0.0, 99.0))
                    } else {
                        None
                    };

                    let _ = app_poll.emit("analyze-progress", AnalyzeProgressEvent {
                        path: path_poll.clone(),
                        files_seen,
                        entries_seen,
                        files_total: (est_entries > 0).then_some(est_entries),
                        bytes_seen,
                        bytes_total: (est_bytes > 0).then_some(est_bytes),
                        percent,
                        scan_backend: counters_poll.backend_hint().unwrap_or("walker").to_string(),
                        elapsed_ms: scan_started.elapsed().as_millis() as u64,
                    });
                }
                _ = &mut done_rx => break,
            }
        }
    });

    let scan_opts = ScanOptions {
        root: PathBuf::from(&canon),
        one_file_system: options.one_file_system,
        apparent_size: options.apparent_size,
        excludes: options.excludes,
        follow_symlinks: false,
    };

    let counters_scan = counters.clone();
    let report_res = tokio::task::spawn_blocking(move || {
        scan_path_with_mode(&scan_opts, scan_mode, Some(&counters_scan))
    })
    .await
    .map_err(|e| e.to_string())?;

    let _ = done_tx.send(());
    let _ = poll_handle.await;
    {
        let mut active = state.active_scan.lock().await;
        if active.as_ref().is_some_and(|c| Arc::ptr_eq(c, &counters)) {
            *active = None;
        }
    }

    let report = report_res.map_err(|e| e.to_string())?;
    let total_entries = report.tree.file_count.saturating_add(report.tree.dir_count);
    let _ = app.emit(
        "analyze-progress",
        AnalyzeProgressEvent {
            path: report.root.clone(),
            files_seen: report.tree.file_count,
            entries_seen: total_entries,
            files_total: Some(total_entries),
            bytes_seen: report.total_scanned_bytes,
            bytes_total: Some(report.total_scanned_bytes),
            percent: Some(100.0),
            scan_backend: report.scan_backend.clone(),
            elapsed_ms: report.elapsed_ms,
        },
    );

    #[cfg(not(target_os = "android"))]
    {
        let root_key = report.root.clone();
        let tree_snapshot = report.tree.clone();
        let recent = tokio::task::spawn_blocking(move || {
            storage_core::analyzer::recent::collect_desktop_recent_files(
                &tree_snapshot,
                storage_core::analyzer::recent::MAX_DESKTOP_RECENT_FILES,
            )
        })
        .await
        .unwrap_or_default();
        state.desktop_recent.lock().await.insert(root_key, recent);
    }

    #[cfg(target_os = "android")]
    {
        let cancelled = report
            .fallback_reason
            .as_deref()
            .is_some_and(|r| r.to_ascii_lowercase().contains("cancelled"));
        if !cancelled {
            use tauri::Manager;
            if let Ok(dir) = app.path().app_data_dir() {
                let snap_path = dir.join("scan_snapshot.bin");
                let report_clone = report.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    storage_core::analyzer::android_snapshot::save_scan_snapshot(
                        &snap_path,
                        &report_clone,
                    )
                })
                .await;
            }
        }
    }

    state
        .analyze_cache
        .lock()
        .await
        .insert(cache_key, report.clone());
    Ok(report)
}

#[tauri::command]
pub async fn trash_analyzer_path(path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        #[cfg(target_os = "android")]
        {
            let _ = path;
            Err("Android shared storage does not expose a universal Trash bin; use Delete with confirmation.".to_string())
        }
        #[cfg(not(target_os = "android"))]
        {
            let raw_canon = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
            #[cfg(target_os = "windows")]
            let canonical = storage_core::windows::strip_windows_verbatim_prefix(&raw_canon);
            #[cfg(not(target_os = "windows"))]
            let canonical = raw_canon;
            if is_protected_analyzer_path(&canonical) {
                return Err(format!(
                    "Guardrail blocked deleting protected system path `{}`",
                    canonical.display()
                ));
            }
            trash::delete(&canonical).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn delete_analyzer_path(path: String) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || {
        let mut extra_protected = Vec::new();
        #[cfg(target_os = "linux")]
        if let Some(home) = std::env::var_os("HOME") {
            let h = PathBuf::from(&home);
            extra_protected.push(h.join(".local/share"));
            extra_protected.push(h.join(".local"));
            extra_protected.push(h);
        }
        #[cfg(target_os = "android")]
        {
            extra_protected.push(PathBuf::from("/storage/emulated/0"));
            extra_protected.push(PathBuf::from("/storage/emulated/0/Android"));
            extra_protected.push(PathBuf::from("/sdcard"));
            extra_protected.push(PathBuf::from("/sdcard/Android"));
        }
        #[cfg(target_os = "windows")]
        {
            for var in [
                "USERPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
                "ProgramData",
                "SystemRoot",
                "ProgramFiles",
                "ProgramFiles(x86)",
            ] {
                if let Some(val) = std::env::var_os(var) {
                    extra_protected.push(PathBuf::from(val));
                }
            }
        }
        delete_analyzer_path_checked(Path::new(&path), &extra_protected).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_apps(scope: String) -> Result<Vec<InstalledApp>, String> {
    let apps = tokio::task::spawn_blocking(|| {
        let env = AppDiscoveryEnv::from_process_env();
        discover_installed_apps(&env)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let filtered = match scope.as_str() {
        "all" => apps,
        "explicit" => apps.into_iter().filter(|a| a.is_explicit).collect(),
        "system" => apps
            .into_iter()
            .filter(|a| a.source == AppSourceKind::PacmanRepo)
            .collect(),
        "aur" => apps
            .into_iter()
            .filter(|a| a.source == AppSourceKind::AurForeign)
            .collect(),
        "local" => apps
            .into_iter()
            .filter(|a| a.source == AppSourceKind::LocalDesktop)
            .collect(),
        _ => apps.into_iter().filter(|a| a.is_gui_app).collect(),
    };

    Ok(filtered)
}

#[tauri::command]
pub async fn app_action(
    app_handle: AppHandle,
    state: State<'_, GuiState>,
    action: String,
    pkg: String,
) -> Result<String, String> {
    let apps = tokio::task::spawn_blocking(|| {
        let env = AppDiscoveryEnv::from_process_env();
        discover_installed_apps(&env)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let app = apps
        .into_iter()
        .find(|a| {
            a.id == pkg
                || a.package_name.as_deref() == Some(pkg.as_str())
                || a.name.eq_ignore_ascii_case(&pkg)
        })
        .ok_or_else(|| format!("Application `{pkg}` not found"))?;

    match action.as_str() {
        "clean_cache" => {
            let paths = app.cache_paths.clone();
            let (cnt, freed) = tokio::task::spawn_blocking(move || {
                let env = AppDiscoveryEnv::from_process_env();
                clear_app_paths_checked(&paths, &env)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            Ok(format!(
                "Cleared {cnt} cache directory(s), freed {freed} bytes"
            ))
        }
        "clean_storage" => {
            let mut paths = app.cache_paths.clone();
            paths.extend(app.storage_paths.clone());
            let (cnt, freed) = tokio::task::spawn_blocking(move || {
                let env = AppDiscoveryEnv::from_process_env();
                clear_app_paths_checked(&paths, &env)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            Ok(format!(
                "Cleared {cnt} storage/cache path(s), freed {freed} bytes"
            ))
        }
        "uninstall" => {
            if app.is_protected {
                return Err(format!(
                    "Guardrail blocked uninstalling protected system package `{}`",
                    app.package_name.as_deref().unwrap_or(&app.name)
                ));
            }
            let mut msgs = Vec::new();
            #[cfg(target_os = "android")]
            {
                let _ = (&app_handle, &state);
            }
            #[cfg(target_os = "windows")]
            {
                let _ = (&app_handle, &state);
                let app_c = app.clone();
                let msg = tokio::task::spawn_blocking(move || {
                    storage_core::windows::windows_uninstall_app(&app_c)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
                msgs.push(msg);
            }
            #[cfg(target_os = "linux")]
            match app.source {
                AppSourceKind::PacmanRepo | AppSourceKind::AurForeign => {
                    if let Some(ref pkg_name) = app.package_name {
                        validate_pacman_package_name(pkg_name).map_err(|e| e.to_string())?;
                        let broker = state.polkit_broker.clone();
                        let pkg_c = pkg_name.clone();
                        let outcome = run_with_polkit_guard(&app_handle, &broker, move |proxy| {
                            let target = pkg_c.clone();
                            async move {
                                proxy
                                    .call::<_, _, String>("RemovePackage", &(target, true))
                                    .await
                            }
                        })
                        .await?;

                        let msg = match outcome {
                            HelperOutcome::Ok(m) => m,
                            HelperOutcome::FallbackPkexec => {
                                let pacman_bin = resolve_host_binary(&["/usr/bin/pacman"])
                                    .ok_or_else(|| {
                                        missing_optional_tool_msg(
                                            "pacman",
                                            "system package manager unavailable",
                                        )
                                    })?;
                                let out = run_pkexec_allowlisted(
                                    &app_handle,
                                    &broker,
                                    &pacman_bin,
                                    &["-Rns", "--noconfirm", "--", pkg_name],
                                )
                                .await?;
                                if out.status.success() {
                                    format!("Removed package `{pkg_name}` via pacman -Rns")
                                } else {
                                    let stderr =
                                        String::from_utf8_lossy(&out.stderr).trim().to_string();
                                    return Err(if stderr.is_empty() {
                                        format!("pacman -Rns failed for `{pkg_name}`")
                                    } else {
                                        stderr
                                    });
                                }
                            }
                        };
                        msgs.push(msg);
                    }
                }
                AppSourceKind::Flatpak => {
                    if let Some(ref app_id) = app.package_name {
                        validate_flatpak_app_id(app_id).map_err(|e| e.to_string())?;
                        let out = tokio::process::Command::new("/usr/bin/flatpak")
                            .args(["uninstall", "-y", "--delete-data", app_id])
                            .output()
                            .await
                            .map_err(|e| e.to_string())?;
                        if !out.status.success() {
                            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                        }
                        msgs.push(format!("Uninstalled Flatpak `{app_id}`"));
                    }
                }
                AppSourceKind::LocalDesktop => {
                    let local_paths = app.local_artifact_paths.clone();
                    let (cnt, _) = tokio::task::spawn_blocking(move || {
                        let env = AppDiscoveryEnv::from_process_env();
                        clear_app_paths_checked(&local_paths, &env)
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                    msgs.push(format!("Removed {cnt} local artifact(s)"));
                }
            }

            let mut user_paths = app.cache_paths.clone();
            user_paths.extend(app.storage_paths.clone());
            if !user_paths.is_empty() {
                let (cnt, freed) = tokio::task::spawn_blocking(move || {
                    let env = AppDiscoveryEnv::from_process_env();
                    clear_app_paths_checked(&user_paths, &env)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
                msgs.push(format!("Removed {cnt} user path(s) ({freed} bytes)"));
            }
            Ok(msgs.join("; "))
        }
        other => Err(format!("Unknown app action `{other}`")),
    }
}

#[cfg(any(target_os = "linux", test))]
fn normalize_hex_color(raw: &str) -> Option<String> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_uppercase()))
    } else {
        None
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_abgr_dword_to_hex(abgr: u32) -> Option<String> {
    if (abgr & 0x00ff_ffff) == 0 {
        return None;
    }
    let r = (abgr & 0xff) as u8;
    let g = ((abgr >> 8) & 0xff) as u8;
    let b = ((abgr >> 16) & 0xff) as u8;
    Some(format!("#{r:02X}{g:02X}{b:02X}"))
}

#[derive(Debug, Clone, Serialize)]
pub struct ThemeSeedInfo {
    pub hex: String,
    pub source: String,
}

#[cfg(target_os = "linux")]
fn detect_system_theme_seed() -> Option<ThemeSeedInfo> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;

    let caelestia_scheme = home.join(".local/state/caelestia/scheme.json");
    if let Ok(raw) = std::fs::read_to_string(&caelestia_scheme) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(hex) = val
                .pointer("/colours/primary_paletteKeyColor")
                .or_else(|| val.pointer("/colours/primary"))
                .and_then(|v| v.as_str())
                .and_then(normalize_hex_color)
            {
                return Some(ThemeSeedInfo {
                    hex,
                    source: "caelestia".to_string(),
                });
            }
        }
    }

    let wal_colors = home.join(".cache/wal/colors.json");
    if let Ok(raw) = std::fs::read_to_string(&wal_colors) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(hex) = val
                .pointer("/colors/color4")
                .or_else(|| val.pointer("/special/accent"))
                .and_then(|v| v.as_str())
                .and_then(normalize_hex_color)
            {
                return Some(ThemeSeedInfo {
                    hex,
                    source: "pywal".to_string(),
                });
            }
        }
    }

    let matugen_colors = home.join(".config/matugen/colors.json");
    if let Ok(raw) = std::fs::read_to_string(&matugen_colors) {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(hex) = val
                .pointer("/colors/dark/primary")
                .or_else(|| val.pointer("/primary"))
                .and_then(|v| v.as_str())
                .and_then(normalize_hex_color)
            {
                return Some(ThemeSeedInfo {
                    hex,
                    source: "matugen".to_string(),
                });
            }
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};

    let sub_w = storage_core::windows::to_wide_null(subkey);
    let val_w = storage_core::windows::to_wide_null(value_name);
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut size,
        )
    };
    (status == 0).then_some(data)
}

#[cfg(target_os = "windows")]
fn detect_system_theme_seed() -> Option<ThemeSeedInfo> {
    let candidates = [
        (r"Software\Microsoft\Windows\DWM", "AccentColor"),
        (
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent",
            "AccentColorMenu",
        ),
    ];
    for (subkey, val_name) in candidates {
        if let Some(abgr) = read_hkcu_dword(subkey, val_name) {
            if let Some(hex) = windows_abgr_dword_to_hex(abgr) {
                return Some(ThemeSeedInfo {
                    hex,
                    source: "Windows Accent".to_string(),
                });
            }
        }
    }
    None
}

#[tauri::command]
pub fn read_system_theme_seed() -> Option<String> {
    detect_system_theme_seed().map(|s| s.hex)
}

#[tauri::command]
pub fn read_system_theme_info() -> Option<ThemeSeedInfo> {
    detect_system_theme_seed()
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn read_dot_hidden(dir: String) -> Result<Vec<String>, String> {
    tokio::task::spawn_blocking(move || {
        let p = Path::new(&dir).join(".hidden");
        let Ok(raw) = std::fs::read_to_string(p) else {
            return Vec::new();
        };
        raw.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(ToString::to_string)
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(target_os = "windows")]
#[tauri::command]
pub async fn read_dot_hidden(dir: String) -> Result<Vec<String>, String> {
    use std::os::windows::fs::MetadataExt;
    tokio::task::spawn_blocking(move || {
        let mut hidden = Vec::new();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return hidden;
        };
        for ent in entries.flatten() {
            if let Ok(meta) = ent.metadata() {
                let attrs = meta.file_attributes();
                // FILE_ATTRIBUTE_HIDDEN (0x2) | FILE_ATTRIBUTE_SYSTEM (0x4)
                if (attrs & 0x06) != 0 {
                    hidden.push(ent.file_name().to_string_lossy().into_owned());
                }
            }
        }
        hidden
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_entry_metadata(path: String) -> Result<EntryMetadataDto, String> {
    tokio::task::spawn_blocking(move || read_entry_metadata(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn restore_trashed_paths(paths: Vec<String>) -> Result<usize, String> {
    tokio::task::spawn_blocking(move || {
        let targets: std::collections::HashSet<PathBuf> = paths.iter().map(PathBuf::from).collect();
        let all_items = trash::os_limited::list().map_err(|e| format!("Trash list error: {e}"))?;
        let mut selected_by_path: HashMap<PathBuf, trash::TrashItem> = HashMap::new();
        for item in all_items {
            let orig = item.original_path();
            if targets.contains(&orig) {
                selected_by_path
                    .entry(orig)
                    .and_modify(|existing| {
                        if item.time_deleted > existing.time_deleted {
                            *existing = item.clone();
                        }
                    })
                    .or_insert(item);
            }
        }
        let to_restore: Vec<trash::TrashItem> = selected_by_path.into_values().collect();
        let count = to_restore.len();
        if count == 0 {
            return Err("No matching items found in FreeDesktop Trash to undo".to_string());
        }
        trash::os_limited::restore_all(to_restore)
            .map_err(|e| format!("Failed to restore trashed item(s): {e}"))?;
        Ok(count)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub async fn restore_trashed_paths(_paths: Vec<String>) -> Result<usize, String> {
    Err(
        "Direct undo restore is only supported on Linux FreeDesktop Trash; restore items from the Windows Recycle Bin."
            .to_string(),
    )
}

#[tauri::command]
pub async fn list_open_with_apps(path: String) -> Result<OpenWithResponse, String> {
    tokio::task::spawn_blocking(move || list_open_with_apps_for_path(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_path_with_app(
    path: String,
    desktop_id: String,
    set_default: bool,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        open_path_with_desktop_app(Path::new(&path), &desktop_id, set_default)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn open_path_with_command(
    path: String,
    program: String,
    args: Vec<String>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        open_path_with_custom_command(Path::new(&path), &program, args)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn reveal_in_file_manager(path: String) -> Result<(), String> {
    reveal_path_in_file_manager(Path::new(&path)).await
}

#[tauri::command]
pub async fn open_terminal_here(path: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || open_terminal_at_path(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn copy_text(text: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || copy_text_wayland(&text))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_cached_update_status(
    app: AppHandle,
) -> Result<storage_core::update_check::UpdateCheckResult, String> {
    let android_cache: Option<PathBuf> = {
        #[cfg(target_os = "android")]
        {
            use tauri::Manager;
            app.path()
                .app_cache_dir()
                .ok()
                .map(|d| d.join("update_check.json"))
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = &app;
            None
        }
    };
    tokio::task::spawn_blocking(move || {
        let cur = storage_core::update_check::current_package_version();
        if storage_core::update_check::is_update_check_disabled() {
            return storage_core::update_check::disabled_result(cur);
        }
        let cached = if let Some(ref p) = android_cache {
            storage_core::update_check::read_cached_update_check_from(p, cur)
        } else {
            storage_core::update_check::read_cached_update_check()
        };
        cached.unwrap_or_else(|| storage_core::update_check::UpdateCheckResult {
            current_version: cur.to_string(),
            latest_version: None,
            release_url: None,
            update_available: false,
            checked_at_unix: 0,
            source: storage_core::update_check::UpdateCheckStatus::UpToDate,
            message: None,
        })
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_for_updates(
    app: AppHandle,
    force: bool,
) -> Result<storage_core::update_check::UpdateCheckResult, String> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let cache_path = app
            .path()
            .app_cache_dir()
            .ok()
            .map(|d| d.join("update_check.json"));
        let app_clone = app.clone();
        tokio::task::spawn_blocking(move || {
            storage_core::update_check::check_for_updates_with(
                force,
                storage_core::update_check::current_package_version(),
                storage_core::model::now_epoch_secs(),
                storage_core::update_check::is_update_check_disabled(),
                cache_path.as_deref(),
                |ver| crate::android_plugin::fetch_latest_release_json(&app_clone, ver),
            )
        })
        .await
        .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        tokio::task::spawn_blocking(move || storage_core::update_check::check_for_updates(force))
            .await
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn open_release_page(app: AppHandle, url: String) -> Result<(), String> {
    if !storage_core::update_check::is_valid_release_url(&url) {
        return Err(format!("Blocked invalid release URL `{url}`"));
    }
    #[cfg(target_os = "android")]
    {
        if crate::android_plugin::open_external_url(&app, &url).is_ok() {
            return Ok(());
        }
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| format!("Failed to open release page: {e}"))
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn get_device_sysfs(_kname: String) -> Result<SysfsDeviceInfo, String> {
    Err("Raw block device sysfs telemetry requires root on Android.".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn read_device_smart(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    _device_or_uuid: String,
) -> Result<SmartHealth, String> {
    Err("SMART telemetry is unavailable without root on Android.".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn device_action(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    _action: String,
    _target: String,
    _passphrase: Option<String>,
) -> Result<String, String> {
    Err("Mounting, formatting, and ejecting devices are not supported in Android v1.".to_string())
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn get_btrfs_status(_mount: Option<String>) -> Result<BtrfsStatus, String> {
    Ok(BtrfsStatus {
        supported: false,
        btrfs_mounts: Vec::new(),
        selected_mount: None,
        summary: None,
        snapshots: Vec::new(),
        active_jobs: Vec::new(),
        note: Some("Btrfs subvolume management is not available on Android.".to_string()),
    })
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn btrfs_action(
    _app: AppHandle,
    _state: State<'_, GuiState>,
    _action: String,
    _mount: String,
    _dusage: Option<u8>,
    _description: Option<String>,
    _snap_id: Option<u64>,
) -> Result<String, String> {
    Err("Btrfs actions are only supported on Linux.".to_string())
}

#[cfg(target_os = "android")]
fn detect_system_theme_seed() -> Option<ThemeSeedInfo> {
    None
}

#[cfg(target_os = "android")]
#[tauri::command]
pub async fn read_dot_hidden(_dir: String) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidExternalVolumeDto {
    pub name: String,
    pub path: Option<String>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub is_removable: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidStorageSummaryDto {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub external_volumes: Vec<AndroidExternalVolumeDto>,
}

#[tauri::command]
pub async fn android_has_all_files_access(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        crate::android_plugin::has_all_files_access(&app)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(true)
    }
}

#[tauri::command]
pub async fn android_request_all_files_access(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android_plugin::request_all_files_access(&app)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
pub async fn android_get_storage_summary(
    app: AppHandle,
) -> Result<AndroidStorageSummaryDto, String> {
    #[cfg(target_os = "android")]
    {
        match crate::android_plugin::get_storage_summary(&app) {
            Ok(summary) => Ok(AndroidStorageSummaryDto {
                total_bytes: summary.total_bytes,
                used_bytes: summary.used_bytes,
                free_bytes: summary.free_bytes,
                external_volumes: summary
                    .external_volumes
                    .into_iter()
                    .map(|v| AndroidExternalVolumeDto {
                        name: v.name,
                        path: v.path,
                        total_bytes: v.total_bytes,
                        free_bytes: v.free_bytes,
                        is_removable: v.is_removable,
                    })
                    .collect(),
            }),
            Err(_) => {
                let st = storage_core::platform::android::statvfs_bytes_android(Path::new(
                    storage_core::platform::android::PRIMARY_STORAGE_ROOT,
                ))
                .map_err(|e| e.to_string())?;
                Ok(AndroidStorageSummaryDto {
                    total_bytes: st.total_bytes,
                    used_bytes: st.used_bytes,
                    free_bytes: st.available_bytes,
                    external_volumes: Vec::new(),
                })
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("android_get_storage_summary is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_open_file(app: AppHandle, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        if storage_core::platform::android::is_restricted_android_path(Path::new(&path)) {
            return Err("Restricted Android path cannot be opened without root.".to_string());
        }
        crate::android_plugin::open_file(&app, &path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Err("android_open_file is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_share_file(app: AppHandle, path: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        if storage_core::platform::android::is_restricted_android_path(Path::new(&path)) {
            return Err("Restricted Android path cannot be shared without root.".to_string());
        }
        crate::android_plugin::share_file(&app, &path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Err("android_share_file is only supported on Android.".to_string())
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAppCacheEntryDto {
    pub package_name: String,
    pub app_name: String,
    pub cache_bytes: u64,
    pub data_bytes: u64,
    pub app_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAppCachesDto {
    pub apps: Vec<AndroidAppCacheEntryDto>,
    pub has_usage_stats: bool,
    pub stats_supported: bool,
    pub total_apps: usize,
}

#[tauri::command]
pub async fn android_scan_junk(app: AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let mut report =
            tokio::task::spawn_blocking(storage_core::cleanup::android_junk::scan_android_junk)
                .await
                .map_err(|e| e.to_string())?;

        // Best-effort PackageManager.getPackageArchiveInfo enrichment for APK installers.
        let apk_paths: Vec<String> = report
            .categories
            .iter()
            .find(|c| {
                c.id == storage_core::cleanup::android_junk::AndroidJunkCategoryId::ObsoleteApks
            })
            .map(|c| {
                c.items
                    .iter()
                    .filter(|i| i.name.to_ascii_lowercase().ends_with(".apk"))
                    .take(100)
                    .map(|i| i.path.clone())
                    .collect()
            })
            .unwrap_or_default();

        if !apk_paths.is_empty() {
            if let Ok(inspections) = crate::android_plugin::inspect_apks(&app, &apk_paths) {
                let status_by_path: HashMap<String, String> = inspections
                    .into_iter()
                    .map(|item| (item.path, item.status))
                    .collect();
                if let Some(cat) = report.categories.iter_mut().find(|c| {
                    c.id == storage_core::cleanup::android_junk::AndroidJunkCategoryId::ObsoleteApks
                }) {
                    for item in &mut cat.items {
                        if let Some(status) = status_by_path.get(&item.path) {
                            item.badge = match status.as_str() {
                                "already_installed" => Some("Already installed".to_string()),
                                "older_version" => Some("Older version".to_string()),
                                "newer_version" => Some("Newer version".to_string()),
                                _ => Some("Review".to_string()),
                            };
                        }
                    }
                }
            }
        }

        serde_json::to_value(report).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Err("android_scan_junk is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_scan_duplicates(
    state: State<'_, GuiState>,
    min_size_bytes: Option<u64>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let counters = Arc::new(ScanProgressCounters::default());
        {
            let mut active = state.active_cleanup_scan.lock().await;
            if let Some(prev) = active.replace(counters.clone()) {
                prev.cancel();
            }
        }

        let threshold = min_size_bytes
            .unwrap_or(storage_core::cleanup::android_duplicates::DEFAULT_DUP_MIN_SIZE_BYTES);
        let c_clone = counters.clone();
        let report_res = tokio::task::spawn_blocking(move || {
            storage_core::cleanup::android_duplicates::scan_android_duplicates(
                threshold,
                Some(&c_clone),
            )
        })
        .await;

        {
            let mut active = state.active_cleanup_scan.lock().await;
            if active
                .as_ref()
                .is_some_and(|existing| Arc::ptr_eq(existing, &counters))
            {
                *active = None;
            }
        }

        let report = report_res.map_err(|e| e.to_string())?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (state, min_size_bytes);
        Err("android_scan_duplicates is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_cancel_cleanup_scan(state: State<'_, GuiState>) -> Result<bool, String> {
    let active = state.active_cleanup_scan.lock().await;
    if let Some(counters) = active.as_ref() {
        counters.cancel();
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub async fn android_delete_paths(
    app: AppHandle,
    paths: Vec<String>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let result = tokio::task::spawn_blocking(move || {
            storage_core::cleanup::android_junk::delete_android_paths_batch(&paths)
        })
        .await
        .map_err(|e| e.to_string())?;

        if !result.deleted_media_paths.is_empty() {
            let _ = crate::android_plugin::notify_media_deleted(&app, &result.deleted_media_paths);
        }

        serde_json::to_value(result).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, paths);
        Err("android_delete_paths is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_has_usage_stats_access(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "android")]
    {
        crate::android_plugin::has_usage_stats_access(&app)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(false)
    }
}

#[tauri::command]
pub async fn android_request_usage_stats_access(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android_plugin::request_usage_stats_access(&app)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}

#[tauri::command]
pub async fn android_get_top_app_caches(
    app: AppHandle,
    limit: i32,
) -> Result<AndroidAppCachesDto, String> {
    #[cfg(target_os = "android")]
    {
        let res = tokio::task::spawn_blocking(move || {
            crate::android_plugin::get_top_app_caches(&app, limit)
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(AndroidAppCachesDto {
            apps: res
                .apps
                .into_iter()
                .map(|a| AndroidAppCacheEntryDto {
                    package_name: a.package_name,
                    app_name: a.app_name,
                    cache_bytes: a.cache_bytes,
                    data_bytes: a.data_bytes,
                    app_bytes: a.app_bytes,
                })
                .collect(),
            has_usage_stats: res.has_usage_stats,
            stats_supported: res.stats_supported,
            total_apps: res.total_apps,
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, limit);
        Err("android_get_top_app_caches is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_open_app_info(app: AppHandle, package_name: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        crate::android_plugin::open_app_info(&app, &package_name)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, package_name);
        Err("android_open_app_info is only supported on Android.".to_string())
    }
}

#[tauri::command]
pub async fn android_get_app_icon(
    app: AppHandle,
    package_name: String,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        tokio::task::spawn_blocking(move || {
            crate::android_plugin::get_app_icon(&app, &package_name)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, package_name);
        Ok(None)
    }
}

#[tauri::command]
pub async fn android_get_apk_icon(app: AppHandle, path: String) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        tokio::task::spawn_blocking(move || crate::android_plugin::get_apk_icon(&app, &path))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path);
        Ok(None)
    }
}

#[tauri::command]
pub async fn android_get_media_thumbnail(
    app: AppHandle,
    path: String,
    is_video: bool,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        tokio::task::spawn_blocking(move || {
            crate::android_plugin::get_media_thumbnail(&app, &path, is_video)
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, path, is_video);
        Ok(None)
    }
}

#[tauri::command]
pub async fn android_get_recent_files(
    state: State<'_, GuiState>,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let tree_opt = {
            let cache = state.analyze_cache.lock().await;
            cache
                .get(storage_core::platform::android::PRIMARY_STORAGE_ROOT)
                .or_else(|| cache.values().next())
                .map(|r| r.tree.clone())
        };
        let Some(tree) = tree_opt else {
            return serde_json::to_value(Vec::<serde_json::Value>::new())
                .map_err(|e| e.to_string());
        };
        let cap = limit.unwrap_or(20).clamp(1, 50);
        let recent = tokio::task::spawn_blocking(move || {
            storage_core::analyzer::android::collect_recent_files_from_tree(&tree, cap)
        })
        .await
        .map_err(|e| e.to_string())?;
        serde_json::to_value(recent).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (state, limit);
        serde_json::to_value(Vec::<serde_json::Value>::new()).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn android_load_scan_snapshot(
    app: AppHandle,
    state: State<'_, GuiState>,
) -> Result<Option<ScanReport>, String> {
    #[cfg(target_os = "android")]
    {
        use tauri::Manager;
        let Ok(dir) = app.path().app_data_dir() else {
            return Ok(None);
        };
        let snap_path = dir.join("scan_snapshot.bin");
        let loaded = tokio::task::spawn_blocking(move || {
            storage_core::analyzer::android_snapshot::load_scan_snapshot(&snap_path)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;

        if let Some(ref report) = loaded {
            let cache_key = format!("{}:{}:", report.root, report.one_file_system);
            state
                .analyze_cache
                .lock()
                .await
                .insert(cache_key, report.clone());
        }
        Ok(loaded)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, state);
        Ok(None)
    }
}

#[tauri::command]
pub async fn android_get_media_store_overview(
    app: AppHandle,
    limit: Option<i32>,
) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        let cap = limit.unwrap_or(20).clamp(1, 50);
        let overview = tokio::task::spawn_blocking(move || {
            crate::android_plugin::get_media_store_overview(&app, cap)
        })
        .await
        .map_err(|e| e.to_string())??;
        serde_json::to_value(overview).map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, limit);
        Ok(serde_json::Value::Null)
    }
}

#[tauri::command]
pub async fn get_desktop_recent_files(
    state: State<'_, GuiState>,
    limit: Option<usize>,
) -> Result<serde_json::Value, String> {
    #[cfg(not(target_os = "android"))]
    {
        let cap = limit
            .unwrap_or(storage_core::analyzer::recent::MAX_DESKTOP_RECENT_FILES)
            .clamp(1, storage_core::analyzer::recent::MAX_DESKTOP_RECENT_FILES);
        let lists: Vec<Vec<storage_core::analyzer::recent::DesktopRecentFile>> = state
            .desktop_recent
            .lock()
            .await
            .values()
            .cloned()
            .collect();
        let merged = tokio::task::spawn_blocking(move || {
            let mut items =
                storage_core::analyzer::recent::merge_desktop_recent_files(lists, cap * 2);
            items.retain(|it| Path::new(&it.path).is_file());
            items.truncate(cap);
            items
        })
        .await
        .map_err(|e| e.to_string())?;
        serde_json::to_value(merged).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "android")]
    {
        let _ = (state, limit);
        serde_json::to_value(Vec::<serde_json::Value>::new()).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn get_desktop_media_thumbnail(
    state: State<'_, GuiState>,
    path: String,
    is_video: bool,
) -> Result<Option<String>, String> {
    #[cfg(not(target_os = "android"))]
    {
        Ok(
            crate::desktop_media::get_media_thumbnail_cached(&state.media_cache, &path, is_video)
                .await,
        )
    }
    #[cfg(target_os = "android")]
    {
        let _ = (state, path, is_video);
        Ok(None)
    }
}

#[tauri::command]
pub async fn get_desktop_file_icon(
    state: State<'_, GuiState>,
    path: String,
) -> Result<Option<String>, String> {
    #[cfg(not(target_os = "android"))]
    {
        Ok(crate::desktop_media::get_file_icon_cached(&state.media_cache, &path).await)
    }
    #[cfg(target_os = "android")]
    {
        let _ = (state, path);
        Ok(None)
    }
}

#[tauri::command]
pub async fn get_desktop_app_icon(
    state: State<'_, GuiState>,
    app_id: String,
    desktop_files: Vec<String>,
) -> Result<Option<String>, String> {
    #[cfg(not(target_os = "android"))]
    {
        Ok(
            crate::desktop_media::get_app_icon_cached(&state.media_cache, &app_id, &desktop_files)
                .await,
        )
    }
    #[cfg(target_os = "android")]
    {
        let _ = (state, app_id, desktop_files);
        Ok(None)
    }
}

#[tauri::command]
pub async fn open_path_default(path: String) -> Result<(), String> {
    #[cfg(not(target_os = "android"))]
    {
        tokio::task::spawn_blocking(move || {
            crate::desktop_media::open_path_default(Path::new(&path))
        })
        .await
        .map_err(|e| e.to_string())?
    }
    #[cfg(target_os = "android")]
    {
        let _ = path;
        Err("open_path_default is not supported on Android.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn pkexec_device_validator_blocks_injection_and_traversal() {
        assert!(resolve_block_device_for_pkexec("/dev/nvme0n1;id").is_err());
        assert!(resolve_block_device_for_pkexec("/dev/../etc/passwd").is_err());
        assert!(resolve_block_device_for_pkexec("/etc/hostname").is_err());
        assert!(resolve_block_device_for_pkexec("").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn missing_tool_note_is_calm_and_descriptive() {
        let note = missing_optional_tool_msg("smartctl", "install `smartmontools`");
        assert!(note.contains("Optional host tool"));
        assert!(note.contains("smartctl"));
    }

    #[test]
    fn windows_abgr_converts_to_rgb_hex() {
        assert_eq!(
            windows_abgr_dword_to_hex(0xFFD47800),
            Some("#0078D4".to_string())
        );
        assert_eq!(windows_abgr_dword_to_hex(0x00000000), None);
        assert_eq!(
            normalize_hex_color(" #aabbcc "),
            Some("#AABBCC".to_string())
        );
    }
}
