mod client;
mod format;
mod tui;

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::Command;

use clap::{Args, CommandFactory, Parser, Subcommand, ValueEnum};
use clap_complete::{generate, Shell};
use crossterm::event::{self, Event, KeyCode};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use storage_core::analyzer::{
    compute_extensions, query_entries, AnalyzeExtReport, AnalyzeListReport, AnalyzeQuery,
    AnalyzeSort, EntryTypeFilter, ScanMode, ScanOptions,
};
use storage_core::apps::{
    filter_apps, is_protected_package, sort_apps, AppFilterMode, AppSortMode,
};
use storage_core::btrfs::parse_human_or_bytes;
use storage_core::error::{Result, StorageError};
use storage_core::model::{format_bytes_iec, CleanupTargetKind};
use storage_core::update_check::{
    check_for_updates, is_valid_release_url, open_url_in_browser_detached, UpdateCheckStatus,
    GITHUB_RELEASES_LATEST_WEB_URL,
};

/// Direct multicall entrypoint when invoked as `foldblock-tui`.
#[derive(Debug, Parser)]
#[command(
    name = "foldblock-tui",
    version,
    about = "Interactive terminal storage manager UI for Foldblock"
)]
struct TuiCli {
    /// Bypass storaged-user Unix socket and query local unprivileged sources directly
    #[arg(long)]
    no_daemon: bool,
}

#[derive(Debug, Parser)]
#[command(
    name = "storagectl",
    version,
    about = "Privilege-separated storage manager for Arch/CachyOS and Hyprland"
)]
struct Cli {
    /// Emit structured JSON wrapped in {"schema_version": 1, "data": ...}
    #[arg(long, global = true)]
    json: bool,

    /// Bypass storaged-user Unix socket and query local unprivileged sources directly
    #[arg(long, global = true)]
    no_daemon: bool,

