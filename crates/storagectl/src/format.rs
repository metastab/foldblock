use storage_core::analyzer::{render_usage_bar, AnalyzeExtReport, AnalyzeListReport};
use storage_core::apps::InstalledApp;
use storage_core::error::StorageError;
use storage_core::lsblk::flatten_devices;
use storage_core::model::{
    format_bytes_iec, ActionPlan, BlockDevice, BtrfsSummary, CleanupExecutionResult, JsonEnvelope,
    SmartHealth, SnapperSnapshot, StorageSnapshot, WaybarOutput,
};

pub fn print_json<T: serde::Serialize>(data: &T) {
    let envelope = JsonEnvelope::new(data);
    if let Ok(s) = serde_json::to_string_pretty(&envelope) {
        println!("{s}");
    }
}

pub fn print_waybar(waybar: &WaybarOutput) {
    if let Ok(s) = serde_json::to_string(waybar) {
        println!("{s}");
    }
}

pub fn print_error(err: &StorageError, json: bool) {
    if json {
        let env = err.to_json_envelope();
        if let Ok(s) = serde_json::to_string(&env) {
            eprintln!("{s}");
        }
    } else {
        eprintln!("error [{}]: {err}", err.error_code());
        if matches!(err, StorageError::NoPolkitAgent(_)) {
            eprintln!(
                "hint: no Polkit authentication agent is active. In Hyprland, start `hyprpolkitagent` (e.g. `systemctl --user start hyprpolkitagent`)."
            );
        } else if matches!(err, StorageError::AuthRequired(_)) {
            eprintln!(
                "hint: re-run interactively or pass `--ask-auth` to prompt for authentication."
            );
        }
    }
}

pub fn print_snapshot_human(snap: &StorageSnapshot) {
    println!(
        "Storage Status: {} | Active Jobs: {}",
        snap.overall_severity.as_str().to_uppercase(),
        snap.active_jobs
    );
    println!(
        "{:<18} {:<8} {:>10} {:>10} {:>10} {:>6} {:>7}  {:<10} SUBVOL",
        "MOUNT", "FS", "USED", "AVAIL", "TOTAL", "USE%", "INODE%", "STATE"
    );
    for m in &snap.mounts {
        let inode_pct = if m.total_inodes > 0 {
            format!(
                "{:>5.1}%",
                (m.used_inodes as f64 / m.total_inodes as f64) * 100.0
            )
        } else {
            "   -  ".to_string()
        };
        println!(
            "{:<18} {:<8} {:>10} {:>10} {:>10} {:>5.1}% {:>7}  {:<10} {}",
            truncate(&m.mount_point, 18),
            m.fs_type,
            format_bytes_iec(m.used_bytes),
            format_bytes_iec(m.available_bytes),
            format_bytes_iec(m.total_bytes),
            m.used_percent,
            inode_pct,
            m.severity.as_str(),
            m.subvolume.as_deref().unwrap_or("-")
        );
    }
    if !snap.alerts.is_empty() {
        println!("\nAlerts:");
        for a in &snap.alerts {
            println!("  [{}] {}", a.severity.as_str().to_uppercase(), a.message);
        }
    }
}

