export type HealthSeverity = "ok" | "warning" | "critical" | "busy";

export interface FsCapabilities {
  filesystem: string;
  supports_subvolumes: boolean;
  supports_snapshots: boolean;
  supports_scrub: boolean;
  supports_balance: boolean;
  supports_compression_stats: boolean;
}

export interface MountStatus {
  mount_point: string;
  source: string;
  fs_type: string;
  subvolume: string | null;
  total_bytes: number;
  used_bytes: number;
  available_bytes: number;
  reserved_bytes: number;
  total_inodes: number;
  free_inodes: number;
  used_inodes: number;
  mount_options: string[];
  used_percent: number;
  free_percent: number;
  is_boot_mount: boolean;
  is_system_protected: boolean;
  severity: HealthSeverity;
  alerts: string[];
  capabilities: FsCapabilities;
}

export interface BlockDevice {
  name: string;
  kname: string;
  path: string;
  uuid: string | null;
  partuuid: string | null;
  fstype: string | null;
  fsver: string | null;
  label: string | null;
  mountpoints: string[];
  size: number | null;
  fsused: number | null;
  fsavail: number | null;
  rm: boolean;
  ro: boolean;
  dev_type: string;
  tran: string | null;
  model: string | null;
  serial: string | null;
  children: BlockDevice[];
}

export interface StorageAlert {
  id: string;
  severity: HealthSeverity;
  mount_point: string | null;
  message: string;
}

export interface OverviewSnapshot {
  generated_at_epoch: number;
  overall_severity: HealthSeverity;
  mounts: MountStatus[];
  devices: BlockDevice[];
  alerts: StorageAlert[];
  snapshots_count: number | null;
  smart_summary: string | null;
  active_jobs: number;
  daemon_connected: boolean;
}

export interface SysfsDeviceInfo {
  rotational: boolean | null;
  trim_supported: boolean;
  scheduler: string | null;
  temp_celsius: number | null;
}

export interface SmartHealth {
  device: string;
  model_name: string | null;
  serial_number: string | null;
  protocol: string | null;
  passed: boolean;
  temperature_celsius: number | null;
  power_on_hours: number | null;
  nvme_percentage_used: number | null;
  wear_level_remaining_pct: number | null;
  media_errors: number | null;
  warnings: string[];
}

export interface BtrfsProfileUsage {
  category: string;
  profile: string;
  size_bytes: number;
  used_bytes: number;
}

export interface BtrfsUsage {
  mount_point: string;
  device_size_bytes: number;
  device_allocated_bytes: number;
  device_unallocated_bytes: number;
  used_bytes: number;
  free_estimated_bytes: number;
  data_ratio: number | null;
  metadata_ratio: number | null;
  global_reserve_bytes: number | null;
  profiles: BtrfsProfileUsage[];
}

export interface BtrfsSubvolume {
  id: number;
  gen: number;
  top_level: number;
  path: string;
  cachyos_role: string | null;
}

export interface CompsizeAlgo {
  algorithm: string;
  ratio_pct: number;
  disk_usage_bytes: number;
  uncompressed_bytes: number;
  referenced_bytes: number;
}

export interface CompsizeStats {
  mount_point: string;
  processed_files: number | null;
  total_ratio_pct: number;
  disk_usage_bytes: number;
  uncompressed_bytes: number;
  referenced_bytes: number;
  algorithms: CompsizeAlgo[];
}

export interface BtrfsSummary {
  mount_point: string;
  usage: BtrfsUsage | null;
  subvolumes: BtrfsSubvolume[];
  compsize: CompsizeStats | null;
}

export interface SnapperSnapshot {
  config: string;
  number: number;
  snap_type: string;
  pre_number: number | null;
  date: string;
  user: string;
  cleanup: string;
  description: string;
  userdata: Record<string, string>;
  is_pacman_hook: boolean;
}

export interface BtrfsStatus {
  supported: boolean;
  btrfs_mounts: MountStatus[];
  selected_mount: string | null;
  summary: BtrfsSummary | null;
  snapshots: SnapperSnapshot[];
  active_jobs: string[];
  note: string | null;
}

export type CleanupTargetKind =
  | "pacman"
  | "aur"
  | "journal"
  | "shaders"
  | "temp"
  | "recyclebin"
  | "devcache"
  | "browser"
  | "appcache"
  | "updates"
  | "review"
  | "thumbnails"
  | "emptydirs"
  | "trash"
  | "downloads";
export type CleanupActionMode =
  | "clear_dir_contents"
  | "remove_dir"
  | "remove_file"
  | "remove_matching_files"
  | "empty_recycle_bin"
  | "external_command";
export type RiskTier = "low" | "medium" | "high";

