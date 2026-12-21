use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Cell, Clear, Paragraph, Row, Table, TableState, Tabs, Wrap,
};
use ratatui::{Frame, Terminal};
use storage_core::analyzer::{
    compute_extensions, find_node_by_path, query_entries, render_usage_bar, AnalyzeEntry,
    AnalyzeQuery, AnalyzeSort, EntryTypeFilter, ExtensionStat, FsNode, ScanOptions, ScanReport,
};
use storage_core::apps::{filter_apps, sort_apps, AppFilterMode, AppSortMode, InstalledApp};
use storage_core::cleanup::{build_action_plan, DEFAULT_PLAN_TTL_SECS};
use storage_core::error::{Result, StorageError};
use storage_core::model::{
    format_bytes_iec, now_epoch_secs, ActionPlan, BlockDevice, HealthSeverity, StorageSnapshot,
};
use storage_core::update_check::{
    check_for_updates, is_cache_fresh, is_update_check_disabled, read_cached_update_check,
    UpdateCheckResult, UpdateCheckStatus, CACHE_TTL_SECS,
};

use crate::client;

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Overview = 0,
    Devices = 1,
    Btrfs = 2,
    Cleanup = 3,
    Analyzer = 4,
    Applications = 5,
}

impl ActiveTab {
    fn from_index(i: usize) -> Self {
        match i % 6 {
            0 => Self::Overview,
            1 => Self::Devices,
            2 => Self::Btrfs,
            3 => Self::Cleanup,
            4 => Self::Analyzer,
            _ => Self::Applications,
        }
    }

    fn next(self) -> Self {
        Self::from_index((self as usize) + 1)
    }

    fn prev(self) -> Self {
        Self::from_index((self as usize) + 5)
    }
}

#[derive(Clone)]
enum PendingAppAction {
    ClearCache(InstalledApp),
    ClearStorage(InstalledApp),
    UninstallAll(InstalledApp),
}

struct AppsState {
    apps: Vec<InstalledApp>,
    loaded: bool,
    filter_mode: AppFilterMode,
    sort_mode: AppSortMode,
    ascending: bool,
    search_mode: bool,
    search_query: String,
    confirm_action: Option<PendingAppAction>,
    busy_banner: Option<String>,
}

impl Default for AppsState {
    fn default() -> Self {
        Self {
            apps: Vec::new(),
            loaded: false,
            filter_mode: AppFilterMode::GuiApps,
            sort_mode: AppSortMode::TotalSize,
            ascending: false,
            search_mode: false,
            search_query: String::new(),
            confirm_action: None,
            busy_banner: None,
        }
    }
}

struct DeviceTreeRow<'a> {
    display_path: String,
    device: &'a BlockDevice,
}

struct AnalyzerState {
    report: Option<ScanReport>,
    current_path: String,
    picker_selected: usize,
    sort: AnalyzeSort,
    ascending: bool,
    entry_type: EntryTypeFilter,
    flat: bool,
    apparent_size: bool,
    ext_focus: bool,
    ext_selected: usize,
    ext_filter: Option<String>,
    search_mode: bool,
    search_query: String,
    confirm_trash: Option<String>,
    scanning_target: Option<String>,
}

impl Default for AnalyzerState {
    fn default() -> Self {
        Self {
            report: None,
            current_path: String::new(),
            picker_selected: 0,
            sort: AnalyzeSort::Size,
            ascending: false,
            entry_type: EntryTypeFilter::All,
            flat: false,
            apparent_size: false,
            ext_focus: false,
            ext_selected: 0,
            ext_filter: None,
            search_mode: false,
            search_query: String::new(),
            confirm_trash: None,
            scanning_target: None,
        }
    }
}

struct AppState {
    tab: ActiveTab,
    selected: usize,
    snapshot: StorageSnapshot,
    plan: Option<ActionPlan>,
    cleanup_checked: Vec<bool>,
    confirm_cleanup: Option<ActionPlan>,
    cleaning_banner: Option<String>,
    analyzer: AnalyzerState,
    apps: AppsState,
    cached_update: Option<UpdateCheckResult>,
    status_line: String,
}

pub async fn run_tui(no_daemon: bool) -> Result<()> {
    run_tui_with(no_daemon, ActiveTab::Overview, None).await
}

pub async fn run_tui_analyzer(no_daemon: bool, initial_path: Option<String>) -> Result<()> {
    run_tui_with(no_daemon, ActiveTab::Analyzer, initial_path).await
}

pub async fn run_tui_apps(no_daemon: bool) -> Result<()> {
    run_tui_with(no_daemon, ActiveTab::Applications, None).await
}

