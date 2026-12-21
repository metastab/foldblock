#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("win_scan_bench is Windows-only");
}

#[cfg(target_os = "windows")]
fn main() {
    use std::path::PathBuf;
    use std::time::Instant;

    use storage_core::analyzer::windows_mft::{try_scan_mft, MftAttempt};
    use storage_core::analyzer::windows_usn::{try_enum_usn_data, UsnAttempt};
    use storage_core::analyzer::windows_walker::{
        scan_directory_windows, WalkerConfig, WalkerStrategy,
    };
    use storage_core::analyzer::{scan_path, ScanOptions};

    let args: Vec<String> = std::env::args().collect();
    let target = args
        .get(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let filter = args.get(2).map(String::as_str).unwrap_or("all");

    let clean = storage_core::windows::strip_windows_verbatim_prefix(
        &std::fs::canonicalize(&target).expect("canonicalize target"),
    );
    let root_name = clean
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| clean.to_string_lossy().into_owned());

    let peak_rss_mb = || -> f64 {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        #[link(name = "psapi")]
        extern "system" {
            fn GetProcessMemoryInfo(
                process: isize,
                ppsmem_counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let mut pmc: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
        pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        let ok = unsafe { GetProcessMemoryInfo(-1isize, &mut pmc, pmc.cb) };
        if ok != 0 {
            pmc.peak_working_set_size as f64 / (1024.0 * 1024.0)
        } else {
            0.0
        }
    };

    let print_header = || {
        println!(
            "{:<30} {:>8} {:>8} {:>8} {:>9} {:>10} {:>8} {:>15} {:>15} {:>6}",
            "CANDIDATE",
            "ENUM_MS",
            "MAT_MS",
            "TOT_MS",
            "FILES",
            "FILES/SEC",
            "RSS_MB",
            "ALLOC_BYTES",
            "APP_BYTES",
            "SKIP"
        );
    };

    print_header();

    if filter == "baseline" || filter == "all_with_baseline" {
        let t = Instant::now();
        let rep = scan_path(&ScanOptions {
            root: clean.clone(),
            one_file_system: true,
            apparent_size: false,
            excludes: Vec::new(),
            follow_symlinks: false,
        })
        .expect("baseline scan");
        let ms = t.elapsed().as_millis() as u64;
        let fps = (rep.tree.file_count as f64 / (ms.max(1) as f64 / 1000.0)) as u64;
        println!(
            "{:<30} {:>8} {:>8} {:>8} {:>9} {:>10} {:>8.1} {:>15} {:>15} {:>6}",
            "jwalk_baseline",
            "-",
            "-",
            ms,
            rep.tree.file_count,
            fps,
            peak_rss_mb(),
            rep.total_scanned_bytes,
            rep.total_apparent_bytes,
            rep.skipped_count
        );
    }

    let run_one = |label: &str, cfg: WalkerConfig| {
        let t = Instant::now();
        let out = scan_directory_windows(&clean, &root_name, 0, None, false, cfg, None)
            .expect("walker scan");
        let tot = t.elapsed().as_millis() as u64;
        let files = out.stats.tree.file_count;
        let fps = (files as f64 / (tot.max(1) as f64 / 1000.0)) as u64;
        println!(
            "{:<30} {:>8} {:>8} {:>8} {:>9} {:>10} {:>8.1} {:>15} {:>15} {:>6}",
            label,
            out.enum_ms,
            out.materialize_ms,
            tot,
            files,
            fps,
            peak_rss_mb(),
            out.stats.tree.allocated_bytes,
            out.stats.tree.apparent_bytes,
            out.stats.skipped_count
        );
        drop(out);
    };

    match filter {
        "single" => {
            let strat_name = args.get(3).map(String::as_str).unwrap_or("nt_rel_dir");
            let threads: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(16);
            let buf_kb: usize = args.get(5).and_then(|s| s.parse().ok()).unwrap_or(256);
            let trust_alloc: bool = args
                .get(6)
                .map(|s| s != "false" && s != "0")
                .unwrap_or(true);
            let strategy = match strat_name {
                "find_first_basic" => WalkerStrategy::FindFirstBasic,
                "handle_ex_full" => WalkerStrategy::HandleExFileFull,
                "nt_direct_dir" => WalkerStrategy::NtDirectDir,
                "nt_rel_dir" => WalkerStrategy::NtRelativeDir,
                "nt_rel_full" => WalkerStrategy::NtRelativeFull,
                "nt_rel_id_both" => WalkerStrategy::NtRelativeIdBoth,
                "nt_rel_id_extd" => WalkerStrategy::NtRelativeIdExtd,
                other => panic!("unknown strategy: {other}"),
            };
            let label = format!(
                "{strat_name}_t{threads}_b{buf_kb}k{}",
                if trust_alloc { "" } else { "_gcs" }
            );
            run_one(
                &label,
                WalkerConfig {
                    strategy,
                    num_threads: threads,
                    dir_buf_bytes: buf_kb * 1024,
                    trust_allocation_size: trust_alloc,
                },
            );
        }
        "mft" => match try_scan_mft(&clean, &root_name, None, false, None).expect("mft") {
            MftAttempt::Ok {
                stats,
                read_parse_ms,
                materialize_ms,
                mft_bytes_read,
                records_seen,
            } => {
                let tot = read_parse_ms + materialize_ms;
                let fps = (stats.tree.file_count as f64 / (tot.max(1) as f64 / 1000.0)) as u64;
                println!(
                    "{:<30} {:>8} {:>8} {:>8} {:>9} {:>10} {:>8.1} {:>15} {:>15} {:>6}",
                    "ntfs_mft_raw",
                    read_parse_ms,
                    materialize_ms,
                    tot,
                    stats.tree.file_count,
                    fps,
                    peak_rss_mb(),
                    stats.tree.allocated_bytes,
                    stats.tree.apparent_bytes,
                    stats.skipped_count
                );
                println!("MFT details: bytes_read={mft_bytes_read} records_seen={records_seen}");
            }
            MftAttempt::Unavailable(reason) => {
                println!("MFT unavailable: {reason}");
            }
            MftAttempt::Cancelled => println!("MFT cancelled"),
        },
        "usn" => match try_enum_usn_data(&clean) {
            UsnAttempt::Ok(s) => {
                println!(
                    "USN enum ok: entries={} dirs={} files={} hidden={} system={} reparse={} elapsed_ms={} journal_id={} next_usn={}",
                    s.entry_count, s.dir_count, s.file_count, s.hidden_count, s.system_count, s.reparse_count, s.elapsed_ms, s.journal_id, s.next_usn
                );
            }
            UsnAttempt::Unavailable(reason) => {
                println!("USN unavailable: {reason}");
            }
        },
        _ => {
            for strat in [
                WalkerStrategy::FindFirstBasic,
                WalkerStrategy::HandleExFileFull,
                WalkerStrategy::NtDirectDir,
                WalkerStrategy::NtRelativeDir,
                WalkerStrategy::NtRelativeFull,
                WalkerStrategy::NtRelativeIdBoth,
                WalkerStrategy::NtRelativeIdExtd,
            ] {
                run_one(
                    &format!("{}_t16_b256k", strat.as_str()),
                    WalkerConfig {
                        strategy: strat,
                        num_threads: 16,
                        dir_buf_bytes: 256 * 1024,
                        trust_allocation_size: true,
                    },
                );
            }
        }
    }
}
