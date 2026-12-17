mod cache;
mod notify;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cache::{run_refresh_loop, TelemetryCache};
use notify::{AlertNotifier, DEFAULT_NOTIFY_COOLDOWN};
use storage_core::cleanup::{scan_cleanup_plan, CleanupScanEnv};
use storage_core::ipc::{default_user_socket_path, UserDaemonRequest, UserDaemonResponse};
use storage_core::model::{CleanupTargetKind, ThresholdConfig};
use storage_core::render_waybar_output;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tracing::{error, info, warn};

const DEFAULT_REFRESH_INTERVAL: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let sock_path = std::env::var_os("STORAGED_USER_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(default_user_socket_path);

    let thresholds = ThresholdConfig::default();
    let cache = TelemetryCache::new_empty(thresholds);
    if let Err(e) = cache.refresh_from_system().await {
        warn!("initial telemetry refresh failed: {e}");
    }

    let notifier = AlertNotifier::new(DEFAULT_NOTIFY_COOLDOWN, true);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    let refresh_handle = tokio::spawn(run_refresh_loop(
        cache.clone(),
        DEFAULT_REFRESH_INTERVAL,
        notifier,
        shutdown_rx.clone(),
    ));

    let server_handle = tokio::spawn(run_socket_server(
        sock_path.clone(),
        cache,
        shutdown_rx.clone(),
    ));

    wait_for_shutdown_signal().await;
    info!("shutting down storaged-user");
    let _ = shutdown_tx.send(true);

    let _ = server_handle.await;
    let _ = refresh_handle.await;
    let _ = std::fs::remove_file(&sock_path);
    Ok(())
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = ctrl_c => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(_) => {
                let _ = ctrl_c.await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
    }
}

pub fn bind_restricted_unix_socket(sock_path: &Path) -> std::io::Result<UnixListener> {
    if let Some(parent) = sock_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if sock_path.exists() {
        let _ = std::fs::remove_file(sock_path);
    }
    let listener = UnixListener::bind(sock_path)?;
    std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub async fn run_socket_server(
    sock_path: PathBuf,
    cache: TelemetryCache,
    mut shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let listener = bind_restricted_unix_socket(&sock_path)?;
    info!("storaged-user listening on {}", sock_path.display());

    loop {
        tokio::select! {
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, _addr)) => {
                        let c = cache.clone();
                        let s = shutdown.clone();
                        tokio::spawn(async move {
                            if let Err(e) = handle_client(stream, c, s).await {
                                warn!("client session error: {e}");
                            }
                        });
                    }
                    Err(e) => {
                        error!("socket accept failed: {e}");
                    }
                }
            }
            _ = shutdown.changed() => {
                if *shutdown.borrow() {
                    break;
                }
            }
        }
    }
    Ok(())
}