async fn run_tui_with(
    no_daemon: bool,
    initial_tab: ActiveTab,
    initial_analyze_path: Option<String>,
) -> Result<()> {
    let snapshot = client::fetch_snapshot(no_daemon).await?;
    let plan = scan_default_cleanup(no_daemon).await.ok();
    let cleanup_checked = plan
        .as_ref()
        .map(|p| vec![true; p.items.len()])
        .unwrap_or_default();

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let initial_update = read_cached_update_check();
    let should_refresh_update = !is_update_check_disabled()
        && !initial_update.as_ref().is_some_and(|c| {
            is_cache_fresh(c, now_epoch_secs(), CACHE_TTL_SECS)
                && c.source != UpdateCheckStatus::Offline
        });
    let (update_tx, mut update_rx) = tokio::sync::mpsc::unbounded_channel();
    if should_refresh_update {
        tokio::spawn(async move {
            if let Ok(res) = tokio::task::spawn_blocking(|| check_for_updates(false)).await {
                let _ = update_tx.send(res);
            }
        });
    }

    let mut state = AppState {
        tab: initial_tab,
        selected: 0,
        snapshot,
        plan,
        cleanup_checked,
        confirm_cleanup: None,
        cleaning_banner: None,
        analyzer: AnalyzerState::default(),
        apps: AppsState::default(),
        cached_update: initial_update,
        status_line: default_footer_hint(initial_tab),
    };

    if let Some(target) = initial_analyze_path {
        perform_scan(&mut terminal, &mut state, no_daemon, &target, false).await;
    } else if initial_tab == ActiveTab::Applications {
        perform_apps_scan(&mut terminal, &mut state).await;
    }

    loop {
        while let Ok(updated) = update_rx.try_recv() {
            state.cached_update = Some(updated);
        }
        if state.tab == ActiveTab::Applications && !state.apps.loaded {
            perform_apps_scan(&mut terminal, &mut state).await;
        }
        terminal.draw(|f| draw_ui(f, &state))?;

        if event::poll(Duration::from_millis(200)).map_err(StorageError::Io)? {
            if let Event::Key(key) = event::read().map_err(StorageError::Io)? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }

                if let Some(exec_plan) = state.confirm_cleanup.clone() {
                    match key.code {
                        KeyCode::Char('y') | KeyCode::Char('Y') => {
                            state.confirm_cleanup = None;
                            perform_cleanup_exec(&mut terminal, &mut state, no_daemon, exec_plan)
                                .await;
                        }
                        _ => {
                            state.confirm_cleanup = None;
                            state.status_line = "Cancelled cleanup".to_string();
                        }
                    }
                    continue;
                }

                if let Some(app_action) = state.apps.confirm_action.clone() {
                    match key.code {
                        KeyCode::Char('y') | KeyCode::Char('Y') => {
                            state.apps.confirm_action = None;
                            perform_app_action(&mut terminal, &mut state, no_daemon, app_action)
                                .await;
                        }
                        _ => {
                            state.apps.confirm_action = None;
                            state.status_line = "Cancelled application action".to_string();
                        }
                    }
                    continue;
                }

                if state.tab == ActiveTab::Applications && state.apps.search_mode {
                    match key.code {
                        KeyCode::Esc => {
                            state.apps.search_mode = false;
                            state.apps.search_query.clear();
                            state.selected = 0;
                            state.status_line = default_footer_hint(ActiveTab::Applications);
                        }
                        KeyCode::Enter => {
                            state.apps.search_mode = false;
                            state.selected = 0;
                            state.status_line = default_footer_hint(ActiveTab::Applications);
                        }
                        KeyCode::Backspace => {
                            state.apps.search_query.pop();
                            state.selected = 0;
                        }
                        KeyCode::Char(c) => {
                            state.apps.search_query.push(c);
                            state.selected = 0;
                        }
                        _ => {}
                    }
                    continue;
                }

                if state.tab == ActiveTab::Analyzer {
                    if let Some(trash_target) = state.analyzer.confirm_trash.clone() {
                        match key.code {
                            KeyCode::Char('y') | KeyCode::Char('Y') => {
                                state.analyzer.confirm_trash = None;
                                match client::trash_path_checked(&trash_target) {
                                    Ok(()) => {
                                        state.status_line =
                                            format!("Moved to Trash: {trash_target}");
                                        if let Some(rep) = &state.analyzer.report {
                                            let root = rep.root.clone();
                                            let keep_dir = state.analyzer.current_path.clone();
                                            perform_scan(
                                                &mut terminal,
                                                &mut state,
                                                no_daemon,
                                                &root,
                                                true,
                                            )
                                            .await;
                                            if let Some(ref r) = state.analyzer.report {
                                                if find_node_by_path(&r.tree, &keep_dir).is_some() {
                                                    state.analyzer.current_path = keep_dir;
                                                }
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        state.status_line = format!("Trash blocked/failed: {e}");
                                    }
                                }
                            }
                            _ => {
                                state.analyzer.confirm_trash = None;
                                state.status_line = "Cancelled delete".to_string();
                            }
                        }
                        continue;
                    }

                    if state.analyzer.search_mode {
                        match key.code {
                            KeyCode::Esc => {
                                state.analyzer.search_mode = false;
                                state.analyzer.search_query.clear();
                                state.selected = 0;
                                state.status_line = default_footer_hint(ActiveTab::Analyzer);
                            }
                            KeyCode::Enter => {
                                state.analyzer.search_mode = false;
                                state.selected = 0;
                                state.status_line = default_footer_hint(ActiveTab::Analyzer);
                            }
                            KeyCode::Backspace => {
                                state.analyzer.search_query.pop();
                                state.selected = 0;
                            }
                            KeyCode::Char(c) => {
                                state.analyzer.search_query.push(c);
                                state.selected = 0;
                            }
                            _ => {}
                        }
                        continue;
                    }
                }

                match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Esc => {
                        if state.tab == ActiveTab::Applications
                            && !state.apps.search_query.is_empty()
                        {
                            state.apps.search_query.clear();
                            state.selected = 0;
                        } else if state.tab == ActiveTab::Analyzer
                            && (state.analyzer.ext_filter.is_some()
                                || !state.analyzer.search_query.is_empty()
                                || state.analyzer.ext_focus)
                        {
                            state.analyzer.ext_filter = None;
                            state.analyzer.search_query.clear();
                            state.analyzer.ext_focus = false;
                            state.selected = 0;
                        } else {
                            break;
                        }
                    }
                    KeyCode::Tab => {
                        state.tab = state.tab.next();
                        state.selected = 0;
                        state.status_line = default_footer_hint(state.tab);
                    }
                    KeyCode::BackTab => {
                        state.tab = state.tab.prev();
                        state.selected = 0;
                        state.status_line = default_footer_hint(state.tab);
                    }
                    KeyCode::Char('1') => switch_tab(&mut state, ActiveTab::Overview),
                    KeyCode::Char('2') => switch_tab(&mut state, ActiveTab::Devices),
                    KeyCode::Char('3') => switch_tab(&mut state, ActiveTab::Btrfs),
                    KeyCode::Char('4') => switch_tab(&mut state, ActiveTab::Cleanup),
                    KeyCode::Char('5') => switch_tab(&mut state, ActiveTab::Analyzer),
                    KeyCode::Char('6') => switch_tab(&mut state, ActiveTab::Applications),
                    KeyCode::Down | KeyCode::Char('j') => {
                        if state.tab == ActiveTab::Analyzer && state.analyzer.report.is_none() {
                            let max = state.snapshot.mounts.len().saturating_sub(1);
                            state.analyzer.picker_selected =
                                (state.analyzer.picker_selected + 1).min(max);
                        } else if state.tab == ActiveTab::Analyzer && state.analyzer.ext_focus {
                            state.analyzer.ext_selected =
                                state.analyzer.ext_selected.saturating_add(1);
                        } else {
                            state.selected = state.selected.saturating_add(1);
                        }
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        if state.tab == ActiveTab::Analyzer && state.analyzer.report.is_none() {
                            state.analyzer.picker_selected =
                                state.analyzer.picker_selected.saturating_sub(1);
                        } else if state.tab == ActiveTab::Analyzer && state.analyzer.ext_focus {
                            state.analyzer.ext_selected =
                                state.analyzer.ext_selected.saturating_sub(1);
                        } else {
                            state.selected = state.selected.saturating_sub(1);
                        }
                    }
                    KeyCode::Right if state.tab != ActiveTab::Analyzer => {
                        let next = state.tab.next();
                        switch_tab(&mut state, next);
                    }
                    KeyCode::Left if state.tab != ActiveTab::Analyzer => {
                        let prev = state.tab.prev();
                        switch_tab(&mut state, prev);
                    }
                    KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right
                        if state.tab == ActiveTab::Overview =>
                    {
                        if key.code == KeyCode::Enter {
                            if let Some(m) = state.snapshot.mounts.get(state.selected) {
                                let target = m.mount_point.clone();
                                switch_tab(&mut state, ActiveTab::Analyzer);
                                perform_scan(&mut terminal, &mut state, no_daemon, &target, false)
                                    .await;
                            }
                        } else {
                            let next = state.tab.next();
                            switch_tab(&mut state, next);
                        }
                    }
                    KeyCode::Enter if state.tab == ActiveTab::Devices => {
                        let flat = flatten_devices_indented(&state.snapshot.devices);
                        if let Some(row) = flat.get(state.selected) {
                            if let Some(mp) =
                                row.device.mountpoints.iter().find(|mp| *mp != "[SWAP]")
                            {
                                let target = mp.clone();
                                switch_tab(&mut state, ActiveTab::Analyzer);
                                perform_scan(&mut terminal, &mut state, no_daemon, &target, false)
                                    .await;
                            }
                        }
                    }
                    KeyCode::Char('r') => {
                        if state.tab == ActiveTab::Applications {
                            perform_apps_scan(&mut terminal, &mut state).await;
                            if let Ok(next) = client::fetch_snapshot(no_daemon).await {
                                state.snapshot = next;
                            }
                        } else if state.tab == ActiveTab::Analyzer {
                            if let Some(rep) = &state.analyzer.report {
                                let root = rep.root.clone();
                                perform_scan(&mut terminal, &mut state, no_daemon, &root, true)
                                    .await;
                            } else if let Ok(next) = client::fetch_snapshot(no_daemon).await {
                                state.snapshot = next;
                                state.status_line = "Refreshed storage telemetry".to_string();
                            }
                        } else {
                            if state.tab == ActiveTab::Cleanup {
                                refresh_cleanup_state(&mut state, no_daemon).await;
                            }
                            if let Ok(next) = client::fetch_snapshot(no_daemon).await {
                                state.snapshot = next;
                                state.status_line = if state.tab == ActiveTab::Cleanup {
                                    "Re-scanned cleanup targets".to_string()
                                } else {
                                    "Refreshed storage telemetry".to_string()
                                };
                            }
                        }
                    }
                    _ if state.tab == ActiveTab::Applications => {
                        handle_apps_key(&mut state, key.code, key.modifiers);
                    }
                    _ if state.tab == ActiveTab::Cleanup => {
                        handle_cleanup_key(&mut state, key.code);
                    }
                    _ if state.tab == ActiveTab::Analyzer => {
                        handle_analyzer_key(
                            &mut terminal,
                            &mut state,
                            no_daemon,
                            key.code,
                            key.modifiers,
                        )
                        .await;
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(())
}

fn switch_tab(state: &mut AppState, tab: ActiveTab) {
    state.tab = tab;
    state.selected = 0;
    state.status_line = default_footer_hint(tab);
}

fn default_footer_hint(tab: ActiveTab) -> String {
    match tab {
        ActiveTab::Overview => {
            "Keys: [Tab/1-6] Switch  [j/k] Select  [Enter] Analyze Mount  [r] Refresh  [q] Quit"
                .to_string()
        }
        ActiveTab::Devices => {
            "Keys: [Tab/1-6] Switch  [j/k] Select  [Enter] Analyze Mounted  [r] Refresh  [q] Quit"
                .to_string()
        }
        ActiveTab::Cleanup => {
            "Keys: [Space] Toggle  [a] All/None  [d] Clean Row  [Enter/x] Clean Selected  [r] Rescan  [q] Quit"
                .to_string()
        }
        ActiveTab::Analyzer => {
            "Keys: [Enter/l] Open  [Bksp/h] Up  [s/S] Sort  [t] Type  [f] Flat  [a] Apparent  [e] Ext  [/] Filter  [d] Trash  [m] Mounts"
                .to_string()
        }
        ActiveTab::Applications => {
            "Keys: [t] Scope  [s/S] Sort  [/] Search  [c] Clear Cache  [x] Clear Storage  [d] Uninstall All  [r] Rescan  [q] Quit"
                .to_string()
        }
        _ => "Keys: [Tab/1-6] Switch  [j/k] Navigate  [r] Refresh  [q] Quit".to_string(),
    }
}

async fn perform_apps_scan(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
) {
    state.apps.busy_banner =
        Some("Scanning installed packages, desktop apps, and XDG storage...".to_string());
    let _ = terminal.draw(|f| draw_ui(f, state));

    match client::fetch_installed_apps().await {
        Ok(mut apps) => {
            sort_apps(&mut apps, state.apps.sort_mode, state.apps.ascending);
            let count = apps.len();
            state.apps.apps = apps;
            state.apps.loaded = true;
            state.selected = 0;
            state.status_line = format!(
                "Loaded {count} package(s)/app(s) | {}",
                default_footer_hint(ActiveTab::Applications)
            );
        }
        Err(e) => {
            state.apps.loaded = true;
            state.status_line = format!("App scan failed: {e}");
        }
    }
    state.apps.busy_banner = None;
}

fn current_filtered_apps(state: &AppState) -> Vec<&InstalledApp> {
    filter_apps(
        &state.apps.apps,
        state.apps.filter_mode,
        if state.apps.search_query.is_empty() {
            None
        } else {
            Some(state.apps.search_query.as_str())
        },
    )
}

fn handle_apps_key(state: &mut AppState, code: KeyCode, modifiers: KeyModifiers) {
    match code {
        KeyCode::Char('t') => {
            state.apps.filter_mode = state.apps.filter_mode.next();
            state.selected = 0;
        }
        KeyCode::Char('s') if !modifiers.contains(KeyModifiers::SHIFT) => {
            state.apps.sort_mode = state.apps.sort_mode.next();
            sort_apps(
                &mut state.apps.apps,
                state.apps.sort_mode,
                state.apps.ascending,
            );
            state.selected = 0;
        }
        KeyCode::Char('S') => {
            state.apps.ascending = !state.apps.ascending;
            sort_apps(
                &mut state.apps.apps,
                state.apps.sort_mode,
                state.apps.ascending,
            );
            state.selected = 0;
        }
        KeyCode::Char('/') => {
            state.apps.search_mode = true;
            state.status_line =
                "Search apps (name, package, description): Enter to apply, Esc to clear"
                    .to_string();
        }
        KeyCode::Char('c') => {
            let list = current_filtered_apps(state);
            if let Some(&app) = list.get(state.selected) {
                if app.cache_paths.is_empty() {
                    state.status_line = format!("No cache directories found for `{}`", app.name);
                } else {
                    state.apps.confirm_action = Some(PendingAppAction::ClearCache(app.clone()));
                }
            }
        }
        KeyCode::Char('x') => {
            let list = current_filtered_apps(state);
            if let Some(&app) = list.get(state.selected) {
                if app.cache_paths.is_empty() && app.storage_paths.is_empty() {
                    state.status_line = format!(
                        "No user cache or app storage directories found for `{}`",
                        app.name
                    );
                } else {
                    state.apps.confirm_action = Some(PendingAppAction::ClearStorage(app.clone()));
                }
            }
        }
        KeyCode::Char('d') | KeyCode::Delete => {
            let list = current_filtered_apps(state);
            if let Some(&app) = list.get(state.selected) {
                if app.is_protected {
                    state.status_line = format!(
                        "Guardrail blocked uninstalling protected core package `{}`",
                        app.package_name.as_deref().unwrap_or(&app.name)
                    );
                } else {
                    state.apps.confirm_action = Some(PendingAppAction::UninstallAll(app.clone()));
                }
            }
        }
        _ => {}
    }
}

async fn perform_app_action(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
    no_daemon: bool,
    action: PendingAppAction,
) {
    let banner = match &action {
        PendingAppAction::ClearCache(app) => format!("Clearing cache for `{}`...", app.name),
        PendingAppAction::ClearStorage(app) => {
            format!("Clearing app storage & cache for `{}`...", app.name)
        }
        PendingAppAction::UninstallAll(app) => {
            format!("Uninstalling `{}` and removing all app data...", app.name)
        }
    };
    state.apps.busy_banner = Some(banner);
    let _ = terminal.draw(|f| draw_ui(f, state));

    let res_msg = match action {
        PendingAppAction::ClearCache(app) => match client::clean_app_cache(&app).await {
            Ok((cnt, freed)) => Ok(format!(
                "Cleared {cnt} cache path(s) for `{}` ({} freed)",
                app.name,
                format_bytes_iec(freed)
            )),
            Err(e) => Err(e),
        },
        PendingAppAction::ClearStorage(app) => match client::clean_app_storage(&app).await {
            Ok((cnt, freed)) => Ok(format!(
                "Cleared {cnt} cache/storage path(s) for `{}` ({} freed)",
                app.name,
                format_bytes_iec(freed)
            )),
            Err(e) => Err(e),
        },
        PendingAppAction::UninstallAll(app) => {
            match client::remove_app_completely(&app, false, true).await {
                Ok(res) => Ok(format!(
                    "Removed `{}` completely (~{} reclaimed)",
                    res.app_name,
                    format_bytes_iec(res.total_bytes_reclaimed)
                )),
                Err(e) => Err(e),
            }
        }
    };

    state.apps.busy_banner = None;
    match res_msg {
        Ok(msg) => {
            perform_apps_scan(terminal, state).await;
            if let Ok(next) = client::fetch_snapshot(no_daemon).await {
                state.snapshot = next;
            }
            state.status_line = msg;
        }
        Err(e) => {
            state.status_line = format!("App action failed: {e}");
        }
    }
}

async fn scan_default_cleanup(no_daemon: bool) -> Result<ActionPlan> {
    client::scan_cleanup(
        no_daemon,
        storage_core::cleanup::default_cleanup_targets(),
        3,
    )
    .await
}

async fn refresh_cleanup_state(state: &mut AppState, no_daemon: bool) {
    if let Ok(plan) = scan_default_cleanup(no_daemon).await {
        state.cleanup_checked = vec![true; plan.items.len()];
        state.plan = Some(plan);
        state.selected = 0;
    }
}

fn handle_cleanup_key(state: &mut AppState, code: KeyCode) {
    let Some(plan) = state.plan.as_ref() else {
        return;
    };
    if plan.items.is_empty() {
        return;
    }
    let idx = state.selected.min(plan.items.len() - 1);
    match code {
        KeyCode::Char(' ') => {
            if let Some(flag) = state.cleanup_checked.get_mut(idx) {
                *flag = !*flag;
            }
        }
        KeyCode::Char('a') => {
            let any_unchecked = state.cleanup_checked.iter().any(|&v| !v);
            state.cleanup_checked.fill(any_unchecked);
        }
        KeyCode::Char('d') => {
            let item = plan.items[idx].clone();
            match build_action_plan(
                vec![item],
                plan.keep_versions,
                now_epoch_secs(),
                DEFAULT_PLAN_TTL_SECS,
            ) {
                Ok(exec_plan) => state.confirm_cleanup = Some(exec_plan),
                Err(e) => state.status_line = format!("Failed to build plan: {e}"),
            }
        }
        KeyCode::Enter | KeyCode::Char('x') => {
            let selected_items: Vec<_> = plan
                .items
                .iter()
                .enumerate()
                .filter(|(i, _)| state.cleanup_checked.get(*i).copied().unwrap_or(false))
                .map(|(_, item)| item.clone())
                .collect();
            if selected_items.is_empty() {
                state.status_line =
                    "No cleanup items checked (press Space to toggle or 'd' for current row)"
                        .to_string();
                return;
            }
            match build_action_plan(
                selected_items,
                plan.keep_versions,
                now_epoch_secs(),
                DEFAULT_PLAN_TTL_SECS,
            ) {
                Ok(exec_plan) => state.confirm_cleanup = Some(exec_plan),
                Err(e) => state.status_line = format!("Failed to build plan: {e}"),
            }
        }
        _ => {}
    }
}

async fn perform_cleanup_exec(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
    no_daemon: bool,
    exec_plan: ActionPlan,
) {
    state.cleaning_banner = Some(format!(
        "Cleaning {} item(s) (~{})...",
        exec_plan.items.len(),
        format_bytes_iec(exec_plan.total_reclaimable_bytes)
    ));
    let _ = terminal.draw(|f| draw_ui(f, state));

    match client::execute_cleanup_plan(&exec_plan, true).await {
        Ok(res) => {
            refresh_cleanup_state(state, no_daemon).await;
            if let Ok(next) = client::fetch_snapshot(no_daemon).await {
                state.snapshot = next;
            }
            state.status_line = format!(
                "Reclaimed {} across {} item(s)",
                format_bytes_iec(res.reclaimed_bytes_estimated),
                res.executed_items
            );
        }
        Err(e) => {
            state.status_line = format!("Cleanup failed: {e}");
        }
    }
    state.cleaning_banner = None;
}

async fn perform_scan(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
    no_daemon: bool,
    target: &str,
    force_refresh: bool,
) {
    state.analyzer.scanning_target = Some(target.to_string());
    state.status_line = format!("Scanning {target}...");
    let _ = terminal.draw(|f| draw_ui(f, state));

    let opts = ScanOptions {
        root: PathBuf::from(target),
        one_file_system: true,
        apparent_size: state.analyzer.apparent_size,
        excludes: Vec::new(),
        follow_symlinks: false,
    };

    match client::analyze_path(no_daemon, &opts, force_refresh).await {
        Ok(report) => {
            state.analyzer.current_path = report.root.clone();
            state.analyzer.ext_filter = None;
            state.analyzer.search_query.clear();
            state.analyzer.ext_focus = false;
            state.analyzer.ext_selected = 0;
            state.selected = 0;
            state.status_line = default_footer_hint(ActiveTab::Analyzer);
            state.analyzer.report = Some(report);
        }
        Err(e) => {
            state.status_line = format!("Scan failed for {target}: {e}");
        }
    }
    state.analyzer.scanning_target = None;
}

async fn handle_analyzer_key(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    state: &mut AppState,
    no_daemon: bool,
    code: KeyCode,
    modifiers: KeyModifiers,
) {
    if state.analyzer.report.is_none() {
        match code {
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
                if let Some(m) = state.snapshot.mounts.get(state.analyzer.picker_selected) {
                    let target = m.mount_point.clone();
                    perform_scan(terminal, state, no_daemon, &target, false).await;
                }
            }
            KeyCode::Char('.') => {
                perform_scan(terminal, state, no_daemon, ".", false).await;
            }
            _ => {}
        }
        return;
    }

    match code {
        KeyCode::Char('m') => {
            state.analyzer.report = None;
            state.analyzer.current_path.clear();
            state.analyzer.ext_filter = None;
            state.analyzer.ext_focus = false;
            state.selected = 0;
        }
        KeyCode::Char('s') if !modifiers.contains(KeyModifiers::SHIFT) => {
            state.analyzer.sort = state.analyzer.sort.next();
            state.selected = 0;
        }
        KeyCode::Char('S') => {
            state.analyzer.ascending = !state.analyzer.ascending;
            state.selected = 0;
        }
        KeyCode::Char('t') => {
            state.analyzer.entry_type = state.analyzer.entry_type.next();
            state.selected = 0;
        }
        KeyCode::Char('f') => {
            state.analyzer.flat = !state.analyzer.flat;
            state.selected = 0;
        }
        KeyCode::Char('a') => {
            state.analyzer.apparent_size = !state.analyzer.apparent_size;
            state.selected = 0;
        }
        KeyCode::Char('e') => {
            state.analyzer.ext_focus = !state.analyzer.ext_focus;
        }
        KeyCode::Char('/') => {
            state.analyzer.search_mode = true;
            state.status_line =
                "Filter (name or ext): type to search, Enter to apply, Esc to clear".to_string();
        }
        KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => {
            if state.analyzer.ext_focus {
                let exts = current_analyzer_extensions(state);
                if let Some(ext) = exts.get(state.analyzer.ext_selected) {
                    if state.analyzer.ext_filter.as_deref() == Some(ext.extension.as_str()) {
                        state.analyzer.ext_filter = None;
                    } else {
                        state.analyzer.ext_filter = Some(ext.extension.clone());
                    }
                    state.analyzer.ext_focus = false;
                    state.selected = 0;
                }
            } else {
                let entries = current_analyzer_entries(state);
                if let Some(entry) = entries.get(state.selected) {
                    if entry.is_dir {
                        state.analyzer.current_path = entry.path.clone();
                        state.selected = 0;
                        state.analyzer.ext_selected = 0;
                    }
                }
            }
        }
        KeyCode::Backspace | KeyCode::Char('h') | KeyCode::Left => {
            if state.analyzer.ext_focus {
                state.analyzer.ext_focus = false;
                return;
            }
            if let Some(ref rep) = state.analyzer.report {
                if state.analyzer.current_path == rep.root {
                    state.analyzer.report = None;
                    state.analyzer.current_path.clear();
                    state.selected = 0;
                } else if let Some(parent) = Path::new(&state.analyzer.current_path).parent() {
                    let parent_str = parent.to_string_lossy().into_owned();
                    if find_node_by_path(&rep.tree, &parent_str).is_some() {
                        state.analyzer.current_path = parent_str;
                    } else {
                        state.analyzer.current_path = rep.root.clone();
                    }
                    state.selected = 0;
                    state.analyzer.ext_selected = 0;
                }
            }
        }
        KeyCode::Char('d') if !state.analyzer.ext_focus => {
            let entries = current_analyzer_entries(state);
            if let Some(entry) = entries.get(state.selected) {
                if client::is_protected_analyzer_path(Path::new(&entry.path)) {
                    state.status_line = format!(
                        "Guardrail blocked deleting protected system path `{}`",
                        entry.path
                    );
                } else {
                    state.analyzer.confirm_trash = Some(entry.path.clone());
                }
            }
        }
        _ => {}
    }
}

fn current_analyzer_node(state: &AppState) -> Option<&FsNode> {
    let rep = state.analyzer.report.as_ref()?;
    find_node_by_path(&rep.tree, &state.analyzer.current_path).or(Some(&rep.tree))
}

fn current_analyzer_entries(state: &AppState) -> Vec<AnalyzeEntry> {
    let Some(node) = current_analyzer_node(state) else {
        return Vec::new();
    };
    let ext_filter = state
        .analyzer
        .ext_filter
        .as_ref()
        .map(|e| vec![e.clone()])
        .unwrap_or_default();
    let query = AnalyzeQuery {
        sort: state.analyzer.sort,
        ascending: state.analyzer.ascending,
        entry_type: state.analyzer.entry_type,
        flat: state.analyzer.flat,
        depth: 1,
        top: None,
        min_size: None,
        ext_filter,
        apparent_size: state.analyzer.apparent_size,
        name_filter: if state.analyzer.search_query.is_empty() {
            None
        } else {
            Some(state.analyzer.search_query.clone())
        },
    };
    query_entries(node, &query)
}

fn current_analyzer_extensions(state: &AppState) -> Vec<ExtensionStat> {
    let Some(node) = current_analyzer_node(state) else {
        return Vec::new();
    };
    compute_extensions(
        node,
        state.analyzer.apparent_size,
        if state.analyzer.apparent_size {
            AnalyzeSort::Apparent
        } else {
            AnalyzeSort::Size
        },
        false,
        Some(50),
    )
}

fn severity_color(sev: HealthSeverity) -> Color {
    match sev {
        HealthSeverity::Ok => Color::Green,
        HealthSeverity::Warning => Color::Yellow,
        HealthSeverity::Critical => Color::Red,
        HealthSeverity::Busy => Color::Cyan,
    }
}

fn draw_ui(frame: &mut Frame, state: &AppState) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(frame.area());

    let titles = [
        "[1] Overview",
        "[2] Devices",
        "[3] Btrfs",
        "[4] Cleanup",
        "[5] Analyzer",
        "[6] Apps",
    ];
    let tabs = Tabs::new(titles.iter().map(|t| Line::from(*t)).collect::<Vec<_>>())
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" foldblock-tui "),
        )
        .select(state.tab as usize)
        .highlight_style(
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, chunks[0]);

    match state.tab {
        ActiveTab::Overview => draw_overview(frame, chunks[1], state),
        ActiveTab::Devices => draw_devices(frame, chunks[1], state),
        ActiveTab::Btrfs => draw_btrfs(frame, chunks[1], state),
        ActiveTab::Cleanup => draw_cleanup(frame, chunks[1], state),
        ActiveTab::Analyzer => draw_analyzer(frame, chunks[1], state),
        ActiveTab::Applications => draw_applications(frame, chunks[1], state),
    }

    let footer_text = if state.analyzer.search_mode && state.tab == ActiveTab::Analyzer {
        Line::from(vec![
            Span::styled(
                " FILTER ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(" /{}", state.analyzer.search_query)),
        ])
    } else if state.apps.search_mode && state.tab == ActiveTab::Applications {
        Line::from(vec![
            Span::styled(
                " SEARCH ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(" /{}", state.apps.search_query)),
        ])
    } else {
        let mut spans = vec![
            Span::styled(
                format!(
                    " {} ",
                    state.snapshot.overall_severity.as_str().to_uppercase()
                ),
                Style::default()
                    .fg(severity_color(state.snapshot.overall_severity))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" | "),
            Span::raw(&state.status_line),
        ];
        if let Some(ver) = state
            .cached_update
            .as_ref()
            .filter(|u| u.update_available)
            .and_then(|u| u.latest_version.as_deref())
        {
            spans.push(Span::raw("  |  "));
            spans.push(Span::styled(
                format!("v{ver} available · storagectl update --open"),
                Style::default().fg(Color::DarkGray),
            ));
        }
        Line::from(spans)
    };
    let footer = Paragraph::new(footer_text).block(Block::default().borders(Borders::ALL));
    frame.render_widget(footer, chunks[2]);

    if let Some(ref action) = state.apps.confirm_action {
        draw_app_confirm_modal(frame, action);
    } else if let Some(ref msg) = state.apps.busy_banner {
        draw_cleaning_modal(frame, msg);
    } else if let Some(ref exec_plan) = state.confirm_cleanup {
        draw_cleanup_confirm_modal(frame, exec_plan);
    } else if let Some(ref msg) = state.cleaning_banner {
        draw_cleaning_modal(frame, msg);
    } else if let Some(ref target) = state.analyzer.confirm_trash {
        draw_confirm_modal(frame, target);
    } else if let Some(ref scanning) = state.analyzer.scanning_target {
        draw_scanning_modal(frame, scanning);
    }
}

fn draw_overview(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(7)])
        .split(area);

    let rows: Vec<Row> = state
        .snapshot
        .mounts
        .iter()
        .map(|m| {
            let inode_str = if m.total_inodes > 0 {
                format!(
                    "{:.0}%",
                    (m.used_inodes as f64 / m.total_inodes as f64) * 100.0
                )
            } else {
                "-".to_string()
            };
            Row::new(vec![
                Cell::from(m.mount_point.clone()),
                Cell::from(m.fs_type.clone()),
                Cell::from(format_bytes_iec(m.used_bytes)),
                Cell::from(format_bytes_iec(m.available_bytes)),
                Cell::from(format_bytes_iec(m.total_bytes)),
                Cell::from(format!("{:.1}%", m.used_percent)),
                Cell::from(inode_str),
                Cell::from(render_usage_bar(m.used_percent, 12)),
                Cell::from(Span::styled(
                    m.severity.as_str().to_string(),
                    Style::default().fg(severity_color(m.severity)),
                )),
                Cell::from(m.subvolume.clone().unwrap_or_else(|| "-".to_string())),
            ])
        })
        .collect();

    let count = rows.len();
    let mut table_state = TableState::default();
    let selected_idx = if count > 0 {
        let idx = state.selected.min(count - 1);
        table_state.select(Some(idx));
        Some(idx)
    } else {
        None
    };

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(18),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(15),
            Constraint::Length(9),
            Constraint::Percentage(12),
        ],
    )
    .header(
        Row::new([
            "Mount", "FS", "Used", "Avail", "Total", "Use%", "Inode%", "Usage", "State", "Subvol",
        ])
        .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Filesystems "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    frame.render_stateful_widget(table, split[0], &mut table_state);

    let mut detail_lines = Vec::new();
    if let Some(m) = selected_idx.and_then(|i| state.snapshot.mounts.get(i)) {
        let reserved_note = if m.reserved_bytes > 0 {
            format!(" | Reserved: {}", format_bytes_iec(m.reserved_bytes))
        } else {
            String::new()
        };
        let inode_note = if m.total_inodes > 0 {
            format!(" | Inodes: {}/{}", m.used_inodes, m.total_inodes)
        } else {
            String::new()
        };
        detail_lines.push(Line::from(format!(
            "Source: {} ({}){}{}",
            m.source, m.fs_type, reserved_note, inode_note
        )));
        if !m.mount_options.is_empty() {
            detail_lines.push(Line::from(format!(
                "Options: {}",
                m.mount_options.join(",")
            )));
        }
    }
    if state.snapshot.alerts.is_empty() {
        detail_lines.push(Line::from(Span::styled(
            "Alerts: none (all monitored filesystems healthy)",
            Style::default().fg(Color::Green),
        )));
    } else {
        for alert in state.snapshot.alerts.iter().take(2) {
            detail_lines.push(Line::from(Span::styled(
                format!(
                    "! [{}] {}",
                    alert.severity.as_str().to_uppercase(),
                    alert.message
                ),
                Style::default().fg(severity_color(alert.severity)),
            )));
        }
    }

    let details = Paragraph::new(detail_lines)
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Mount Details & Alerts (Press Enter to analyze) "),
        );
    frame.render_widget(details, split[1]);
}