pub fn print_analyze_list_human(report: &AnalyzeListReport, apparent_size: bool) {
    let fs_label = report.fs_type.as_deref().unwrap_or("unknown");
    let boundary = if report.one_file_system {
        "one-file-system"
    } else {
        "cross-filesystems"
    };
    println!(
        "Target: {} ({fs_label}, {boundary}, backend: {}, {:.2}s)",
        report.root,
        report.scan_backend.to_ascii_uppercase(),
        report.elapsed_ms as f64 / 1000.0
    );
    let scanned_display = if apparent_size {
        report.total_apparent_bytes
    } else {
        report.total_scanned_bytes
    };
    let size_kind = if apparent_size {
        "Apparent Scanned"
    } else {
        "Scanned"
    };
    match (report.fs_used_bytes, report.unaccounted_bytes) {
        (Some(used), Some(unacc)) => println!(
            "{size_kind}: {} | FS Used: {} | Unaccounted (snapshots/perms/reserved): {}",
            format_bytes_iec(scanned_display),
            format_bytes_iec(used),
            format_bytes_iec(unacc)
        ),
        _ => println!(
            "{size_kind}: {} (Apparent: {})",
            format_bytes_iec(report.total_scanned_bytes),
            format_bytes_iec(report.total_apparent_bytes)
        ),
    }
    println!();
    println!(
        "  {:<10} {:>6} {:>7}  {:<4}  {:<22} NAME",
        "SIZE", "%", "ITEMS", "TYPE", "USAGE"
    );
    for e in &report.entries {
        let bar = render_usage_bar(e.percentage, 20);
        let kind = if e.is_dir { "dir" } else { "file" };
        let display_name = if e.is_dir && !e.name.ends_with('/') {
            format!("{}/", e.name)
        } else {
            e.name.clone()
        };
        let root_trim = report.root.trim_end_matches(['/', '\\']);
        let sep = if report.root.contains('\\') {
            '\\'
        } else {
            '/'
        };
        let label = if report.entries.len() > 1 && e.path != format!("{root_trim}{sep}{}", e.name) {
            // In flat/deep queries show full relative path
            e.path
                .strip_prefix(root_trim)
                .map(|s| s.trim_start_matches(['/', '\\']).to_string())
                .unwrap_or(display_name)
        } else {
            display_name
        };
        println!(
            "  {:>10} {:>5.1}% {:>7}  {:<4}  {}  {}",
            format_bytes_iec(e.size_bytes),
            e.percentage,
            e.file_count,
            kind,
            bar,
            label
        );
    }
    if report.skipped_count > 0 {
        println!(
            "\nNote: {} entries skipped due to permissions.",
            report.skipped_count
        );
    }
}

pub fn print_analyze_ext_human(report: &AnalyzeExtReport, apparent_size: bool) {
    let fs_label = report.fs_type.as_deref().unwrap_or("unknown");
    let boundary = if report.one_file_system {
        "one-file-system"
    } else {
        "cross-filesystems"
    };
    println!(
        "Target: {} ({fs_label}, {boundary}, backend: {}, {:.2}s)",
        report.root,
        report.scan_backend.to_ascii_uppercase(),
        report.elapsed_ms as f64 / 1000.0
    );
    println!(
        "Scanned: {} (Apparent: {})",
        format_bytes_iec(report.total_scanned_bytes),
        format_bytes_iec(report.total_apparent_bytes)
    );
    println!();
    println!(
        "  {:<10} {:>6} {:>7}  {:<22} EXT",
        "SIZE", "%", "FILES", "USAGE"
    );
    for ext in &report.extensions {
        let bytes = if apparent_size {
            ext.apparent_bytes
        } else {
            ext.total_bytes
        };
        let bar = render_usage_bar(ext.percentage, 20);
        println!(
            "  {:>10} {:>5.1}% {:>7}  {}  {}",
            format_bytes_iec(bytes),
            ext.percentage,
            ext.file_count,
            bar,
            ext.extension
        );
    }
    if report.skipped_count > 0 {
        println!(
            "\nNote: {} entries skipped due to permissions.",
            report.skipped_count
        );
    }
}

