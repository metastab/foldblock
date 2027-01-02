use serde::{Deserialize, Serialize};
use tauri::{
    plugin::{Builder, PluginHandle, TauriPlugin},
    AppHandle, Manager, Runtime,
};

pub const ANDROID_PLUGIN_PACKAGE: &str = "org.foldblock.App";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidExternalVolume {
    pub name: String,
    pub path: Option<String>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    pub is_removable: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidStorageSummary {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    #[serde(default)]
    pub external_volumes: Vec<AndroidExternalVolume>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllFilesResponse {
    granted: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PathPayload<'a> {
    path: &'a str,
}

pub struct AndroidBridge<R: Runtime>(PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("foldblock-android")
        .setup(|app, api| {
            let handle =
                api.register_android_plugin(ANDROID_PLUGIN_PACKAGE, "FoldblockBridgePlugin")?;
            app.manage(AndroidBridge(handle));
            Ok(())
        })
        .build()
}

pub fn has_all_files_access<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: AllFilesResponse = bridge
        .0
        .run_mobile_plugin("hasAllFilesAccess", ())
        .map_err(|e| e.to_string())?;
    Ok(resp.granted)
}

pub fn request_all_files_access<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("requestAllFilesAccess", ())
        .map_err(|e| e.to_string())
}

pub fn get_storage_summary<R: Runtime>(
    app: &AppHandle<R>,
) -> Result<AndroidStorageSummary, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<AndroidStorageSummary>("getStorageSummary", ())
        .map_err(|e| e.to_string())
}

pub fn open_file<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("openFile", PathPayload { path })
        .map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidApkInspectionItem {
    pub path: String,
    pub package_name: String,
    pub version_code: i64,
    pub installed_version_code: Option<i64>,
    pub status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InspectApksResponse {
    #[serde(default)]
    items: Vec<AndroidApkInspectionItem>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotifyMediaResponse {
    #[serde(default)]
    notified: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAppCacheEntry {
    pub package_name: String,
    pub app_name: String,
    pub cache_bytes: u64,
    pub data_bytes: u64,
    pub app_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidAppCachesResponse {
    #[serde(default)]
    pub apps: Vec<AndroidAppCacheEntry>,
    pub has_usage_stats: bool,
    pub stats_supported: bool,
    pub total_apps: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PathsPayload<'a> {
    paths: &'a [String],
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LimitPayload {
    limit: i32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PackagePayload<'a> {
    package_name: &'a str,
}

pub fn share_file<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("shareFile", PathPayload { path })
        .map_err(|e| e.to_string())
}

pub fn notify_media_deleted<R: Runtime>(
    app: &AppHandle<R>,
    paths: &[String],
) -> Result<usize, String> {
    if paths.is_empty() {
        return Ok(0);
    }
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: NotifyMediaResponse = bridge
        .0
        .run_mobile_plugin("notifyMediaDeleted", PathsPayload { paths })
        .map_err(|e| e.to_string())?;
    Ok(resp.notified)
}

pub fn inspect_apks<R: Runtime>(
    app: &AppHandle<R>,
    paths: &[String],
) -> Result<Vec<AndroidApkInspectionItem>, String> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: InspectApksResponse = bridge
        .0
        .run_mobile_plugin("inspectApks", PathsPayload { paths })
        .map_err(|e| e.to_string())?;
    Ok(resp.items)
}

pub fn has_usage_stats_access<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: AllFilesResponse = bridge
        .0
        .run_mobile_plugin("hasUsageStatsAccess", ())
        .map_err(|e| e.to_string())?;
    Ok(resp.granted)
}

pub fn request_usage_stats_access<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("requestUsageStatsAccess", ())
        .map_err(|e| e.to_string())
}

pub fn get_top_app_caches<R: Runtime>(
    app: &AppHandle<R>,
    limit: i32,
) -> Result<AndroidAppCachesResponse, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<AndroidAppCachesResponse>("getTopAppCaches", LimitPayload { limit })
        .map_err(|e| e.to_string())
}

pub fn open_app_info<R: Runtime>(app: &AppHandle<R>, package_name: &str) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("openAppInfo", PackagePayload { package_name })
        .map_err(|e| e.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseCheckPayload<'a> {
    current_version: &'a str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseJsonResponse {
    json: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UrlPayload<'a> {
    url: &'a str,
}

pub fn fetch_latest_release_json<R: Runtime>(
    app: &AppHandle<R>,
    current_version: &str,
) -> Result<String, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: ReleaseJsonResponse = bridge
        .0
        .run_mobile_plugin(
            "fetchLatestReleaseJson",
            ReleaseCheckPayload { current_version },
        )
        .map_err(|e| e.to_string())?;
    Ok(resp.json)
}

pub fn open_external_url<R: Runtime>(app: &AppHandle<R>, url: &str) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("openExternalUrl", UrlPayload { url })
        .map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DataUriResponse {
    #[serde(default)]
    data_uri: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThumbnailPayload<'a> {
    path: &'a str,
    is_video: bool,
}

pub fn get_app_icon<R: Runtime>(
    app: &AppHandle<R>,
    package_name: &str,
) -> Result<Option<String>, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: DataUriResponse = bridge
        .0
        .run_mobile_plugin("getAppIcon", PackagePayload { package_name })
        .map_err(|e| e.to_string())?;
    Ok(resp.data_uri)
}

pub fn get_apk_icon<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<Option<String>, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: DataUriResponse = bridge
        .0
        .run_mobile_plugin("getApkIcon", PathPayload { path })
        .map_err(|e| e.to_string())?;
    Ok(resp.data_uri)
}

pub fn get_media_thumbnail<R: Runtime>(
    app: &AppHandle<R>,
    path: &str,
    is_video: bool,
) -> Result<Option<String>, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    let resp: DataUriResponse = bridge
        .0
        .run_mobile_plugin("getMediaThumbnail", ThumbnailPayload { path, is_video })
        .map_err(|e| e.to_string())?;
    Ok(resp.data_uri)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidMediaStoreRecentItem {
    pub path: String,
    pub name: String,
    pub parent_folder: String,
    pub size_bytes: u64,
    pub modified_epoch_ms: u64,
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidMediaStoreCategoryStat {
    pub bytes: u64,
    pub count: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidMediaStoreCategories {
    pub downloads: AndroidMediaStoreCategoryStat,
    pub images: AndroidMediaStoreCategoryStat,
    pub videos: AndroidMediaStoreCategoryStat,
    pub audio: AndroidMediaStoreCategoryStat,
    pub documents: AndroidMediaStoreCategoryStat,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidMediaStoreOverview {
    #[serde(default)]
    pub recent_files: Vec<AndroidMediaStoreRecentItem>,
    #[serde(default)]
    pub categories: AndroidMediaStoreCategories,
    #[serde(default)]
    pub queried_at_ms: u64,
}

pub fn get_media_store_overview<R: Runtime>(
    app: &AppHandle<R>,
    limit: i32,
) -> Result<AndroidMediaStoreOverview, String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<AndroidMediaStoreOverview>(
            "getMediaStoreOverview",
            LimitPayload { limit },
        )
        .map_err(|e| e.to_string())
}