export interface CleanupItem {
  target: CleanupTargetKind;
  path: string;
  description: string;
  reclaimable_bytes: number;
  risk_tier: RiskTier;
  command_hint: string;
  requires_root: boolean;
  keep_versions: number | null;
  user_decides?: boolean;
  note?: string | null;
  action_mode?: CleanupActionMode;
  file_filter?: string | null;
}

export interface ActionPlan {
  schema_version: number;
  plan_digest: string;
  created_at_epoch: number;
  expires_at_epoch: number;
  keep_versions: number;
  total_reclaimable_bytes: number;
  max_risk_tier: RiskTier;
  items: CleanupItem[];
}

export interface CleanupExecutionResult {
  plan_digest: string;
  executed_items: number;
  reclaimed_bytes_estimated: number;
  messages: string[];
}

export interface CleanupProgressEvent {
  percent: number;
  message: string;
  current_item: string | null;
}

export type ScanMode = "auto" | "walker" | "mft";

export interface FsNode {
  name: string;
  path: string;
  is_dir: boolean;
  allocated_bytes: number;
  apparent_bytes: number;
  file_count: number;
  dir_count: number;
  mtime_epoch: number;
  extension: string | null;
  is_hidden?: boolean;
  is_system?: boolean;
  children: FsNode[];
}

export interface ExtensionStat {
  extension: string;
  total_bytes: number;
  apparent_bytes: number;
  file_count: number;
  percentage: number;
}

export interface ScanReport {
  root: string;
  fs_type: string | null;
  one_file_system: boolean;
  total_scanned_bytes: number;
  total_apparent_bytes: number;
  fs_used_bytes: number | null;
  fs_total_bytes: number | null;
  unaccounted_bytes: number | null;
  skipped_count: number;
  skipped_paths: string[];
  scan_backend?: string;
  fallback_reason?: string | null;
  elapsed_ms?: number;
  tree: FsNode;
  extensions: ExtensionStat[];
}

export interface DesktopRecentFile {
  path: string;
  name: string;
  parent_folder: string;
  size_bytes: number;
  modified_epoch_ms: number;
  extension: string | null;
  root_path: string;
}

export interface ScanOptionsDto {
  one_file_system: boolean;
  apparent_size: boolean;
  excludes: string[];
  force_refresh?: boolean;
  scan_mode?: ScanMode;
}

export interface AnalyzeProgressEvent {
  path: string;
  files_seen: number;
  entries_seen: number;
  files_total: number | null;
  bytes_seen: number;
  bytes_total: number | null;
  percent: number | null;
  scan_backend?: string;
  elapsed_ms?: number;
}

export interface AnalyzeElevationStatusDto {
  is_elevated: boolean;
  is_ntfs_volume_root: boolean;
  can_use_mft: boolean;
  drive_letter: string | null;
  fs_type: string | null;
  prompt_dismissed: boolean;
}

export interface PolkitAuthPromptEvent {
  request_id: number;
  title: string;
  message: string;
  prompt: string;
}

export type AppSourceKind = "pacman_repo" | "aur_foreign" | "flatpak" | "local_desktop";
export type AppPathKind =
  | "cache"
  | "config"
  | "data"
  | "state"
  | "flatpak_data"
  | "desktop_entry"
  | "local_binary";

export interface AppStoragePath {
  kind: AppPathKind;
  path: string;
  size_bytes: number;
}

export interface InstalledApp {
  id: string;
  name: string;
  package_name: string | null;
  version: string;
  description: string;
  source: AppSourceKind;
  is_gui_app: boolean;
  is_explicit: boolean;
  is_protected: boolean;
  system_bytes: number;
  cache_bytes: number;
  storage_bytes: number;
  total_bytes: number;
  desktop_files: string[];
  cache_paths: AppStoragePath[];
  storage_paths: AppStoragePath[];
  local_artifact_paths: AppStoragePath[];
}

export interface DesktopAppEntry {
  desktop_id: string;
  name: string;
  icon: string | null;
  exec: string;
  terminal: boolean;
  categories: string[];
  mime_types: string[];
  desktop_path: string;
  is_default: boolean;
}

export interface OpenWithResponse {
  mime_type: string;
  default_app_id: string | null;
  recommended: DesktopAppEntry[];
  all_apps: DesktopAppEntry[];
}

export interface EntryMetadataDto {
  path: string;
  permissions: string;
  mode_octal: string;
  is_symlink: boolean;
  symlink_target: string | null;
  mtime_epoch: number;
  size_bytes: number;
  allocated_bytes: number;
  mime_type: string | null;
}

export interface QueuedCleanupArtifact {
  path: string;
  name: string;
  bytes: number;
  badge: string;
}

export type UpdateCheckStatus =
  | "up_to_date"
  | "update_available"
  | "cached"
  | "disabled"
  | "offline";

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string | null;
  release_url: string | null;
  update_available: boolean;
  checked_at_unix: number;
  source: UpdateCheckStatus;
  message: string | null;
}

export interface ThemeSeedInfo {
  hex: string;
  source: string;
}