    /// Allow interactive Polkit prompts (defaults to true on TTY, false on non-TTY or Waybar)
    #[arg(
        long,
        global = true,
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = "true"
    )]
    ask_auth: Option<bool>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum StatusFormat {
    Human,
    Json,
    Waybar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum UpdateFormat {
    Human,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CompletionShell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Show overall storage status
    Status {
        #[arg(long, value_enum, default_value_t = StatusFormat::Human)]
        format: StatusFormat,
    },
    /// Inspect and manage block devices via UDisks2 and SMART
    Device {
        #[command(subcommand)]
        action: DeviceCmd,
    },
    /// Btrfs subvolume, usage, scrub, and balance operations
    Btrfs {
        #[command(subcommand)]
        action: BtrfsCmd,
    },
    /// Manage Snapper snapshots
    Snap {
        #[command(subcommand)]
        action: SnapCmd,
    },
    /// Scan and prune pacman, AUR, journal, and shader caches using Plan-then-Commit
    Clean {
        #[command(subcommand)]
        action: CleanCmd,
    },
    /// Inspect and sort directory/file disk usage (WinDirStat-style analyzer)
    #[command(visible_alias = "du")]
    Analyze(AnalyzeArgs),
    /// Inspect and remove installed applications, caches, and app storage
    #[command(visible_alias = "apps")]
    App {
        #[command(subcommand)]
        action: AppCmd,
    },
    /// Check for newer Foldblock releases on GitHub
    Update {
        /// Force a fresh lookup against GitHub Releases (bypassing the 24h cache)
        #[arg(long)]
        check: bool,
        /// Open the GitHub Release page in the default browser
        #[arg(long)]
        open: bool,
        /// Output format (`human` or `json`)
        #[arg(long, value_enum, default_value_t = UpdateFormat::Human)]
        format: UpdateFormat,
    },
    /// Stream real-time events from storaged-user as NDJSON
    Watch,
    /// Generate shell completions
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    /// Launch interactive keyboard-first foldblock-tui dashboard
    Tui,
    /// Launch Foldblock GUI if installed
    Gui,
}

#[derive(Debug, Subcommand)]
enum DeviceCmd {
    /// List block devices
    List {
        #[arg(long)]
        removable: bool,
    },
    /// Read SMART / NVMe health telemetry
    Smart { device_or_uuid: String },
    /// Mount a filesystem via UDisks2
    Mount { uuid_or_path: String },
    /// Unmount a filesystem via UDisks2
    Unmount { uuid_or_path: String },
    /// Unlock a LUKS2 encrypted volume via UDisks2
    Unlock {
        uuid_or_path: String,
        #[arg(long)]
        keyfile: Option<String>,
    },
    /// Lock an unlocked LUKS2 volume via UDisks2
    Lock { uuid_or_path: String },
    /// Unmount and power-off a removable drive via UDisks2
    Eject { uuid_or_path: String },
}

#[derive(Debug, Subcommand)]
enum BtrfsCmd {
    /// Show Btrfs filesystem allocation and compression usage
    Usage {
        #[arg(long, default_value = "/")]
        mount: String,
    },
    /// List Btrfs subvolumes (highlighting CachyOS layout roles)
    Subvolumes {
        #[arg(long, default_value = "/")]
        mount: String,
    },
    /// Manage Btrfs scrub
    Scrub {
        #[command(subcommand)]
        op: BtrfsOpAction,
    },
    /// Manage Btrfs balance
    Balance {
        #[command(subcommand)]
        op: BalanceOpAction,
    },
}

#[derive(Debug, Subcommand)]
enum BtrfsOpAction {
    Start {
        #[arg(long, default_value = "/")]
        mount: String,
    },
    Status {
        #[arg(long, default_value = "/")]
        mount: String,
    },
    Cancel {
        #[arg(long, default_value = "/")]
        mount: String,
    },
}

#[derive(Debug, Subcommand)]
enum BalanceOpAction {
    Start {
        #[arg(long, default_value = "/")]
        mount: String,
        #[arg(long, default_value_t = 50)]
        dusage: u8,
    },
    Status {
        #[arg(long, default_value = "/")]
        mount: String,
    },
    Cancel {
        #[arg(long, default_value = "/")]
        mount: String,
    },
}

#[derive(Debug, Subcommand)]
enum SnapCmd {
    /// List Snapper snapshots
    List {
        #[arg(long)]
        config: Option<String>,
    },
    /// Create a Snapper snapshot
    Create {
        #[arg(long)]
        config: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    /// Delete a Snapper snapshot
    Delete {
        id: u64,
        #[arg(long)]
        config: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ScanModeArg {
    Auto,
    Walker,
    Mft,
}

impl From<ScanModeArg> for ScanMode {
    fn from(v: ScanModeArg) -> Self {
        match v {
            ScanModeArg::Auto => Self::Auto,
            ScanModeArg::Walker => Self::Walker,
            ScanModeArg::Mft => Self::Mft,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AnalyzeSortArg {
    Size,
    Apparent,
    Count,
    Mtime,
    Name,
}

impl From<AnalyzeSortArg> for AnalyzeSort {
    fn from(v: AnalyzeSortArg) -> Self {
        match v {
            AnalyzeSortArg::Size => Self::Size,
            AnalyzeSortArg::Apparent => Self::Apparent,
            AnalyzeSortArg::Count => Self::Count,
            AnalyzeSortArg::Mtime => Self::Mtime,
            AnalyzeSortArg::Name => Self::Name,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum EntryTypeArg {
    All,
    Files,
    Dirs,
}

impl From<EntryTypeArg> for EntryTypeFilter {
    fn from(v: EntryTypeArg) -> Self {
        match v {
            EntryTypeArg::All => Self::All,
            EntryTypeArg::Files => Self::Files,
            EntryTypeArg::Dirs => Self::Dirs,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum AppSortArg {
    Total,
    System,
    Cache,
    Storage,
    Name,
}

impl From<AppSortArg> for AppSortMode {
    fn from(v: AppSortArg) -> Self {
        match v {
            AppSortArg::Total => Self::TotalSize,
            AppSortArg::System => Self::SystemSize,
            AppSortArg::Cache => Self::CacheSize,
            AppSortArg::Storage => Self::StorageSize,
            AppSortArg::Name => Self::Name,
        }
    }
}

#[derive(Debug, Subcommand)]
enum AppCmd {
    /// List installed applications with system, cache, and storage sizes
    List {
        /// Include all installed packages (not only desktop/GUI applications)
        #[arg(long)]
        all: bool,
        /// Show explicitly installed packages (including CLI tools)
        #[arg(long)]
        explicit: bool,
        /// Sort field
        #[arg(long, value_enum, default_value_t = AppSortArg::Total)]
        sort: AppSortArg,
        /// Reverse sort order (ascending)
        #[arg(long)]
        asc: bool,
        /// Filter by name/package/description substring
        #[arg(long)]
        search: Option<String>,
    },
    /// Inspect paths and storage breakdown for an installed application
    Info { name_or_id: String },
    /// Clear only the user cache directories for an application
    CleanCache {
        name_or_id: String,
        #[arg(long)]
        yes: bool,
    },
    /// Clear both cache and user app storage (config/data/state) for an application
    CleanStorage {
        name_or_id: String,
        #[arg(long)]
        yes: bool,
    },
    /// Completely uninstall an application and remove its cache and app storage
    Remove {
        name_or_id: String,
        /// Uninstall package only, keeping user config/data/cache
        #[arg(long)]
        keep_data: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Open interactive TUI directly on the [6] Apps tab
    Tui,
}

#[derive(Debug, Args)]
struct AnalyzeArgs {
    /// Directory or mount point to inspect (defaults to '.')
    path: Option<String>,
    /// Resolve a mount point, device path, or UUID to its mount root
    #[arg(long)]
    mount: Option<String>,
    /// Interactively select a mounted filesystem to inspect
    #[arg(long)]
    pick: bool,
    /// Sort entries by metric
    #[arg(long, value_enum, default_value_t = AnalyzeSortArg::Size)]
    sort: AnalyzeSortArg,
    /// Sort in ascending order instead of descending
    #[arg(long)]
    asc: bool,
    /// Filter entry types
    #[arg(long = "type", value_enum, default_value_t = EntryTypeArg::All)]
    entry_type: EntryTypeArg,
    /// Rank all descendant entries flatly across the subtree
    #[arg(long)]
    flat: bool,
    /// Maximum directory depth when not using --flat
    #[arg(long, default_value_t = 1)]
    depth: usize,
    /// Limit number of entries displayed
    #[arg(long)]
    top: Option<usize>,
    /// Minimum entry size filter (e.g. 100M, 1GiB)
    #[arg(long)]
    min_size: Option<String>,
    /// Aggregate disk usage by file extension
    #[arg(long)]
    by_ext: bool,
    /// Filter to specific file extensions (comma-separated, e.g. iso,qcow2,tar.zst)
    #[arg(long, value_delimiter = ',')]
    ext: Vec<String>,
    /// Use logical apparent size instead of physical block allocation
    #[arg(long)]
    apparent_size: bool,
    /// Cross mount boundaries instead of staying on one filesystem
    #[arg(long)]
    cross_filesystems: bool,
    /// Exclude matching paths/names (glob pattern, repeatable)
    #[arg(long)]
    exclude: Vec<String>,
    /// Launch interactive TUI analyzer view
    #[arg(long)]
    tui: bool,
    /// Bypass daemon scan cache and rescan disk
    #[arg(long)]
    refresh: bool,
    /// Scan backend mode (`auto`, `walker`, or Windows-only `mft`)
    #[arg(long, value_enum, default_value_t = ScanModeArg::Auto)]
    mode: ScanModeArg,
}

#[derive(Debug, Subcommand)]
enum CleanCmd {
    /// Scan reclaimable targets and create an ActionPlan digest
    Scan {
        #[arg(long, value_delimiter = ',')]
        targets: Option<Vec<String>>,
        #[arg(long, default_value_t = 3)]
        keep: u32,
    },
    /// Apply a previously generated ActionPlan by SHA-256 digest
    Apply {
        #[arg(long)]
        plan: String,
        #[arg(long)]
        yes: bool,
    },
}

fn invoked_bin_name() -> Option<String> {
    std::env::args_os()
        .next()
        .and_then(|p| {
            std::path::Path::new(&p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .filter(|n| !n.is_empty())
}

#[tokio::main]
async fn main() {
    if matches!(
        invoked_bin_name()
            .as_deref()
            .map(|n| n.strip_suffix(".exe").unwrap_or(n)),
        Some("foldblock-tui" | "storagectl-tui")
    ) {
        let tui_cli = TuiCli::parse();
        if let Err(err) = tui::run_tui(tui_cli.no_daemon).await {
            format::print_error(&err, false);
            std::process::exit(err.exit_code());
        }
        return;
    }

    let cli = Cli::parse();
    let json = cli.json;

    if let Commands::Completions { shell } = cli.command {
        let mut cmd = Cli::command();
        let target_shell = match shell {
            CompletionShell::Bash => Shell::Bash,
            CompletionShell::Zsh => Shell::Zsh,
            CompletionShell::Fish => Shell::Fish,
        };
        let bin_name = invoked_bin_name().unwrap_or_else(|| "storagectl".to_string());
        let mut buf = Vec::new();
        generate(target_shell, &mut cmd, &bin_name, &mut buf);
        if let Err(e) = io::stdout().write_all(&buf) {
            if e.kind() != io::ErrorKind::BrokenPipe {
                eprintln!("failed to write completions: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    if let Err(err) = dispatch(cli).await {
        format::print_error(&err, json);
        std::process::exit(err.exit_code());
    }
}

fn resolve_interactive(cli_flag: Option<bool>, force_non_interactive: bool) -> bool {
    if force_non_interactive {
        return false;
    }
    cli_flag.unwrap_or_else(|| io::stdout().is_terminal())
}

async fn dispatch(cli: Cli) -> Result<()> {
    let interactive = resolve_interactive(cli.ask_auth, false);
    let no_daemon = cli.no_daemon;
    let json = cli.json;

    match cli.command {
        Commands::Status { format: fmt } => {
            if fmt == StatusFormat::Waybar {
                let waybar = client::fetch_waybar_status(no_daemon).await?;
                format::print_waybar(&waybar);
                return Ok(());
            }
            let snap = client::fetch_snapshot(no_daemon).await?;
            if json || fmt == StatusFormat::Json {
                format::print_json(&snap);
            } else {
                format::print_snapshot_human(&snap);
            }
        }
        Commands::Device { action } => match action {
            DeviceCmd::List { removable } => {
                let devs = client::fetch_devices(no_daemon, removable).await?;
                if json {
                    format::print_json(&devs);
                } else {
                    format::print_devices_human(&devs);
                }
            }
            DeviceCmd::Smart { device_or_uuid } => {
                let smart = client::read_smart_health(&device_or_uuid, interactive).await?;
                if json {
                    format::print_json(&smart);
                } else {
                    format::print_smart_human(&smart);
                }
            }
            DeviceCmd::Mount { uuid_or_path } => {
                let mountpoint = client::udisks_mount(&uuid_or_path, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "mounted": mountpoint }));
                } else {
                    println!("Mounted at {mountpoint}");
                }
            }
            DeviceCmd::Unmount { uuid_or_path } => {
                client::udisks_unmount(&uuid_or_path, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "unmounted": uuid_or_path }));
                } else {
                    println!("Unmounted {uuid_or_path}");
                }
            }
            DeviceCmd::Unlock {
                uuid_or_path,
                keyfile,
            } => {
                let passphrase = read_unlock_passphrase(keyfile.as_deref())?;
                let unlocked =
                    client::udisks_unlock(&uuid_or_path, &passphrase, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "unlocked": unlocked }));
                } else {
                    println!("Unlocked {uuid_or_path} -> {unlocked}");
                }
            }
            DeviceCmd::Lock { uuid_or_path } => {
                client::udisks_lock(&uuid_or_path, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "locked": uuid_or_path }));
                } else {
                    println!("Locked {uuid_or_path}");
                }
            }
            DeviceCmd::Eject { uuid_or_path } => {
                client::udisks_eject(&uuid_or_path, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "ejected": uuid_or_path }));
                } else {
                    println!("Ejected and powered off {uuid_or_path}");
                }
            }
        },
        Commands::Btrfs { action } => match action {
            BtrfsCmd::Usage { mount } => {
                let summary = client::inspect_btrfs(&mount, true, interactive).await?;
                if json {
                    format::print_json(&summary);
                } else {
                    format::print_btrfs_usage_human(&summary);
                }
            }
            BtrfsCmd::Subvolumes { mount } => {
                let summary = client::inspect_btrfs(&mount, false, interactive).await?;
                if json {
                    format::print_json(&summary.subvolumes);
                } else {
                    format::print_btrfs_subvols_human(&summary);
                }
            }
            BtrfsCmd::Scrub { op } => match op {
                BtrfsOpAction::Start { mount } => {
                    let job = client::start_btrfs_job("scrub", &mount, 0, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "job_path": job }));
                    } else {
                        println!("Started Btrfs scrub job: {job}");
                    }
                }
                BtrfsOpAction::Status { mount } => {
                    let status = client::get_btrfs_op_status("scrub", &mount, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "status": status }));
                    } else {
                        println!("{status}");
                    }
                }
                BtrfsOpAction::Cancel { mount } => {
                    let msg = client::cancel_btrfs_op("scrub", &mount, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "result": msg }));
                    } else {
                        println!("{msg}");
                    }
                }
            },
            BtrfsCmd::Balance { op } => match op {
                BalanceOpAction::Start { mount, dusage } => {
                    if dusage > 100 {
                        return Err(StorageError::InvalidArgument(
                            "--dusage must be 0..=100".to_string(),
                        ));
                    }
                    let job =
                        client::start_btrfs_job("balance", &mount, dusage, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "job_path": job }));
                    } else {
                        println!("Started Btrfs balance job: {job}");
                    }
                }
                BalanceOpAction::Status { mount } => {
                    let status =
                        client::get_btrfs_op_status("balance", &mount, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "status": status }));
                    } else {
                        println!("{status}");
                    }
                }
                BalanceOpAction::Cancel { mount } => {
                    let msg = client::cancel_btrfs_op("balance", &mount, interactive).await?;
                    if json {
                        format::print_json(&serde_json::json!({ "result": msg }));
                    } else {
                        println!("{msg}");
                    }
                }
            },
        },
        Commands::Snap { action } => match action {
            SnapCmd::List { config } => {
                let snaps = client::list_snapshots(config.as_deref(), interactive).await?;
                if json {
                    format::print_json(&snaps);
                } else {
                    format::print_snapshots_human(&snaps);
                }
            }
            SnapCmd::Create {
                config,
                description,
            } => {
                let id =
                    client::create_snapshot(config.as_deref(), description.as_deref(), interactive)
                        .await?;
                if json {
                    format::print_json(&serde_json::json!({ "snapshot_id": id }));
                } else {
                    println!("Created snapshot #{id}");
                }
            }
            SnapCmd::Delete {
                id,
                config,
                dry_run,
            } => {
                let msg =
                    client::delete_snapshot(config.as_deref(), id, dry_run, interactive).await?;
                if json {
                    format::print_json(&serde_json::json!({ "result": msg }));
                } else {
                    println!("{msg}");
                }
            }
        },
        Commands::Clean { action } => match action {
            CleanCmd::Scan { targets, keep } => {
                let parsed_targets = match targets {
                    Some(list) if !list.is_empty() => {
                        let mut out = Vec::new();
                        for raw in list {
                            let kind = CleanupTargetKind::parse(&raw).ok_or_else(|| {
                                StorageError::InvalidArgument(format!(
                                    "unknown cleanup target `{raw}` (expected pacman,aur,journal,shaders on Linux or temp,shaders,recyclebin,devcache,browser,appcache,updates,review on Windows)"
                                ))
                            })?;
                            out.push(kind);
                        }
                        out
                    }
                    _ => storage_core::cleanup::default_cleanup_targets(),
                };
                let plan = client::scan_cleanup(no_daemon, parsed_targets, keep).await?;
                if json {
                    format::print_json(&plan);
                } else {
                    format::print_plan_human(&plan);
                }
            }
            CleanCmd::Apply { plan: digest, yes } => {
                let plan = client::load_verified_plan(&digest)?;
                if !yes {
                    if !io::stdin().is_terminal() {
                        return Err(StorageError::InvalidArgument(
                            "pass `--yes` to apply cleanup plan non-interactively".to_string(),
                        ));
                    }
                    eprint!(
                        "Apply cleanup plan {} ({} item(s))? [y/N]: ",
                        plan.plan_digest,
                        plan.items.len()
                    );
                    io::stderr().flush()?;
                    let mut answer = String::new();
                    io::stdin().read_line(&mut answer)?;
                    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                        return Err(StorageError::AuthCancelled(
                            "cleanup aborted by user".to_string(),
                        ));
                    }
                }
                let result = client::execute_cleanup_plan(&plan, interactive).await?;
                if json {
                    format::print_json(&result);
                } else {
                    format::print_cleanup_result_human(&result);
                }
            }
        },
        Commands::Analyze(args) => {
            if args.path.is_some() && args.mount.is_some() {
                return Err(StorageError::InvalidArgument(
                    "pass either a positional path or --mount, not both".to_string(),
                ));
            }
            let min_size = match args.min_size {
                Some(ref raw) => Some(parse_human_or_bytes(raw).ok_or_else(|| {
                    StorageError::InvalidArgument(format!("invalid --min-size `{raw}`"))
                })?),
                None => None,
            };

            let resolved_target = if let Some(m) = args.mount.as_deref() {
                Some(client::resolve_mount_target(no_daemon, m).await?)
            } else if args.pick {
                if args.tui {
                    None
                } else {
                    Some(pick_mount_interactive(no_daemon).await?)
                }
            } else {
                args.path.clone()
            };

            if args.tui {
                tui::run_tui_analyzer(no_daemon, resolved_target).await?;
                return Ok(());
            }

            let target = resolved_target.unwrap_or_else(|| ".".to_string());
            let opts = ScanOptions {
                root: PathBuf::from(&target),
                one_file_system: !args.cross_filesystems,
                apparent_size: args.apparent_size,
                excludes: args.exclude,
                follow_symlinks: false,
            };

            let report =
                client::analyze_path_with_mode(no_daemon, &opts, args.mode.into(), args.refresh)
                    .await?;
            let sort: AnalyzeSort = args.sort.into();

            if args.by_ext {
                let extensions =
                    compute_extensions(&report.tree, args.apparent_size, sort, args.asc, args.top);
                let out = AnalyzeExtReport {
                    root: report.root,
                    fs_type: report.fs_type,
                    one_file_system: report.one_file_system,
                    total_scanned_bytes: report.total_scanned_bytes,
                    total_apparent_bytes: report.total_apparent_bytes,
                    fs_used_bytes: report.fs_used_bytes,
                    unaccounted_bytes: report.unaccounted_bytes,
                    skipped_count: report.skipped_count,
                    scan_backend: report.scan_backend,
                    fallback_reason: report.fallback_reason,
                    elapsed_ms: report.elapsed_ms,
                    extensions,
                };
                if json {
                    format::print_json(&out);
                } else {
                    format::print_analyze_ext_human(&out, args.apparent_size);
                }
            } else {
                let query = AnalyzeQuery {
                    sort,
                    ascending: args.asc,
                    entry_type: args.entry_type.into(),
                    flat: args.flat,
                    depth: args.depth.max(1),
                    top: args.top,
                    min_size,
                    ext_filter: args.ext,
                    apparent_size: args.apparent_size,
                    name_filter: None,
                };
                let entries = query_entries(&report.tree, &query);
                let out = AnalyzeListReport {
                    root: report.root,
                    fs_type: report.fs_type,
                    one_file_system: report.one_file_system,
                    total_scanned_bytes: report.total_scanned_bytes,
                    total_apparent_bytes: report.total_apparent_bytes,
                    fs_used_bytes: report.fs_used_bytes,
                    unaccounted_bytes: report.unaccounted_bytes,
                    skipped_count: report.skipped_count,
                    scan_backend: report.scan_backend,
                    fallback_reason: report.fallback_reason,
                    elapsed_ms: report.elapsed_ms,
                    entries,
                };
                if json {
                    format::print_json(&out);
                } else {
                    format::print_analyze_list_human(&out, args.apparent_size);
                }
            }
        }
        Commands::App { action } => match action {
            AppCmd::List {
                all,
                explicit,
                sort,
                asc,
                search,
            } => {
                let mut apps = client::fetch_installed_apps().await?;
                sort_apps(&mut apps, sort.into(), asc);
                let mode = if all {
                    AppFilterMode::AllPackages
                } else if explicit {
                    AppFilterMode::ExplicitPackages
                } else {
                    AppFilterMode::GuiApps
                };
                let filtered = filter_apps(&apps, mode, search.as_deref());
                if json {
                    format::print_json(&filtered);
                } else {
                    format::print_apps_human(&filtered);
                }
            }
            AppCmd::Info { name_or_id } => {
                let apps = client::fetch_installed_apps().await?;
                let app = client::find_installed_app(&apps, &name_or_id)?;
                if json {
                    format::print_json(app);
                } else {
                    format::print_app_info_human(app);
                }
            }
            AppCmd::CleanCache { name_or_id, yes } => {
                let apps = client::fetch_installed_apps().await?;
                let app = client::find_installed_app(&apps, &name_or_id)?;
                confirm_cli_action(
                    yes,
                    &format!(
                        "Clear cache for `{}` ({} path(s), ~{})?",
                        app.name,
                        app.cache_paths.len(),
                        format_bytes_iec(app.cache_bytes)
                    ),
                )?;
                let (cnt, freed) = client::clean_app_cache(app).await?;
                if json {
                    format::print_json(&serde_json::json!({
                        "app": app.name,
                        "paths_removed": cnt,
                        "bytes_freed": freed,
                    }));
                } else {
                    println!(
                        "Cleared {} cache directory(s) for `{}` ({} freed)",
                        cnt,
                        app.name,
                        format_bytes_iec(freed)
                    );
                }
            }
            AppCmd::CleanStorage { name_or_id, yes } => {
                let apps = client::fetch_installed_apps().await?;
                let app = client::find_installed_app(&apps, &name_or_id)?;
                confirm_cli_action(
                    yes,
                    &format!(
                        "Clear ALL cache & app storage for `{}` (~{})?",
                        app.name,
                        format_bytes_iec(app.cache_bytes.saturating_add(app.storage_bytes))
                    ),
                )?;
                let (cnt, freed) = client::clean_app_storage(app).await?;
                if json {
                    format::print_json(&serde_json::json!({
                        "app": app.name,
                        "paths_removed": cnt,
                        "bytes_freed": freed,
                    }));
                } else {
                    println!(
                        "Cleared {} cache/storage path(s) for `{}` ({} freed)",
                        cnt,
                        app.name,
                        format_bytes_iec(freed)
                    );
                }
            }
            AppCmd::Remove {
                name_or_id,
                keep_data,
                yes,
            } => {
                let pkg_token = name_or_id
                    .trim()
                    .strip_prefix("pacman:")
                    .or_else(|| name_or_id.trim().strip_prefix("aur:"))
                    .unwrap_or(name_or_id.trim());
                if is_protected_package(pkg_token) {
                    return Err(StorageError::GuardrailBlocked(format!(
                        "refusing to uninstall protected core package `{pkg_token}`"
                    )));
                }
                let apps = client::fetch_installed_apps().await?;
                let app = client::find_installed_app(&apps, &name_or_id)?;
                confirm_cli_action(
                    yes,
                    &format!(
                        "Completely uninstall `{}`{} (~{})?",
                        app.name,
                        if keep_data {
                            " (keeping user data)"
                        } else {
                            " and delete ALL cache & app storage"
                        },
                        format_bytes_iec(if keep_data {
                            app.system_bytes
                        } else {
                            app.total_bytes
                        })
                    ),
                )?;
                let res = client::remove_app_completely(app, keep_data, interactive).await?;
                if json {
                    format::print_json(&res);
                } else {
                    println!(
                        "Removed `{}` (~{} reclaimed)",
                        res.app_name,
                        format_bytes_iec(res.total_bytes_reclaimed)
                    );
                    for m in &res.messages {
                        println!("  - {m}");
                    }
                }
            }
            AppCmd::Tui => {
                tui::run_tui_apps(no_daemon).await?;
            }
        },
        Commands::Update {
            check,
            open,
            format,
        } => {
            let res = tokio::task::spawn_blocking(move || check_for_updates(check))
                .await
                .map_err(|e| StorageError::Io(io::Error::other(e.to_string())))?;

            if open {
                let target_url = res
                    .release_url
                    .as_deref()
                    .filter(|u| is_valid_release_url(u))
                    .unwrap_or(GITHUB_RELEASES_LATEST_WEB_URL);
                if let Err(err) = open_url_in_browser_detached(target_url) {
                    if !(json || format == UpdateFormat::Json) {
                        eprintln!("warning: {err}");
                    }
                }
            }

            if json || format == UpdateFormat::Json {
                format::print_json(&res);
            } else {
                println!("Current version: v{}", res.current_version);
                match res.latest_version.as_deref() {
                    Some(ver) => println!("Latest version:  v{ver}"),
                    None => println!("Latest version:  unavailable"),
                }
                if let Some(url) = res.release_url.as_deref() {
                    println!("Release URL:     {url}");
                }
                match res.source {
                    UpdateCheckStatus::UpdateAvailable => {
                        println!("Status:          Update available (run `storagectl update --open` to view)");
                    }
                    UpdateCheckStatus::Cached if res.update_available => {
                        println!("Status:          Update available (cached 24h; pass `--check` to refresh)");
                    }
                    UpdateCheckStatus::UpToDate | UpdateCheckStatus::Cached => {
                        println!("Status:          Up to date");
                    }
                    UpdateCheckStatus::Disabled => {
                        println!(
                            "Status:          {}",
                            res.message
                                .as_deref()
                                .unwrap_or("Update checks disabled via FOLDBLOCK_NO_UPDATE_CHECK")
                        );
                    }
                    UpdateCheckStatus::Offline => {
                        println!(
                            "Status:          Offline / unreachable ({})",
                            res.message.as_deref().unwrap_or("check network")
                        );
                    }
                }
            }
        }
        Commands::Watch => {
            client::watch_events().await?;
        }
        Commands::Completions { .. } => {}
        Commands::Tui => {
            tui::run_tui(no_daemon).await?;
        }
        Commands::Gui => {
            #[cfg(target_os = "windows")]
            let candidates = ["foldblock.exe", "storage-gui.exe"];
            #[cfg(not(target_os = "windows"))]
            let candidates = ["foldblock", "storage-gui"];
            let exe_dir = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(PathBuf::from));
            let gui_bin = candidates.iter().find_map(|name| {
                find_in_path(name).or_else(|| {
                    exe_dir
                        .as_ref()
                        .map(|dir| dir.join(name))
                        .filter(|p| p.is_file())
                })
            });
            if let Some(bin) = gui_bin {
                let status = Command::new(&bin).status()?;
                if !status.success() {
                    return Err(StorageError::CommandFailed {
                        program: bin.to_string_lossy().into_owned(),
                        code: status.code(),
                        stderr: "GUI exited with non-zero status".to_string(),
                    });
                }
            } else {
                return Err(StorageError::DaemonUnavailable(
                    "foldblock / storage-gui was not found in $PATH; build with `cd crates/storage-gui && npm run build` then `cargo build --release -p storage-gui`, or use `foldblock-tui`"
                        .to_string(),
                ));
            }
        }
    }

    Ok(())
}

