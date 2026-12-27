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

pub fn share_file<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<(), String> {
    let bridge = app
        .try_state::<AndroidBridge<R>>()
        .ok_or_else(|| "Android bridge plugin unavailable".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<()>("shareFile", PathPayload { path })
        .map_err(|e| e.to_string())
}