async fn write_response<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    resp: &UserDaemonResponse,
) -> std::io::Result<()> {
    let mut line = serde_json::to_string(resp).map_err(std::io::Error::other)?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn handle_client(
    stream: UnixStream,
    cache: TelemetryCache,
    mut shutdown: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();

    let Some(first_line) = lines.next_line().await? else {
        return Ok(());
    };

    let req: UserDaemonRequest = match serde_json::from_str(&first_line) {
        Ok(r) => r,
        Err(e) => {
            let err_resp = UserDaemonResponse::Error {
                code: "INVALID_REQUEST".to_string(),
                message: e.to_string(),
            };
            write_response(&mut writer, &err_resp).await?;
            return Ok(());
        }
    };

    match req {
        UserDaemonRequest::GetSnapshot => {
            let snapshot = cache.get_snapshot().await;
            write_response(&mut writer, &UserDaemonResponse::Snapshot { snapshot }).await?;
        }
        UserDaemonRequest::GetWaybarStatus => {
            let snapshot = cache.get_snapshot().await;
            let waybar = render_waybar_output(&snapshot);
            write_response(&mut writer, &UserDaemonResponse::Waybar { waybar }).await?;
        }
        UserDaemonRequest::RefreshNow => match cache.refresh_from_system().await {
            Ok(snapshot) => {
                write_response(&mut writer, &UserDaemonResponse::Snapshot { snapshot }).await?;
            }
            Err(e) => {
                write_response(
                    &mut writer,
                    &UserDaemonResponse::Error {
                        code: e.error_code().to_string(),
                        message: e.to_string(),
                    },
                )
                .await?;
            }
        },
        UserDaemonRequest::ScanCleanup {
            targets,
            keep_versions,
        } => {
            let parsed_targets: Vec<CleanupTargetKind> = if targets.is_empty() {
                vec![
                    CleanupTargetKind::Pacman,
                    CleanupTargetKind::Aur,
                    CleanupTargetKind::Journal,
                    CleanupTargetKind::Shaders,
                ]
            } else {
                targets
                    .iter()
                    .filter_map(|t| CleanupTargetKind::parse(t))
                    .collect()
            };
            let env = CleanupScanEnv::from_process_env();
            let res = tokio::task::spawn_blocking(move || {
                scan_cleanup_plan(&parsed_targets, keep_versions, &env)
            })
            .await;
            match res {
                Ok(Ok(plan)) => {
                    write_response(&mut writer, &UserDaemonResponse::CleanupPlan { plan }).await?;
                }
                Ok(Err(e)) => {
                    write_response(
                        &mut writer,
                        &UserDaemonResponse::Error {
                            code: e.error_code().to_string(),
                            message: e.to_string(),
                        },
                    )
                    .await?;
                }
                Err(e) => {
                    write_response(
                        &mut writer,
                        &UserDaemonResponse::Error {
                            code: "INTERNAL_ERROR".to_string(),
                            message: e.to_string(),
                        },
                    )
                    .await?;
                }
            }
        }
        UserDaemonRequest::AnalyzePath {
            root,
            one_file_system,
            excludes,
            force_refresh,
        } => {
            match cache
                .get_or_scan_path(&root, one_file_system, excludes, force_refresh)
                .await
            {
                Ok(report) => {
                    write_response(&mut writer, &UserDaemonResponse::AnalyzeReport { report })
                        .await?;
                }
                Err(e) => {
                    write_response(
                        &mut writer,
                        &UserDaemonResponse::Error {
                            code: e.error_code().to_string(),
                            message: e.to_string(),
                        },
                    )
                    .await?;
                }
            }
        }
        UserDaemonRequest::SubscribeEvents => {
            let mut rx = cache.subscribe();
            loop {
                tokio::select! {
                    recv = rx.recv() => {
                        match recv {
                            Ok(event) => {
                                if write_response(&mut writer, &UserDaemonResponse::Event { event }).await.is_err() {
                                    break;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                    _ = shutdown.changed() => {
                        if *shutdown.borrow() {
                            break;
                        }
                    }
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use storage_core::ipc::DaemonEvent;
    use storage_core::model::{MountStatus, StorageAlert, StorageSnapshot};

    #[tokio::test]
    async fn unix_socket_serves_snapshot_and_events() {
        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("storage-mgr.sock");

        let initial = StorageSnapshot {
            generated_at_epoch: 100,
            overall_severity: storage_core::model::HealthSeverity::Ok,
            mounts: vec![MountStatus {
                mount_point: "/".into(),
                source: "/dev/nvme0n1p2".into(),
                fs_type: "btrfs".into(),
                subvolume: Some("/@".into()),
                total_bytes: 1000,
                used_bytes: 400,
                available_bytes: 600,
                reserved_bytes: 0,
                total_inodes: 100,
                free_inodes: 80,
                used_inodes: 20,
                mount_options: vec!["rw".into()],
                used_percent: 40.0,
                free_percent: 60.0,
                is_boot_mount: false,
                is_system_protected: true,
                severity: storage_core::model::HealthSeverity::Ok,
                alerts: vec![],
                capabilities: storage_core::model::capabilities_for_fs("btrfs"),
            }],
            devices: vec![],
            alerts: vec![],
            snapshots_count: Some(5),
            smart_summary: Some("OK".into()),
            active_jobs: 0,
        };

        let cache = TelemetryCache::new(initial.clone(), ThresholdConfig::default());
        let (tx, rx) = watch::channel(false);

        let srv = tokio::spawn(run_socket_server(sock_path.clone(), cache.clone(), rx));

        // Wait briefly for bind
        for _ in 0..20 {
            if sock_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mode = std::fs::metadata(&sock_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        // 1. Test GetSnapshot
        let stream = UnixStream::connect(&sock_path).await.unwrap();
        let (r, mut w) = stream.into_split();
        let req_line = format!(
            "{}\n",
            serde_json::to_string(&UserDaemonRequest::GetSnapshot).unwrap()
        );
        w.write_all(req_line.as_bytes()).await.unwrap();
        w.flush().await.unwrap();
        let mut lines = BufReader::new(r).lines();
        let resp_line = lines.next_line().await.unwrap().unwrap();
        let resp: UserDaemonResponse = serde_json::from_str(&resp_line).unwrap();
        match resp {
            UserDaemonResponse::Snapshot { snapshot } => {
                assert_eq!(snapshot.mounts.len(), 1);
                assert_eq!(snapshot.snapshots_count, Some(5));
            }
            other => panic!("unexpected response: {other:?}"),
        }

        // 2. Test SubscribeEvents
        let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
        let (er, mut ew) = ev_stream.into_split();
        let sub_line = format!(
            "{}\n",
            serde_json::to_string(&UserDaemonRequest::SubscribeEvents).unwrap()
        );
        ew.write_all(sub_line.as_bytes()).await.unwrap();
        ew.flush().await.unwrap();

        tokio::time::sleep(Duration::from_millis(20)).await;

        let mut next = initial.clone();
        next.generated_at_epoch = 110;
        next.alerts.push(StorageAlert {
            id: "space:/boot:0".into(),
            severity: storage_core::model::HealthSeverity::Warning,
            mount_point: Some("/boot".into()),
            message: "low space on /boot".into(),
        });
        cache.update_snapshot(next).await;

        let mut ev_lines = BufReader::new(er).lines();
        let ev_line = tokio::time::timeout(Duration::from_secs(2), ev_lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let ev_resp: UserDaemonResponse = serde_json::from_str(&ev_line).unwrap();
        match ev_resp {
            UserDaemonResponse::Event {
                event: DaemonEvent::ThresholdAlert { alert, .. },
            } => {
                assert_eq!(alert.mount_point.as_deref(), Some("/boot"));
            }
            other => panic!("unexpected event response: {other:?}"),
        }

        let _ = tx.send(true);
        let _ = srv.await;
    }
}
