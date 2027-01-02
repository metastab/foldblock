#[cfg(target_os = "android")]
mod android_plugin;
mod commands;
mod desktop;
#[cfg(not(target_os = "android"))]
mod desktop_media;
#[cfg(target_os = "linux")]
mod polkit_agent;

use commands::GuiState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());

    #[cfg(target_os = "android")]
    let builder = builder.plugin(android_plugin::init());

    builder
        .manage(GuiState::default())
        .invoke_handler(tauri::generate_handler![
            commands::get_overview,
            commands::list_devices,
            commands::get_device_sysfs,
            commands::read_device_smart,
            commands::device_action,
            commands::get_btrfs_status,
            commands::btrfs_action,
            commands::scan_cleanup,
            commands::execute_cleanup,
            commands::start_analyze,
            commands::cancel_analyze,
            commands::get_analyze_elevation_status,
            commands::set_uac_prompt_dismissed,
            commands::relaunch_elevated_for_scan,
            commands::get_initial_scan_path,
            commands::trash_analyzer_path,
            commands::delete_analyzer_path,
            commands::read_dot_hidden,
            commands::get_entry_metadata,
            commands::restore_trashed_paths,
            commands::list_open_with_apps,
            commands::open_path_with_app,
            commands::open_path_with_command,
            commands::reveal_in_file_manager,
            commands::open_terminal_here,
            commands::copy_text,
            commands::list_apps,
            commands::app_action,
            commands::read_system_theme_seed,
            commands::read_system_theme_info,
            commands::submit_polkit_auth,
            commands::get_platform,
            commands::get_cached_update_status,
            commands::check_for_updates,
            commands::open_release_page,
            commands::android_has_all_files_access,
            commands::android_request_all_files_access,
            commands::android_get_storage_summary,
            commands::android_open_file,
            commands::android_share_file,
            commands::android_scan_junk,
            commands::android_scan_duplicates,
            commands::android_cancel_cleanup_scan,
            commands::android_delete_paths,
            commands::android_has_usage_stats_access,
            commands::android_request_usage_stats_access,
            commands::android_get_top_app_caches,
            commands::android_open_app_info,
            commands::android_get_app_icon,
            commands::android_get_apk_icon,
            commands::android_get_media_thumbnail,
            commands::android_get_recent_files,
            commands::android_load_scan_snapshot,
            commands::android_get_media_store_overview,
            commands::get_desktop_recent_files,
            commands::get_desktop_media_thumbnail,
            commands::get_desktop_file_icon,
            commands::get_desktop_app_icon,
            commands::open_path_default,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Foldblock");
}