fn flatten_devices_indented(devices: &[BlockDevice]) -> Vec<DeviceTreeRow<'_>> {
    fn walk<'a>(
        devs: &'a [BlockDevice],
        prefix: &str,
        is_root: bool,
        out: &mut Vec<DeviceTreeRow<'a>>,
    ) {
        for (idx, d) in devs.iter().enumerate() {
            let is_last = idx + 1 == devs.len();
            let display = if is_root {
                d.path.clone()
            } else {
                let branch = if is_last { "└─ " } else { "├─ " };
                format!("{prefix}{branch}{}", d.name)
            };
            out.push(DeviceTreeRow {
                display_path: display,
                device: d,
            });
            let next_prefix = if is_root {
                String::new()
            } else if is_last {
                format!("{prefix}   ")
            } else {
                format!("{prefix}│  ")
            };
            walk(&d.children, &next_prefix, false, out);
        }
    }
    let mut out = Vec::new();
    walk(devices, "", true, &mut out);
    out
}

fn read_sysfs_device_info(kname: &str) -> String {
    let base = Path::new("/sys/block").join(kname);
    if !base.exists() {
        return String::new();
    }
    let mut parts = Vec::new();
    if let Ok(rot) = std::fs::read_to_string(base.join("queue/rotational")) {
        parts.push(if rot.trim() == "0" { "SSD" } else { "HDD" }.to_string());
    }
    if let Ok(disc) = std::fs::read_to_string(base.join("queue/discard_max_bytes")) {
        if disc.trim().parse::<u64>().unwrap_or(0) > 0 {
            parts.push("TRIM: yes".to_string());
        }
    }
    if let Ok(sched) = std::fs::read_to_string(base.join("queue/scheduler")) {
        if let Some(active) = sched
            .split_whitespace()
            .find(|s| s.starts_with('[') && s.ends_with(']'))
        {
            parts.push(format!("Sched: {}", active.trim_matches(&['[', ']'][..])));
        }
    }
    parts.join(" | ")
}

