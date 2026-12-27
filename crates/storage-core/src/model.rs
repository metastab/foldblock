use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonEnvelope<T> {
    pub schema_version: u32,
    pub data: T,
}

impl<T> JsonEnvelope<T> {
    pub fn new(data: T) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            data,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealthSeverity {
    Ok,
    Warning,
    Critical,
    Busy,
}

impl HealthSeverity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warning => "warning",
            Self::Critical => "critical",
            Self::Busy => "busy",
        }
    }

    pub fn max_severity(self, other: Self) -> Self {
        if self >= other {
            self
        } else {
            other
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThresholdConfig {
    pub warning_free_pct: f64,
    pub critical_free_pct: f64,
    pub boot_warning_free_bytes: u64,
    pub boot_critical_free_bytes: u64,
}

impl Default for ThresholdConfig {
    fn default() -> Self {
        Self {
            warning_free_pct: 15.0,
            critical_free_pct: 5.0,
            boot_warning_free_bytes: 200 * 1024 * 1024,
            boot_critical_free_bytes: 80 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsCapabilities {
    pub filesystem: String,
    pub supports_subvolumes: bool,
    pub supports_snapshots: bool,
    pub supports_scrub: bool,
    pub supports_balance: bool,
    pub supports_compression_stats: bool,
}

pub fn capabilities_for_fs(fs_type: &str) -> FsCapabilities {
    let norm = fs_type.trim().to_ascii_lowercase();
    let is_btrfs = norm == "btrfs";
    FsCapabilities {
        filesystem: norm,
        supports_subvolumes: is_btrfs,
        supports_snapshots: is_btrfs,
        supports_scrub: is_btrfs,
        supports_balance: is_btrfs,
        supports_compression_stats: is_btrfs,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MountInfo {
    pub mount_id: u64,
    pub parent_id: u64,
    pub major_minor: String,
    pub root: String,
    pub mount_point: String,
    pub mount_options: Vec<String>,
    pub fs_type: String,
    pub source: String,
    pub super_options: Vec<String>,
    pub subvolume: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountStatus {
    pub mount_point: String,
    pub source: String,
    pub fs_type: String,
    pub subvolume: Option<String>,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    #[serde(default)]
    pub reserved_bytes: u64,
    #[serde(default)]
    pub total_inodes: u64,
    #[serde(default)]
    pub free_inodes: u64,
    #[serde(default)]
    pub used_inodes: u64,
    #[serde(default)]
    pub mount_options: Vec<String>,
    pub used_percent: f64,
    pub free_percent: f64,
    pub is_boot_mount: bool,
    pub is_system_protected: bool,
    pub severity: HealthSeverity,
    pub alerts: Vec<String>,
    pub capabilities: FsCapabilities,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockDevice {
    pub name: String,
    pub kname: String,
    pub path: String,
    pub uuid: Option<String>,
    pub partuuid: Option<String>,
    pub fstype: Option<String>,
    pub fsver: Option<String>,
    pub label: Option<String>,
    pub mountpoints: Vec<String>,
    pub size: Option<u64>,
    pub fsused: Option<u64>,
    pub fsavail: Option<u64>,
    pub rm: bool,
    pub ro: bool,
    pub dev_type: String,
    pub tran: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    #[serde(default)]
    pub children: Vec<BlockDevice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtrfsProfileUsage {
    pub category: String,
    pub profile: String,
    pub size_bytes: u64,
    pub used_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BtrfsUsage {
    pub mount_point: String,
    pub device_size_bytes: u64,
    pub device_allocated_bytes: u64,
    pub device_unallocated_bytes: u64,
    pub used_bytes: u64,
    pub free_estimated_bytes: u64,
    pub data_ratio: Option<f64>,
    pub metadata_ratio: Option<f64>,
    pub global_reserve_bytes: Option<u64>,
    pub profiles: Vec<BtrfsProfileUsage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtrfsSubvolume {
    pub id: u64,
    pub gen: u64,
    pub top_level: u64,
    pub path: String,
    pub cachyos_role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompsizeAlgo {
    pub algorithm: String,
    pub ratio_pct: f64,
    pub disk_usage_bytes: u64,
    pub uncompressed_bytes: u64,
    pub referenced_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompsizeStats {
    pub mount_point: String,
    pub processed_files: Option<u64>,
    pub total_ratio_pct: f64,
    pub disk_usage_bytes: u64,
    pub uncompressed_bytes: u64,
    pub referenced_bytes: u64,
    pub algorithms: Vec<CompsizeAlgo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BtrfsSummary {
    pub mount_point: String,
    pub usage: Option<BtrfsUsage>,
    pub subvolumes: Vec<BtrfsSubvolume>,
    pub compsize: Option<CompsizeStats>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapperSnapshot {
    pub config: String,
    pub number: u64,
    pub snap_type: String,
    pub pre_number: Option<u64>,
    pub date: String,
    pub user: String,
    pub cleanup: String,
    pub description: String,
    pub userdata: BTreeMap<String, String>,
    pub is_pacman_hook: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmartHealth {
    pub device: String,
    pub model_name: Option<String>,
    pub serial_number: Option<String>,
    pub protocol: Option<String>,
    pub passed: bool,
    pub temperature_celsius: Option<i64>,
    pub power_on_hours: Option<u64>,
    pub nvme_percentage_used: Option<u8>,
    pub wear_level_remaining_pct: Option<u8>,
    pub media_errors: Option<u64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaybarOutput {
    pub text: String,
    pub tooltip: String,
    pub percentage: u8,
    pub class: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageAlert {
    pub id: String,
    pub severity: HealthSeverity,
    pub mount_point: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StorageSnapshot {
    pub generated_at_epoch: u64,
    pub overall_severity: HealthSeverity,
    pub mounts: Vec<MountStatus>,
    pub devices: Vec<BlockDevice>,
    pub alerts: Vec<StorageAlert>,
    pub snapshots_count: Option<usize>,
    pub smart_summary: Option<String>,
    pub active_jobs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockingProcess {
    pub pid: u32,
    pub comm: String,
    pub fd_target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CleanupTargetKind {
    Pacman,
    Aur,
    Journal,
    Shaders,
    #[cfg(target_os = "windows")]
    Temp,
    #[cfg(target_os = "windows")]
    RecycleBin,
    #[cfg(target_os = "windows")]
    DevCache,
    #[cfg(target_os = "windows")]
    Browser,
    #[cfg(target_os = "windows")]
    AppCache,
    #[cfg(target_os = "windows")]
    Updates,
    #[cfg(target_os = "windows")]
    Review,
    #[cfg(target_os = "android")]
    Thumbnails,
    #[cfg(target_os = "android")]
    EmptyDirs,
    #[cfg(target_os = "android")]
    Trash,
    #[cfg(target_os = "android")]
    Downloads,
}

impl CleanupTargetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pacman => "pacman",
            Self::Aur => "aur",
            Self::Journal => "journal",
            Self::Shaders => "shaders",
            #[cfg(target_os = "windows")]
            Self::Temp => "temp",
            #[cfg(target_os = "windows")]
            Self::RecycleBin => "recyclebin",
            #[cfg(target_os = "windows")]
            Self::DevCache => "devcache",
            #[cfg(target_os = "windows")]
            Self::Browser => "browser",
            #[cfg(target_os = "windows")]
            Self::AppCache => "appcache",
            #[cfg(target_os = "windows")]
            Self::Updates => "updates",
            #[cfg(target_os = "windows")]
            Self::Review => "review",
            #[cfg(target_os = "android")]
            Self::Thumbnails => "thumbnails",
            #[cfg(target_os = "android")]
            Self::EmptyDirs => "emptydirs",
            #[cfg(target_os = "android")]
            Self::Trash => "trash",
            #[cfg(target_os = "android")]
            Self::Downloads => "downloads",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pacman" => Some(Self::Pacman),
            "aur" => Some(Self::Aur),
            "journal" => Some(Self::Journal),
            "shaders" | "shader" => Some(Self::Shaders),
            #[cfg(target_os = "windows")]
            "temp" => Some(Self::Temp),
            #[cfg(target_os = "windows")]
            "recyclebin" | "recycle_bin" | "recycle-bin" => Some(Self::RecycleBin),
            #[cfg(target_os = "windows")]
            "devcache" | "dev" | "caches" => Some(Self::DevCache),
            #[cfg(target_os = "windows")]
            "browser" | "browsers" => Some(Self::Browser),
            #[cfg(target_os = "windows")]
            "appcache" | "apps" | "app" => Some(Self::AppCache),
            #[cfg(target_os = "windows")]
            "updates" | "update" | "updaters" | "squirrel" => Some(Self::Updates),
            #[cfg(target_os = "windows")]
            "review" | "optional" => Some(Self::Review),
            #[cfg(target_os = "android")]
            "thumbnails" | "thumbs" => Some(Self::Thumbnails),
            #[cfg(target_os = "android")]
            "emptydirs" | "empty" => Some(Self::EmptyDirs),
            #[cfg(target_os = "android")]
            "trash" => Some(Self::Trash),
            #[cfg(target_os = "android")]
            "downloads" | "download" => Some(Self::Downloads),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskTier {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupActionMode {
    #[default]
    ClearDirContents,
    RemoveDir,
    RemoveFile,
    RemoveMatchingFiles,
    EmptyRecycleBin,
    ExternalCommand,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupItem {
    pub target: CleanupTargetKind,
    pub path: String,
    pub description: String,
    pub reclaimable_bytes: u64,
    pub risk_tier: RiskTier,
    pub command_hint: String,
    pub requires_root: bool,
    pub keep_versions: Option<u32>,
    #[serde(default)]
    pub user_decides: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub action_mode: CleanupActionMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionPlan {
    pub schema_version: u32,
    pub plan_digest: String,
    pub created_at_epoch: u64,
    pub expires_at_epoch: u64,
    pub keep_versions: u32,
    pub total_reclaimable_bytes: u64,
    pub max_risk_tier: RiskTier,
    pub items: Vec<CleanupItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanupExecutionResult {
    pub plan_digest: String,
    pub executed_items: usize,
    pub reclaimed_bytes_estimated: u64,
    pub messages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobStatusInfo {
    pub job_id: String,
    pub object_path: String,
    pub operation: String,
    pub target: String,
    pub state: String,
    pub percent: u8,
    pub message: String,
}

pub fn format_bytes_iec(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if b >= TIB {
        format!("{:.1} TiB", b / TIB)
    } else if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.0} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}