pub fn print_devices_human(devices: &[BlockDevice]) {
    println!(
        "{:<18} {:<7} {:<11} {:>10} {:<5} {:<24} MOUNTPOINTS",
        "PATH", "TYPE", "FSTYPE", "SIZE", "RM", "LABEL/MODEL"
    );
    for d in flatten_devices(devices) {
        let size = d
            .size
            .map(format_bytes_iec)
            .unwrap_or_else(|| "-".to_string());
        let label_or_model = d.label.as_deref().or(d.model.as_deref()).unwrap_or("-");
        let mps = if d.mountpoints.is_empty() {
            "-".to_string()
        } else {
            d.mountpoints.join(",")
        };
        println!(
            "{:<18} {:<7} {:<11} {:>10} {:<5} {:<24} {}",
            truncate(&d.path, 18),
            d.dev_type,
            d.fstype.as_deref().unwrap_or("-"),
            size,
            if d.rm { "yes" } else { "no" },
            truncate(label_or_model, 24),
            mps
        );
    }
}

pub fn print_smart_human(s: &SmartHealth) {
    println!(
        "Device: {} ({})",
        s.device,
        s.model_name.as_deref().unwrap_or("unknown model")
    );
    println!(
        "Health: {} | Protocol: {} | Temp: {} | Power-On: {}",
        if s.passed { "PASSED" } else { "FAILED" },
        s.protocol.as_deref().unwrap_or("-"),
        s.temperature_celsius
            .map(|t| format!("{t}°C"))
            .unwrap_or_else(|| "-".into()),
        s.power_on_hours
            .map(|h| format!("{h} h"))
            .unwrap_or_else(|| "-".into()),
    );
    if let Some(wear) = s.wear_level_remaining_pct {
        println!("Endurance Remaining: {wear}%");
    }
    if let Some(err) = s.media_errors {
        println!("Media Errors: {err}");
    }
    for w in &s.warnings {
        println!("  WARNING: {w}");
    }
}

pub fn print_btrfs_usage_human(summary: &BtrfsSummary) {
    println!("Btrfs Mount: {}", summary.mount_point);
    if let Some(u) = &summary.usage {
        println!(
            "  Device size: {} | Allocated: {} | Unallocated: {}",
            format_bytes_iec(u.device_size_bytes),
            format_bytes_iec(u.device_allocated_bytes),
            format_bytes_iec(u.device_unallocated_bytes),
        );
        println!(
            "  Used: {} | Est. Free: {}",
            format_bytes_iec(u.used_bytes),
            format_bytes_iec(u.free_estimated_bytes),
        );
        for p in &u.profiles {
            println!(
                "  {:<10} {:<8} Size: {:>10}  Used: {:>10}",
                p.category,
                p.profile,
                format_bytes_iec(p.size_bytes),
                format_bytes_iec(p.used_bytes)
            );
        }
    }
    if let Some(c) = &summary.compsize {
        println!(
            "  Compression (compsize): {:.1}% ratio | Disk: {} | Uncompressed: {}",
            c.total_ratio_pct,
            format_bytes_iec(c.disk_usage_bytes),
            format_bytes_iec(c.uncompressed_bytes)
        );
    }
}

pub fn print_btrfs_subvols_human(summary: &BtrfsSummary) {
    println!("Btrfs Subvolumes on {}:", summary.mount_point);
    println!("{:<8} {:<8} {:<18} PATH", "ID", "TOP", "ROLE");
    for sv in &summary.subvolumes {
        println!(
            "{:<8} {:<8} {:<18} {}",
            sv.id,
            sv.top_level,
            sv.cachyos_role.as_deref().unwrap_or("-"),
            sv.path
        );
    }
}

pub fn print_snapshots_human(snaps: &[SnapperSnapshot]) {
    println!(
        "{:<10} {:<6} {:<7} {:<5} {:<20} {:<8} DESCRIPTION",
        "CONFIG", "ID", "TYPE", "PRE", "DATE", "PACMAN"
    );
    for s in snaps {
        println!(
            "{:<10} {:<6} {:<7} {:<5} {:<20} {:<8} {}",
            s.config,
            s.number,
            s.snap_type,
            s.pre_number
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".into()),
            truncate(&s.date, 20),
            if s.is_pacman_hook { "yes" } else { "no" },
            s.description
        );
    }
}