fn draw_devices(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(6)])
        .split(area);

    let flat = flatten_devices_indented(&state.snapshot.devices);
    let rows: Vec<Row> = flat
        .iter()
        .map(|row| {
            let d = row.device;
            Row::new(vec![
                Cell::from(row.display_path.clone()),
                Cell::from(d.dev_type.clone()),
                Cell::from(d.fstype.clone().unwrap_or_else(|| "-".to_string())),
                Cell::from(d.size.map(format_bytes_iec).unwrap_or_else(|| "-".into())),
                Cell::from(if d.rm { "yes" } else { "no" }),
                Cell::from(
                    d.label
                        .as_deref()
                        .or(d.model.as_deref())
                        .unwrap_or("-")
                        .to_string(),
                ),
                Cell::from(d.mountpoints.join(",")),
            ])
        })
        .collect();

    let count = rows.len();
    let mut table_state = TableState::default();
    let selected_idx = if count > 0 {
        let idx = state.selected.min(count - 1);
        table_state.select(Some(idx));
        Some(idx)
    } else {
        None
    };

    let table = Table::new(
        rows,
        [
            Constraint::Length(24),
            Constraint::Length(7),
            Constraint::Length(11),
            Constraint::Length(10),
            Constraint::Length(4),
            Constraint::Length(24),
            Constraint::Min(14),
        ],
    )
    .header(
        Row::new([
            "Device",
            "Type",
            "FS",
            "Size",
            "RM",
            "Label / Model",
            "Mountpoints",
        ])
        .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Block Devices "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    frame.render_stateful_widget(table, split[0], &mut table_state);

    let mut info_lines = Vec::new();
    if let Some(row) = selected_idx.and_then(|i| flat.get(i)) {
        let d = row.device;
        info_lines.push(Line::from(format!(
            "Path: {} | UUID: {} | PARTUUID: {}",
            d.path,
            d.uuid.as_deref().unwrap_or("-"),
            d.partuuid.as_deref().unwrap_or("-")
        )));
        let sysfs_note = read_sysfs_device_info(&d.kname);
        info_lines.push(Line::from(format!(
            "Transport: {} | Serial: {} | RO: {}{}",
            d.tran.as_deref().unwrap_or("-"),
            d.serial.as_deref().unwrap_or("-"),
            if d.ro { "yes" } else { "no" },
            if sysfs_note.is_empty() {
                String::new()
            } else {
                format!(" | {sysfs_note}")
            }
        )));
    }
    let details = Paragraph::new(info_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Device Details "),
    );
    frame.render_widget(details, split[1]);
}

