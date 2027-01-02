import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  ActionPlan,
  AnalyzeElevationStatusDto,
  AnalyzeProgressEvent,
  BlockDevice,
  BtrfsStatus,
  CleanupExecutionResult,
  CleanupProgressEvent,
  EntryMetadataDto,
  InstalledApp,
  OpenWithResponse,
  OverviewSnapshot,
  PolkitAuthPromptEvent,
  ScanOptionsDto,
  ScanReport,
  SmartHealth,
  SysfsDeviceInfo,
  ThemeSeedInfo,
  UpdateCheckResult,
} from "./types";
import type {
  AndroidAppCachesResponse,
  AndroidDeleteResult,
  AndroidDuplicateReport,
  AndroidJunkReport,
  AndroidRecentFile,
} from "../android/androidHelpers";

export const api = {
  getOverview: () => invoke<OverviewSnapshot>("get_overview"),
  listDevices: () => invoke<BlockDevice[]>("list_devices"),
  getDeviceSysfs: (kname: string) => invoke<SysfsDeviceInfo>("get_device_sysfs", { kname }),
  readDeviceSmart: (deviceOrUuid: string) =>
    invoke<SmartHealth>("read_device_smart", { deviceOrUuid }),
  deviceAction: (action: string, target: string, passphrase?: string) =>
    invoke<string>("device_action", { action, target, passphrase: passphrase ?? null }),
  getBtrfsStatus: (mount?: string) =>
    invoke<BtrfsStatus>("get_btrfs_status", { mount: mount ?? null }),
  btrfsAction: (
    action: string,
    mount: string,
    opts?: { dusage?: number; description?: string; snapId?: number }
  ) =>
    invoke<string>("btrfs_action", {
      action,
      mount,
      dusage: opts?.dusage ?? null,
      description: opts?.description ?? null,
      snapId: opts?.snapId ?? null,
    }),
  scanCleanup: () => invoke<ActionPlan>("scan_cleanup"),
  executeCleanup: (planDigest: string, selectedIds: string[]) =>
    invoke<CleanupExecutionResult>("execute_cleanup", { planDigest, selectedIds }),
  startAnalyze: (path: string, options: ScanOptionsDto) =>
    invoke<ScanReport>("start_analyze", { path, options }),
  cancelAnalyze: () => invoke<boolean>("cancel_analyze"),
  getAnalyzeElevationStatus: (path: string) =>
    invoke<AnalyzeElevationStatusDto>("get_analyze_elevation_status", { path }),
  setUacPromptDismissed: (dismissed: boolean) =>
    invoke<void>("set_uac_prompt_dismissed", { dismissed }),
  relaunchElevatedForScan: (path: string) =>
    invoke<boolean>("relaunch_elevated_for_scan", { path }),
  getInitialScanPath: () => invoke<string | null>("get_initial_scan_path"),
  trashAnalyzerPath: (path: string) => invoke<void>("trash_analyzer_path", { path }),
  deleteAnalyzerPath: (path: string) => invoke<number>("delete_analyzer_path", { path }),
  readDotHidden: (dir: string) => invoke<string[]>("read_dot_hidden", { dir }),
  getEntryMetadata: (path: string) =>
    invoke<EntryMetadataDto>("get_entry_metadata", { path }),
  restoreTrashedPaths: (paths: string[]) =>
    invoke<number>("restore_trashed_paths", { paths }),
  listOpenWithApps: (path: string) =>
    invoke<OpenWithResponse>("list_open_with_apps", { path }),
  openPathWithApp: (path: string, desktopId: string, setDefault: boolean) =>
    invoke<void>("open_path_with_app", { path, desktopId, setDefault }),
  openPathWithCommand: (path: string, program: string, args: string[]) =>
    invoke<void>("open_path_with_command", { path, program, args }),
  revealInFileManager: (path: string) =>
    invoke<void>("reveal_in_file_manager", { path }),
  openTerminalHere: (path: string) =>
    invoke<void>("open_terminal_here", { path }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  listApps: (scope: string) => invoke<InstalledApp[]>("list_apps", { scope }),
  appAction: (action: "clean_cache" | "clean_storage" | "uninstall", pkg: string) =>
    invoke<string>("app_action", { action, pkg }),
  getPlatform: () => invoke<"linux" | "windows" | "android">("get_platform"),
  androidHasAllFilesAccess: () => invoke<boolean>("android_has_all_files_access"),
  androidRequestAllFilesAccess: () => invoke<void>("android_request_all_files_access"),
  androidGetStorageSummary: () =>
    invoke<{
      totalBytes: number;
      usedBytes: number;
      freeBytes: number;
      externalVolumes: {
        name: string;
        path: string | null;
        totalBytes: number | null;
        freeBytes: number | null;
        isRemovable: boolean;
      }[];
    }>("android_get_storage_summary"),
  androidOpenFile: (path: string) => invoke<void>("android_open_file", { path }),
  androidShareFile: (path: string) => invoke<void>("android_share_file", { path }),
  androidScanJunk: () => invoke<AndroidJunkReport>("android_scan_junk"),
  androidScanDuplicates: (minSizeBytes?: number) =>
    invoke<AndroidDuplicateReport>("android_scan_duplicates", {
      minSizeBytes: minSizeBytes ?? null,
    }),
  androidCancelCleanupScan: () => invoke<boolean>("android_cancel_cleanup_scan"),
  androidDeletePaths: (paths: string[]) =>
    invoke<AndroidDeleteResult>("android_delete_paths", { paths }),
  androidHasUsageStatsAccess: () => invoke<boolean>("android_has_usage_stats_access"),
  androidRequestUsageStatsAccess: () => invoke<void>("android_request_usage_stats_access"),
  androidGetTopAppCaches: (limit: number) =>
    invoke<AndroidAppCachesResponse>("android_get_top_app_caches", { limit }),
  androidOpenAppInfo: (packageName: string) =>
    invoke<void>("android_open_app_info", { packageName }),
  androidGetAppIcon: (packageName: string) =>
    invoke<string | null>("android_get_app_icon", { packageName }),
  androidGetApkIcon: (path: string) =>
    invoke<string | null>("android_get_apk_icon", { path }),
  androidGetMediaThumbnail: (path: string, isVideo: boolean) =>
    invoke<string | null>("android_get_media_thumbnail", { path, isVideo }),
  androidGetRecentFiles: (limit?: number) =>
    invoke<AndroidRecentFile[]>("android_get_recent_files", { limit: limit ?? 20 }),
  androidLoadScanSnapshot: () => invoke<ScanReport | null>("android_load_scan_snapshot"),
  androidGetMediaStoreOverview: (limit?: number) =>
    invoke<import("../android/androidHelpers").AndroidMediaStoreOverview | null>(
      "android_get_media_store_overview",
      { limit: limit ?? 20 },
    ),
  getCachedUpdateStatus: () => invoke<UpdateCheckResult>("get_cached_update_status"),
  checkForUpdates: (force: boolean) => invoke<UpdateCheckResult>("check_for_updates", { force }),
  openReleasePage: (url: string) => invoke<void>("open_release_page", { url }),
  readSystemThemeSeed: () => invoke<string | null>("read_system_theme_seed"),
  readSystemThemeInfo: () => invoke<ThemeSeedInfo | null>("read_system_theme_info"),
  getDesktopRecentFiles: (limit?: number) =>
    invoke<import("./types").DesktopRecentFile[]>("get_desktop_recent_files", {
      limit: limit ?? 20,
    }),
  getDesktopMediaThumbnail: (path: string, isVideo: boolean) =>
    invoke<string | null>("get_desktop_media_thumbnail", { path, isVideo }),
  getDesktopFileIcon: (path: string) =>
    invoke<string | null>("get_desktop_file_icon", { path }),
  getDesktopAppIcon: (appId: string, desktopFiles: string[]) =>
    invoke<string | null>("get_desktop_app_icon", { appId, desktopFiles }),
  openPathDefault: (path: string) => invoke<void>("open_path_default", { path }),
  submitPolkitAuth: (requestId: number, password: string | null) =>
    invoke<boolean>("submit_polkit_auth", { requestId, password }),

  onAnalyzeProgress: (cb: (ev: AnalyzeProgressEvent) => void): Promise<UnlistenFn> =>
    listen<AnalyzeProgressEvent>("analyze-progress", (e) => cb(e.payload)),
  onCleanupProgress: (cb: (ev: CleanupProgressEvent) => void): Promise<UnlistenFn> =>
    listen<CleanupProgressEvent>("cleanup-progress", (e) => cb(e.payload)),
  onPolkitAuthPrompt: (cb: (ev: PolkitAuthPromptEvent) => void): Promise<UnlistenFn> =>
    listen<PolkitAuthPromptEvent>("polkit-auth-prompt", (e) => cb(e.payload)),
  onPolkitAuthClosed: (cb: (requestId: number) => void): Promise<UnlistenFn> =>
    listen<number>("polkit-auth-closed", (e) => cb(e.payload)),
};

export function formatBytesIec(bytes: number): string {
  const KIB = 1024;
  const MIB = KIB * 1024;
  const GIB = MIB * 1024;
  const TIB = GIB * 1024;
  if (bytes >= TIB) return `${(bytes / TIB).toFixed(1)} TiB`;
  if (bytes >= GIB) return `${(bytes / GIB).toFixed(1)} GiB`;
  if (bytes >= MIB) return `${Math.round(bytes / MIB)} MiB`;
  if (bytes >= KIB) return `${Math.round(bytes / KIB)} KiB`;
  return `${bytes} B`;
}
