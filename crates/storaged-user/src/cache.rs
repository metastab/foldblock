use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use storage_core::analyzer::{scan_path, ScanOptions, ScanReport};
use storage_core::build_local_snapshot;
use storage_core::ipc::DaemonEvent;
use storage_core::model::{now_epoch_secs, HealthSeverity, StorageSnapshot, ThresholdConfig};
use tokio::sync::{broadcast, Mutex, RwLock};
use tracing::{debug, warn};

const SCAN_CACHE_TTL: Duration = Duration::from_secs(120);
const SCAN_CACHE_MAX_ENTRIES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ScanCacheKey {
    root: String,
    one_file_system: bool,
    excludes: Vec<String>,
}

struct CachedScan {
    inserted_at: Instant,
    report: ScanReport,
}

#[derive(Clone)]
pub struct TelemetryCache {
    inner: Arc<RwLock<StorageSnapshot>>,
    events: broadcast::Sender<DaemonEvent>,
    thresholds: ThresholdConfig,
    scan_cache: Arc<Mutex<HashMap<ScanCacheKey, CachedScan>>>,
}

impl TelemetryCache {
    pub fn new(initial: StorageSnapshot, thresholds: ThresholdConfig) -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(RwLock::new(initial)),
            events,
            thresholds,
            scan_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn new_empty(thresholds: ThresholdConfig) -> Self {
        let empty = StorageSnapshot {
            generated_at_epoch: 0,
            overall_severity: HealthSeverity::Ok,
            mounts: Vec::new(),
            devices: Vec::new(),
            alerts: Vec::new(),
            snapshots_count: None,
            smart_summary: None,
            active_jobs: 0,
        };
        Self::new(empty, thresholds)
    }

    pub async fn get_snapshot(&self) -> StorageSnapshot {
        self.inner.read().await.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.events.subscribe()
    }

    pub fn emit_event(&self, event: DaemonEvent) {
        let _ = self.events.send(event);
    }

    pub async fn update_snapshot(&self, next: StorageSnapshot) -> Vec<DaemonEvent> {
        let mut emitted = Vec::new();
        let now = now_epoch_secs();

        let prev = {
            let mut guard = self.inner.write().await;
            let prev = guard.clone();
            *guard = next.clone();
            prev
        };

        if prev.generated_at_epoch > 0 {
            let prev_mounts: HashSet<String> =
                prev.mounts.iter().map(|m| m.mount_point.clone()).collect();
            let next_mounts: HashSet<String> =
                next.mounts.iter().map(|m| m.mount_point.clone()).collect();

            let mut added: Vec<String> = next_mounts.difference(&prev_mounts).cloned().collect();
            let mut removed: Vec<String> = prev_mounts.difference(&next_mounts).cloned().collect();
            added.sort();
            removed.sort();

            if !added.is_empty() || !removed.is_empty() {
                let ev = DaemonEvent::MountChanged {
                    timestamp_epoch: now,
                    added,
                    removed,
                };
                emitted.push(ev.clone());
                self.emit_event(ev);
            }
        }

        let prev_alert_ids: HashSet<String> = prev.alerts.iter().map(|a| a.id.clone()).collect();
        for alert in &next.alerts {
            if !prev_alert_ids.contains(&alert.id) || prev.generated_at_epoch == 0 {
                let ev = DaemonEvent::ThresholdAlert {
                    timestamp_epoch: now,
                    alert: alert.clone(),
                };
                emitted.push(ev.clone());
                self.emit_event(ev);
            }
        }

        emitted
    }

    pub async fn refresh_from_system(&self) -> storage_core::error::Result<StorageSnapshot> {
        let thresholds = self.thresholds.clone();
        let mut snapshot = tokio::task::spawn_blocking(move || build_local_snapshot(&thresholds))
            .await
            .map_err(|e| {
                storage_core::error::StorageError::Io(std::io::Error::other(e.to_string()))
            })??;

        snapshot.active_jobs = query_helper_active_jobs_non_activating().await;
        self.update_snapshot(snapshot.clone()).await;
        Ok(snapshot)
    }

    pub fn thresholds(&self) -> &ThresholdConfig {
        &self.thresholds
    }

    pub async fn get_or_scan_path(
        &self,
        root: &str,
        one_file_system: bool,
        mut excludes: Vec<String>,
        force_refresh: bool,
    ) -> storage_core::error::Result<ScanReport> {
        excludes.sort();
        let canonical = std::fs::canonicalize(root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| root.to_string());
        let key = ScanCacheKey {
            root: canonical.clone(),
            one_file_system,
            excludes: excludes.clone(),
        };

        if !force_refresh {
            let guard = self.scan_cache.lock().await;
            if let Some(entry) = guard.get(&key) {
                if entry.inserted_at.elapsed() < SCAN_CACHE_TTL {
                    return Ok(entry.report.clone());
                }
            }
        }

        let opts = ScanOptions {
            root: PathBuf::from(&canonical),
            one_file_system,
            apparent_size: false,
            excludes,
            follow_symlinks: false,
        };
        let report = tokio::task::spawn_blocking(move || scan_path(&opts))
            .await
            .map_err(|e| {
                storage_core::error::StorageError::Io(std::io::Error::other(e.to_string()))
            })??;

        let mut guard = self.scan_cache.lock().await;
        if guard.len() >= SCAN_CACHE_MAX_ENTRIES {
            if let Some(oldest_key) = guard
                .iter()
                .min_by_key(|(_, v)| v.inserted_at)
                .map(|(k, _)| k.clone())
            {
                guard.remove(&oldest_key);
            }
        }
        guard.insert(
            key,
            CachedScan {
                inserted_at: Instant::now(),
                report: report.clone(),
            },
        );
        Ok(report)
    }
}

async fn query_helper_active_jobs_non_activating() -> usize {
    let Ok(conn) = zbus::Connection::system().await else {
        return 0;
    };
    let Ok(dbus_proxy) = zbus::fdo::DBusProxy::new(&conn).await else {
        return 0;
    };
    let Ok(bus_name) = zbus::names::BusName::try_from("org.storagemgr.Helper1") else {
        return 0;
    };
    let Ok(has_owner) = dbus_proxy.name_has_owner(bus_name).await else {
        return 0;
    };
    if !has_owner {
        return 0;
    }

    let Ok(proxy) = zbus::Proxy::new(
        &conn,
        "org.storagemgr.Helper1",
        "/org/storagemgr/Helper1",
        "org.storagemgr.Helper1",
    )
    .await
    else {
        return 0;
    };

    match proxy.call::<_, _, Vec<String>>("ListActiveJobs", &()).await {
        Ok(jobs) => jobs.len(),
        Err(e) => {
            debug!("ListActiveJobs failed: {e}");
            0
        }
    }
}

pub async fn run_refresh_loop(
    cache: TelemetryCache,
    interval: Duration,
    notifier: crate::notify::AlertNotifier,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut tick_count: u64 = 0;

    loop {
        tokio::select! {
            _ = ticker.tick() => {
                tick_count += 1;
                match cache.refresh_from_system().await {
                    Ok(snap) => {
                        notifier.notify_alerts(&snap.alerts).await;
                        if tick_count % 3 == 0 {
                            cache.emit_event(DaemonEvent::Heartbeat {
                                timestamp_epoch: snap.generated_at_epoch,
                                overall_severity: snap.overall_severity,
                            });
                        }
                    }
                    Err(e) => {
                        warn!("telemetry refresh failed: {e}");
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
}