fn draw_btrfs(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let btrfs_mounts: Vec<_> = state
        .snapshot
        .mounts
        .iter()
        .filter(|m| m.capabilities.supports_subvolumes)
        .collect();

    let text = if btrfs_mounts.is_empty() {
        vec![
            Line::from("No mounted Btrfs filesystems detected on this host."),
            Line::from("Your mounted filesystems are ext4/vfat; Btrfs subvolume and Snapper queries are skipped gracefully."),
        ]
    } else {
        btrfs_mounts
            .iter()
            .map(|m| {
                Line::from(format!(
                    "{} (subvol: {}) — {} used / {} total",
                    m.mount_point,
                    m.subvolume.as_deref().unwrap_or("-"),
                    format_bytes_iec(m.used_bytes),
                    format_bytes_iec(m.total_bytes),
                ))
            })
            .collect()
    };

    let p = Paragraph::new(text).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Btrfs & Snapper "),
    );
    frame.render_widget(p, area);
}

fn draw_cleanup(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let Some(plan) = &state.plan else {
        let p = Paragraph::new("No cleanup items scanned.")
            .block(Block::default().borders(Borders::ALL).title(" Cleanup "));
        frame.render_widget(p, area);
        return;
    };

    if plan.items.is_empty() {
        let p = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "No reclaimable cache or journal items found — everything is clean!",
                Style::default().fg(Color::Green),
            )),
            Line::from("Press [r] to rescan."),
        ])
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Cleanup Plan — 0 B Reclaimable "),
        );
        frame.render_widget(p, area);
        return;
    }

    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(8), Constraint::Length(6)])
        .split(area);

    let rows: Vec<Row> = plan
        .items
        .iter()
        .enumerate()
        .map(|(idx, i)| {
            let checked = state.cleanup_checked.get(idx).copied().unwrap_or(false);
            let marker = if checked { "[x]" } else { "[ ]" };
            let marker_style = if checked {
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            Row::new(vec![
                Cell::from(Span::styled(marker, marker_style)),
                Cell::from(i.target.as_str().to_string()),
                Cell::from(format!("{:?}", i.risk_tier)),
                Cell::from(format_bytes_iec(i.reclaimable_bytes)),
                Cell::from(if i.requires_root { "yes" } else { "no" }),
                Cell::from(i.path.clone()),
                Cell::from(i.description.clone()),
            ])
        })
        .collect();

    let count = rows.len();
    let mut table_state = TableState::default();
    let selected_idx = if count > 0 {
        let idx = state.selected.min(count - 1);
        table_state.select(Some(idx));
        Some(idx)
    } else {
        None
    };

    let selected_bytes: u64 = plan
        .items
        .iter()
        .enumerate()
        .filter(|(i, _)| state.cleanup_checked.get(*i).copied().unwrap_or(false))
        .map(|(_, item)| item.reclaimable_bytes)
        .sum();
    let selected_count = state.cleanup_checked.iter().filter(|&&v| v).count();

    let table = Table::new(
        rows,
        [
            Constraint::Length(5),
            Constraint::Length(9),
            Constraint::Length(8),
            Constraint::Length(10),
            Constraint::Length(5),
            Constraint::Percentage(28),
            Constraint::Min(20),
        ],
    )
    .header(
        Row::new([
            "Sel",
            "Target",
            "Risk",
            "Reclaim",
            "Root",
            "Path",
            "Description",
        ])
        .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(Block::default().borders(Borders::ALL).title(format!(
        " Cleanup Plan ({}) — Selected: {}/{} ({}) / Total: {} ",
        &plan.plan_digest[..12],
        selected_count,
        plan.items.len(),
        format_bytes_iec(selected_bytes),
        format_bytes_iec(plan.total_reclaimable_bytes)
    )))
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    frame.render_stateful_widget(table, split[0], &mut table_state);

    let mut detail_lines = Vec::new();
    if let Some(item) = selected_idx.and_then(|i| plan.items.get(i)) {
        detail_lines.push(Line::from(format!(
            "Target: {} | Path: {} | Root/Polkit: {}",
            item.target.as_str(),
            item.path,
            if item.requires_root { "yes" } else { "no" }
        )));
        detail_lines.push(Line::from(format!("Action: {}", item.command_hint)));
    }
    detail_lines.push(Line::from(Span::styled(
        "Press [Space] to toggle row, [d] to delete/reclaim row now, [Enter]/[x] to reclaim all checked rows.",
        Style::default().fg(Color::Cyan),
    )));
    let details = Paragraph::new(detail_lines)
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Cleanup Item Details "),
        );
    frame.render_widget(details, split[1]);
}