fn find_in_path(bin: &str) -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn confirm_cli_action(yes: bool, prompt: &str) -> Result<()> {
    if yes {
        return Ok(());
    }
    if !io::stdin().is_terminal() {
        return Err(StorageError::InvalidArgument(
            "pass `--yes` to confirm destructive operation non-interactively".to_string(),
        ));
    }
    eprint!("{prompt} [y/N]: ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Err(StorageError::AuthCancelled("aborted by user".to_string()));
    }
    Ok(())
}

async fn pick_mount_interactive(no_daemon: bool) -> Result<String> {
    if !io::stdin().is_terminal() {
        return Err(StorageError::InvalidArgument(
            "--pick requires an interactive terminal (or pass --mount <path>)".to_string(),
        ));
    }
    let snap = client::fetch_snapshot(no_daemon).await?;
    if snap.mounts.is_empty() {
        return Err(StorageError::InvalidArgument(
            "no mounted filesystems found".to_string(),
        ));
    }
    eprintln!("Select a mounted filesystem to analyze:");
    for (idx, m) in snap.mounts.iter().enumerate() {
        eprintln!(
            "  [{}] {} ({}) - {} used / {} total ({:.1}%)",
            idx + 1,
            m.mount_point,
            m.fs_type,
            format_bytes_iec(m.used_bytes),
            format_bytes_iec(m.total_bytes),
            m.used_percent
        );
    }
    eprint!("Enter choice [1-{}]: ", snap.mounts.len());
    io::stderr().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    let num: usize = buf
        .trim()
        .parse()
        .map_err(|_| StorageError::InvalidArgument("invalid mount selection".to_string()))?;
    snap.mounts
        .get(num.saturating_sub(1))
        .filter(|_| num >= 1)
        .map(|m| m.mount_point.clone())
        .ok_or_else(|| StorageError::InvalidArgument("selection out of range".to_string()))
}

fn read_unlock_passphrase(keyfile: Option<&str>) -> Result<String> {
    if let Some(kf) = keyfile {
        let mut s = std::fs::read_to_string(kf)?;
        if s.ends_with('\n') {
            s.pop();
            if s.ends_with('\r') {
                s.pop();
            }
        }
        return Ok(s);
    }
    if !io::stdin().is_terminal() {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        return Ok(buf.trim_end_matches(&['\r', '\n'][..]).to_string());
    }

    eprint!("Passphrase: ");
    io::stderr().flush()?;
    enable_raw_mode()?;
    let mut pass = String::new();
    let res = loop {
        match event::read() {
            Ok(Event::Key(ev)) => match ev.code {
                KeyCode::Enter => break Ok(()),
                KeyCode::Esc => break Err(StorageError::AuthCancelled("cancelled".to_string())),
                KeyCode::Backspace => {
                    pass.pop();
                }
                KeyCode::Char(c) => pass.push(c),
                _ => {}
            },
            Ok(_) => {}
            Err(e) => break Err(StorageError::Io(e)),
        }
    };
    let _ = disable_raw_mode();
    eprintln!();
    res?;
    Ok(pass)
}