pub fn print_plan_human(plan: &ActionPlan) {
    println!("Cleanup Action Plan");
    println!("  Plan Digest: {}", plan.plan_digest);
    println!(
        "  Total Reclaimable: {} | Items: {} | Keep Versions: {}",
        format_bytes_iec(plan.total_reclaimable_bytes),
        plan.items.len(),
        plan.keep_versions
    );
    println!(
        "{:<10} {:<8} {:>10} {:<6}  {:<30} DESCRIPTION",
        "TARGET", "RISK", "RECLAIM", "ROOT", "PATH"
    );
    for item in &plan.items {
        println!(
            "{:<10} {:<8?} {:>10} {:<6}  {:<30} {}",
            item.target.as_str(),
            item.risk_tier,
            format_bytes_iec(item.reclaimable_bytes),
            if item.requires_root { "yes" } else { "no" },
            truncate(&item.path, 30),
            item.description
        );
    }
    println!(
        "\nTo apply this plan:\n  storagectl clean apply --plan {} --yes",
        plan.plan_digest
    );
}

pub fn print_cleanup_result_human(res: &CleanupExecutionResult) {
    println!(
        "Cleanup complete (plan {}): {} item(s) executed, ~{} reclaimed.",
        res.plan_digest,
        res.executed_items,
        format_bytes_iec(res.reclaimed_bytes_estimated)
    );
    for m in &res.messages {
        println!("  - {m}");
    }
}

pub fn print_apps_human(apps: &[&InstalledApp]) {
    println!(
        "{:<24} {:<8} {:<16} {:>9} {:>9} {:>9} {:>9}  PROT",
        "NAME", "SOURCE", "VERSION", "SYSTEM", "CACHE", "STORAGE", "TOTAL"
    );
    for app in apps {
        println!(
            "{:<24} {:<8} {:<16} {:>9} {:>9} {:>9} {:>9}  {}",
            truncate(&app.name, 24),
            app.source.as_str(),
            truncate(&app.version, 16),
            format_bytes_iec(app.system_bytes),
            format_bytes_iec(app.cache_bytes),
            format_bytes_iec(app.storage_bytes),
            format_bytes_iec(app.total_bytes),
            if app.is_protected { "yes" } else { "no" }
        );
    }
}

pub fn print_app_info_human(app: &InstalledApp) {
    println!(
        "{} ({}, source: {}, version: {})",
        app.name,
        app.package_name.as_deref().unwrap_or("local"),
        app.source.as_str(),
        app.version
    );
    if !app.description.is_empty() {
        println!("Description: {}", app.description);
    }
    println!(
        "Sizes: System {} | Cache {} | Storage {} | Total {}",
        format_bytes_iec(app.system_bytes),
        format_bytes_iec(app.cache_bytes),
        format_bytes_iec(app.storage_bytes),
        format_bytes_iec(app.total_bytes)
    );
    if app.is_protected {
        println!("Protected: yes (core system package — cannot be uninstalled)");
    }
    if !app.desktop_files.is_empty() {
        println!("Desktop entries: {}", app.desktop_files.join(", "));
    }
    if !app.cache_paths.is_empty() {
        println!("Cache paths:");
        for p in &app.cache_paths {
            println!("  - {} ({})", p.path, format_bytes_iec(p.size_bytes));
        }
    }
    if !app.storage_paths.is_empty() {
        println!("App storage paths:");
        for p in &app.storage_paths {
            println!(
                "  - [{}] {} ({})",
                p.kind.as_str(),
                p.path,
                format_bytes_iec(p.size_bytes)
            );
        }
    }
    if !app.local_artifact_paths.is_empty() {
        println!("Local artifacts:");
        for p in &app.local_artifact_paths {
            println!(
                "  - [{}] {} ({})",
                p.kind.as_str(),
                p.path,
                format_bytes_iec(p.size_bytes)
            );
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else if max_chars > 1 {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    } else {
        s.chars().take(max_chars).collect()
    }
}