fn draw_analyzer(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let Some(report) = &state.analyzer.report else {
        draw_analyzer_mount_picker(frame, area, state);
        return;
    };

    let vsplit = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(8)])
        .split(area);

    let current_node = current_analyzer_node(state).unwrap_or(&report.tree);
    let node_size = if state.analyzer.apparent_size {
        current_node.apparent_bytes
    } else {
        current_node.allocated_bytes
    };
    let mut meta_parts = vec![
        format!(
            "Path: {} ({})",
            state.analyzer.current_path,
            report.fs_type.as_deref().unwrap_or("fs")
        ),
        format!(
            "Size: {} ({})",
            format_bytes_iec(node_size),
            if state.analyzer.apparent_size {
                "apparent"
            } else {
                "alloc"
            }
        ),
        format!(
            "Sort: {} {}",
            state.analyzer.sort.as_str(),
            if state.analyzer.ascending {
                "↑"
            } else {
                "↓"
            }
        ),
        format!("Type: {}", state.analyzer.entry_type.as_str()),
    ];
    if state.analyzer.flat {
        meta_parts.push("Flat".to_string());
    }
    if let Some(unacc) = report.unaccounted_bytes {
        if state.analyzer.current_path == report.root {
            meta_parts.push(format!("Unaccounted: {}", format_bytes_iec(unacc)));
        }
    }
    if let Some(ref ext) = state.analyzer.ext_filter {
        meta_parts.push(format!("Ext: {ext}"));
    }
    if !state.analyzer.search_query.is_empty() {
        meta_parts.push(format!("Filter: '{}'", state.analyzer.search_query));
    }
    if report.skipped_count > 0 {
        meta_parts.push(format!("Skipped(EACCES): {}", report.skipped_count));
    }

    let header = Paragraph::new(meta_parts.join("  |  ")).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Disk Analyzer "),
    );
    frame.render_widget(header, vsplit[0]);

    let hsplit = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(65), Constraint::Percentage(35)])
        .split(vsplit[1]);

    // Left pane: Files & Directories
    let entries = current_analyzer_entries(state);
    let left_rows: Vec<Row> = entries
        .iter()
        .map(|e| {
            let display_name = if state.analyzer.flat {
                e.path
                    .strip_prefix(state.analyzer.current_path.trim_end_matches('/'))
                    .map(|s| s.trim_start_matches('/').to_string())
                    .unwrap_or_else(|| e.name.clone())
            } else if e.is_dir {
                format!("{}/", e.name)
            } else {
                e.name.clone()
            };
            let name_style = if e.is_dir {
                Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            Row::new(vec![
                Cell::from(format_bytes_iec(e.size_bytes)),
                Cell::from(format!("{:>5.1}%", e.percentage)),
                Cell::from(e.file_count.to_string()),
                Cell::from(if e.is_dir { "dir" } else { "file" }),
                Cell::from(render_usage_bar(e.percentage, 12)),
                Cell::from(Span::styled(display_name, name_style)),
            ])
        })
        .collect();

    let mut left_state = TableState::default();
    if !left_rows.is_empty() {
        left_state.select(Some(state.selected.min(left_rows.len() - 1)));
    }
    let left_border_style = if !state.analyzer.ext_focus {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    };
    let left_table = Table::new(
        left_rows,
        [
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(8),
            Constraint::Length(5),
            Constraint::Length(15),
            Constraint::Min(15),
        ],
    )
    .header(
        Row::new(["Size", "%", "Items", "Type", "Usage", "Name"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(left_border_style)
            .title(" Directory & File Entries "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    frame.render_stateful_widget(left_table, hsplit[0], &mut left_state);

    // Right pane: WinDirStat Extension Breakdown scoped to current directory
    let exts = current_analyzer_extensions(state);
    let right_rows: Vec<Row> = exts
        .iter()
        .map(|ext| {
            let bytes = if state.analyzer.apparent_size {
                ext.apparent_bytes
            } else {
                ext.total_bytes
            };
            let is_active_filter =
                state.analyzer.ext_filter.as_deref() == Some(ext.extension.as_str());
            let ext_cell = if is_active_filter {
                Cell::from(Span::styled(
                    format!("* {}", ext.extension),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ))
            } else {
                Cell::from(ext.extension.clone())
            };
            Row::new(vec![
                ext_cell,
                Cell::from(format_bytes_iec(bytes)),
                Cell::from(format!("{:>5.1}%", ext.percentage)),
                Cell::from(ext.file_count.to_string()),
            ])
        })
        .collect();

    let mut right_state = TableState::default();
    if !right_rows.is_empty() {
        right_state.select(Some(state.analyzer.ext_selected.min(right_rows.len() - 1)));
    }
    let right_border_style = if state.analyzer.ext_focus {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    };
    let right_table = Table::new(
        right_rows,
        [
            Constraint::Min(10),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(7),
        ],
    )
    .header(
        Row::new(["Ext", "Size", "%", "Files"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(right_border_style)
            .title(" Extensions [e] "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    frame.render_stateful_widget(right_table, hsplit[1], &mut right_state);
}

fn draw_analyzer_mount_picker(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let rows: Vec<Row> = state
        .snapshot
        .mounts
        .iter()
        .map(|m| {
            Row::new(vec![
                Cell::from(m.mount_point.clone()),
                Cell::from(m.fs_type.clone()),
                Cell::from(format_bytes_iec(m.used_bytes)),
                Cell::from(format_bytes_iec(m.total_bytes)),
                Cell::from(format!("{:.1}%", m.used_percent)),
                Cell::from(render_usage_bar(m.used_percent, 14)),
                Cell::from(m.source.clone()),
            ])
        })
        .collect();

    let mut table_state = TableState::default();
    if !rows.is_empty() {
        table_state.select(Some(state.analyzer.picker_selected.min(rows.len() - 1)));
    }

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(20),
            Constraint::Length(8),
            Constraint::Length(11),
            Constraint::Length(11),
            Constraint::Length(7),
            Constraint::Length(17),
            Constraint::Percentage(25),
        ],
    )
    .header(
        Row::new(["Mount", "FS", "Used", "Total", "Use%", "Usage", "Source"])
            .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Select Filesystem to Analyze (Enter to scan, '.' for current dir) "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));

    frame.render_stateful_widget(table, area, &mut table_state);
}

fn draw_confirm_modal(frame: &mut Frame, target: &str) {
    let area = centered_rect(65, 22, frame.area());
    frame.render_widget(Clear, area);
    let text = vec![
        Line::from(Span::styled(
            "Move selected item to FreeDesktop Trash?",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(target),
        Line::from(""),
        Line::from("Press [y] to confirm, any other key to cancel."),
    ];
    let modal = Paragraph::new(text).wrap(Wrap { trim: true }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .title(" Confirm Trash "),
    );
    frame.render_widget(modal, area);
}

fn draw_cleanup_confirm_modal(frame: &mut Frame, exec_plan: &ActionPlan) {
    let area = centered_rect(70, 32, frame.area());
    frame.render_widget(Clear, area);
    let needs_root = exec_plan.items.iter().any(|i| i.requires_root);
    let mut text = vec![
        Line::from(Span::styled(
            format!(
                "Reclaim ~{} from {} cleanup item(s)?",
                format_bytes_iec(exec_plan.total_reclaimable_bytes),
                exec_plan.items.len()
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    for item in exec_plan.items.iter().take(5) {
        text.push(Line::from(format!(
            "  - [{}] {} ({})",
            item.target.as_str(),
            item.path,
            format_bytes_iec(item.reclaimable_bytes)
        )));
    }
    if exec_plan.items.len() > 5 {
        text.push(Line::from(format!(
            "  ... and {} more",
            exec_plan.items.len() - 5
        )));
    }
    if needs_root {
        text.push(Line::from(""));
        text.push(Line::from(Span::styled(
            "Note: Root items included — Polkit authentication will be requested.",
            Style::default().fg(Color::Cyan),
        )));
    }
    text.push(Line::from(""));
    text.push(Line::from(
        "Press [y] to delete & reclaim space, any other key to cancel.",
    ));
    let modal = Paragraph::new(text).wrap(Wrap { trim: true }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .title(" Confirm Cleanup Plan "),
    );
    frame.render_widget(modal, area);
}

fn draw_cleaning_modal(frame: &mut Frame, msg: &str) {
    let area = centered_rect(55, 18, frame.area());
    frame.render_widget(Clear, area);
    let modal = Paragraph::new(vec![
        Line::from(""),
        Line::from(msg),
        Line::from("Verifying digest and executing allowlisted cleanup targets."),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Reclaiming Space "),
    );
    frame.render_widget(modal, area);
}

fn draw_scanning_modal(frame: &mut Frame, target: &str) {
    let area = centered_rect(55, 18, frame.area());
    frame.render_widget(Clear, area);
    let modal = Paragraph::new(vec![
        Line::from(""),
        Line::from(format!("Scanning {target} (one-file-system)...")),
        Line::from("Building directory tree and extension statistics."),
    ])
    .block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Scanning "),
    );
    frame.render_widget(modal, area);
}

fn draw_applications(frame: &mut Frame, area: ratatui::layout::Rect, state: &AppState) {
    let split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(8),
            Constraint::Length(7),
        ])
        .split(area);

    let filtered = current_filtered_apps(state);
    let total_sum: u64 = filtered.iter().map(|a| a.total_bytes).sum();
    let cache_sum: u64 = filtered.iter().map(|a| a.cache_bytes).sum();
    let storage_sum: u64 = filtered.iter().map(|a| a.storage_bytes).sum();

    let mut header_parts = vec![
        format!("Scope: {} [t]", state.apps.filter_mode.as_str()),
        format!(
            "Sort: {} {} [s/S]",
            state.apps.sort_mode.as_str(),
            if state.apps.ascending { "↑" } else { "↓" }
        ),
        format!("Showing: {}", filtered.len()),
        format!(
            "Total: {} (Cache: {}, Storage: {})",
            format_bytes_iec(total_sum),
            format_bytes_iec(cache_sum),
            format_bytes_iec(storage_sum)
        ),
    ];
    if !state.apps.search_query.is_empty() {
        header_parts.push(format!("Search: '{}'", state.apps.search_query));
    }
    let header = Paragraph::new(header_parts.join("  |  ")).block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Installed Applications "),
    );
    frame.render_widget(header, split[0]);

    let rows: Vec<Row> = filtered
        .iter()
        .map(|app| {
            let prot_cell = if app.is_protected {
                Cell::from(Span::styled("core", Style::default().fg(Color::Red)))
            } else {
                Cell::from("-")
            };
            Row::new(vec![
                Cell::from(app.name.clone()),
                Cell::from(app.source.as_str().to_string()),
                Cell::from(app.version.clone()),
                Cell::from(format_bytes_iec(app.system_bytes)),
                Cell::from(format_bytes_iec(app.cache_bytes)),
                Cell::from(format_bytes_iec(app.storage_bytes)),
                Cell::from(format_bytes_iec(app.total_bytes)),
                prot_cell,
            ])
        })
        .collect();

    let mut table_state = TableState::default();
    let selected_idx = if !rows.is_empty() {
        let idx = state.selected.min(rows.len() - 1);
        table_state.select(Some(idx));
        Some(idx)
    } else {
        None
    };

    let table = Table::new(
        rows,
        [
            Constraint::Percentage(26),
            Constraint::Length(8),
            Constraint::Length(16),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(10),
            Constraint::Length(6),
        ],
    )
    .header(
        Row::new([
            "Application",
            "Source",
            "Version",
            "System",
            "Cache",
            "Storage",
            "Total",
            "Prot",
        ])
        .style(Style::default().add_modifier(Modifier::BOLD)),
    )
    .block(
        Block::default()
            .borders(Borders::ALL)
            .title(" Applications & Packages "),
    )
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED));
    frame.render_stateful_widget(table, split[1], &mut table_state);

    let mut detail_lines = Vec::new();
    if let Some(app) = selected_idx.and_then(|i| filtered.get(i)) {
        detail_lines.push(Line::from(format!(
            "{} | Pkg: {} | {}",
            app.name,
            app.package_name.as_deref().unwrap_or("local"),
            app.description
        )));
        let cache_list = if app.cache_paths.is_empty() {
            "none".to_string()
        } else {
            app.cache_paths
                .iter()
                .map(|p| format!("{} ({})", p.path, format_bytes_iec(p.size_bytes)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let storage_list = if app.storage_paths.is_empty() {
            "none".to_string()
        } else {
            app.storage_paths
                .iter()
                .map(|p| format!("{} ({})", p.path, format_bytes_iec(p.size_bytes)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        detail_lines.push(Line::from(format!("Cache [c]: {cache_list}")));
        detail_lines.push(Line::from(format!("App Storage [x]: {storage_list}")));
        detail_lines.push(Line::from(Span::styled(
            if app.is_protected {
                "Protected core package — uninstall [d] blocked; cache/storage actions remain guarded."
            } else {
                "Actions: [c] Clear Cache  [x] Clear Cache+Storage  [d] Uninstall Completely from Everywhere"
            },
            Style::default().fg(if app.is_protected {
                Color::Red
            } else {
                Color::Cyan
            }),
        )));
    } else {
        detail_lines.push(Line::from("No applications match current filter/search."));
    }

    let details = Paragraph::new(detail_lines)
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" Application Storage & Removal Details "),
        );
    frame.render_widget(details, split[2]);
}

fn draw_app_confirm_modal(frame: &mut Frame, action: &PendingAppAction) {
    let area = centered_rect(72, 38, frame.area());
    frame.render_widget(Clear, area);

    let (title, header_line, lines, needs_polkit) = match action {
        PendingAppAction::ClearCache(app) => {
            let mut l = Vec::new();
            for p in app.cache_paths.iter().take(6) {
                l.push(format!(
                    "  - {} ({})",
                    p.path,
                    format_bytes_iec(p.size_bytes)
                ));
            }
            (
                " Confirm Clear App Cache ",
                format!(
                    "Permanently delete cache for `{}` (~{} freed)?",
                    app.name,
                    format_bytes_iec(app.cache_bytes)
                ),
                l,
                false,
            )
        }
        PendingAppAction::ClearStorage(app) => {
            let mut l = Vec::new();
            for p in app
                .cache_paths
                .iter()
                .chain(app.storage_paths.iter())
                .take(7)
            {
                l.push(format!(
                    "  - [{}] {} ({})",
                    p.kind.as_str(),
                    p.path,
                    format_bytes_iec(p.size_bytes)
                ));
            }
            (
                " Confirm Clear App Storage ",
                format!(
                    "Permanently delete cache & config/data for `{}` (~{} freed)?",
                    app.name,
                    format_bytes_iec(app.cache_bytes.saturating_add(app.storage_bytes))
                ),
                l,
                false,
            )
        }
        PendingAppAction::UninstallAll(app) => {
            let mut l = Vec::new();
            if let Some(ref pkg) = app.package_name {
                l.push(format!(
                    "  - [{}] Uninstall package `{}` ({})",
                    app.source.as_str(),
                    pkg,
                    format_bytes_iec(app.system_bytes)
                ));
            }
            for p in app
                .local_artifact_paths
                .iter()
                .chain(app.cache_paths.iter())
                .chain(app.storage_paths.iter())
                .take(6)
            {
                l.push(format!(
                    "  - [{}] {} ({})",
                    p.kind.as_str(),
                    p.path,
                    format_bytes_iec(p.size_bytes)
                ));
            }
            let polkit = matches!(
                app.source,
                storage_core::apps::AppSourceKind::PacmanRepo
                    | storage_core::apps::AppSourceKind::AurForeign
            );
            (
                " Confirm Complete App Removal ",
                format!(
                    "Uninstall `{}` AND delete all cache/app storage (~{} total)?",
                    app.name,
                    format_bytes_iec(app.total_bytes)
                ),
                l,
                polkit,
            )
        }
    };

    let mut text = vec![
        Line::from(Span::styled(
            header_line,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ];
    for item in lines {
        text.push(Line::from(item));
    }
    if needs_polkit {
        text.push(Line::from(""));
        text.push(Line::from(Span::styled(
            "Polkit authentication will be requested to run `pacman -Rns`.",
            Style::default().fg(Color::Cyan),
        )));
    }
    text.push(Line::from(""));
    text.push(Line::from(
        "Press [y] to confirm permanent deletion, any other key to cancel.",
    ));

    let modal = Paragraph::new(text).wrap(Wrap { trim: true }).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Yellow))
            .title(title),
    );
    frame.render_widget(modal, area);
}

fn centered_rect(
    percent_x: u16,
    percent_y: u16,
    r: ratatui::layout::Rect,
) -> ratatui::layout::Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
