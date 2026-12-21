use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::analyzer::ScanReport;
use crate::model::{ActionPlan, HealthSeverity, StorageAlert, StorageSnapshot, WaybarOutput};

#[cfg(target_os = "linux")]
pub fn default_user_socket_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join("storage-mgr.sock");
    }
    let uid = rustix::process::getuid().as_raw();
    PathBuf::from(format!("/tmp/storage-mgr-{uid}.sock"))
}

#[cfg(not(target_os = "linux"))]
pub fn default_user_socket_path() -> PathBuf {
    std::env::temp_dir().join("foldblock.sock")
}

#[cfg(target_os = "linux")]
pub fn default_plan_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|s| !s.is_empty()) {
        return PathBuf::from(dir).join("storage-mgr/plans");
    }
    let uid = rustix::process::getuid().as_raw();
    PathBuf::from(format!("/tmp/storage-mgr-{uid}/plans"))
}

#[cfg(not(target_os = "linux"))]
pub fn default_plan_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty()) {
        return PathBuf::from(local).join("Foldblock").join("plans");
    }
    std::env::temp_dir().join("foldblock-plans")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UserDaemonRequest {
    GetSnapshot,
    GetWaybarStatus,
    RefreshNow,
    ScanCleanup {
        targets: Vec<String>,
        keep_versions: u32,
    },
    AnalyzePath {
        root: String,
        one_file_system: bool,
        excludes: Vec<String>,
        force_refresh: bool,
    },
    SubscribeEvents,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UserDaemonResponse {
    Snapshot { snapshot: StorageSnapshot },
    Waybar { waybar: WaybarOutput },
    CleanupPlan { plan: ActionPlan },
    AnalyzeReport { report: ScanReport },
    Event { event: DaemonEvent },
    Error { code: String, message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DaemonEvent {
    Heartbeat {
        timestamp_epoch: u64,
        overall_severity: HealthSeverity,
    },
    MountChanged {
        timestamp_epoch: u64,
        added: Vec<String>,
        removed: Vec<String>,
    },
    ThresholdAlert {
        timestamp_epoch: u64,
        alert: StorageAlert,
    },
    JobProgress {
        timestamp_epoch: u64,
        job_id: String,
        operation: String,
        percent: u8,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_ipc_messages_as_ndjson() {
        let req = UserDaemonRequest::GetSnapshot;
        let line = serde_json::to_string(&req).unwrap();
        let decoded: UserDaemonRequest = serde_json::from_str(&line).unwrap();
        assert!(matches!(decoded, UserDaemonRequest::GetSnapshot));

        let ev = DaemonEvent::ThresholdAlert {
            timestamp_epoch: 12345,
            alert: StorageAlert {
                id: "space:/boot:0".into(),
                severity: HealthSeverity::Warning,
                mount_point: Some("/boot".into()),
                message: "low space".into(),
            },
        };
        let resp = UserDaemonResponse::Event { event: ev };
        let resp_line = serde_json::to_string(&resp).unwrap();
        let decoded_resp: UserDaemonResponse = serde_json::from_str(&resp_line).unwrap();
        assert!(matches!(decoded_resp, UserDaemonResponse::Event { .. }));
    }
}
