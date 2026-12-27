#[cfg(target_os = "linux")]
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::cleanup::directory_size_bytes;
use crate::error::{Result, StorageError};

const PROTECTED_SYSTEM_PACKAGES: &[&str] = &[
    "base",
    "bash",
    "coreutils",
    "dbus",
    "dbus-broker",
    "dbus-broker-units",
    "filesystem",
    "gcc-libs",
    "glibc",
    "grub",
    "hyprland",
    "initramfs",
    "libgcc",
    "linux",
    "linux-api-headers",
    "linux-cachyos",
    "linux-cachyos-headers",
    "linux-firmware",
    "mkinitcpio",
    "pacman",
    "polkit",
    "shadow",
    "storagemgr",
    "sudo",
    "systemd",
    "systemd-libs",
    "systemd-sysvcompat",
    "udisks2",
    "util-linux",
    "util-linux-libs",
    "wayland",
];

#[cfg(target_os = "linux")]
const CURATED_APP_ALIASES: &[(&str, &[&str])] = &[
    ("firefox", &["mozilla", "firefox"]),
    ("firefox-developer-edition", &["mozilla", "firefox"]),
    ("librewolf", &["librewolf"]),
    ("librewolf-bin", &["librewolf"]),
    ("google-chrome", &["google-chrome", "Google"]),
    ("google-chrome-dev", &["google-chrome-unstable", "Google"]),
    ("chromium", &["chromium"]),
    ("ungoogled-chromium-bin", &["chromium"]),
    ("brave-bin", &["BraveSoftware", "brave"]),
    ("brave-browser", &["BraveSoftware", "brave"]),
    ("vivaldi", &["vivaldi"]),
    ("waterfox-bin", &["waterfox"]),
    ("microsoft-edge-stable-bin", &["microsoft-edge"]),
    ("visual-studio-code-bin", &["Code", "vscode"]),
    ("code", &["Code", "vscode"]),
    ("vscodium-bin", &["VSCodium", "codium"]),
    ("vscodium", &["VSCodium", "codium"]),
    ("antigravity", &["Antigravity", "antigravity"]),
    ("antigravity-ide", &["antigravity-ide", "Antigravity"]),
    ("steam", &["Steam", "steam"]),
    ("lutris", &["lutris"]),
    ("spotify-launcher", &["spotify", "spotify-launcher"]),
    ("spotify", &["spotify"]),
    ("discord", &["discord"]),
    ("equibop-bin", &["equibop"]),
    ("equibop", &["equibop"]),
    ("vesktop-bin", &["vesktop"]),
    ("telegram-desktop", &["TelegramDesktop"]),
    ("obs-studio", &["obs-studio"]),
    ("gimp", &["GIMP"]),
    ("inkscape", &["inkscape"]),
    ("blender", &["blender"]),
    ("vlc", &["vlc"]),
    ("mpv", &["mpv"]),
    ("obsidian", &["obsidian"]),
    ("libreoffice-fresh", &["libreoffice"]),
    ("libreoffice-still", &["libreoffice"]),
    ("thunderbird", &["thunderbird"]),
    ("insomnia", &["Insomnia", "insomnia"]),
    ("github-desktop-bin", &["GitHub Desktop", "github-desktop"]),
    ("kitty", &["kitty"]),
    ("foot", &["foot"]),
    ("alacritty", &["alacritty"]),
    ("wine", &["wine"]),
    ("gwenview", &["gwenview"]),
    ("dolphin", &["dolphin"]),
    ("thunar", &["Thunar", "xfce4"]),
    ("neovim", &["nvim"]),
    (
        "metrolist",
        &["metrolist", "Metrolist", "metrolist-desktop"],
    ),
];

const NEVER_DELETE_SUBDIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".pki",
    ".local",
    ".config",
    ".cache",
    "bin",
    "applications",
    "systemd",
    "Trash",
    "caelestia",
    "hypr",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppSourceKind {
    PacmanRepo,
    AurForeign,
    Flatpak,
    LocalDesktop,
}

impl AppSourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PacmanRepo => "pacman",
            Self::AurForeign => "aur",
            Self::Flatpak => "flatpak",
            Self::LocalDesktop => "local",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppPathKind {
    Cache,
    Config,
    Data,
    State,
    FlatpakData,
    DesktopEntry,
    LocalBinary,
}

impl AppPathKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Cache => "cache",
            Self::Config => "config",
            Self::Data => "data",
            Self::State => "state",
            Self::FlatpakData => "flatpak",
            Self::DesktopEntry => "desktop",
            Self::LocalBinary => "binary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStoragePath {
    pub kind: AppPathKind,
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub package_name: Option<String>,
    pub version: String,
    pub description: String,
    pub source: AppSourceKind,
    pub is_gui_app: bool,
    pub is_explicit: bool,
    pub is_protected: bool,
    pub system_bytes: u64,
    pub cache_bytes: u64,
    pub storage_bytes: u64,
    pub total_bytes: u64,
    pub desktop_files: Vec<String>,
    pub cache_paths: Vec<AppStoragePath>,
    pub storage_paths: Vec<AppStoragePath>,
    pub local_artifact_paths: Vec<AppStoragePath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppFilterMode {
    GuiApps,
    ExplicitPackages,
    AllPackages,
}

impl AppFilterMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GuiApps => "GUI Apps",
            Self::ExplicitPackages => "Explicit Pkgs",
            Self::AllPackages => "All Pkgs",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::GuiApps => Self::ExplicitPackages,
            Self::ExplicitPackages => Self::AllPackages,
            Self::AllPackages => Self::GuiApps,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSortMode {
    TotalSize,
    SystemSize,
    CacheSize,
    StorageSize,
    Name,
}

impl AppSortMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::TotalSize => "total",
            Self::SystemSize => "system",
            Self::CacheSize => "cache",
            Self::StorageSize => "storage",
            Self::Name => "name",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::TotalSize => Self::SystemSize,
            Self::SystemSize => Self::CacheSize,
            Self::CacheSize => Self::StorageSize,
            Self::StorageSize => Self::Name,
            Self::Name => Self::TotalSize,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppDiscoveryEnv {
    pub pacman_local_dir: PathBuf,
    pub system_apps_dir: PathBuf,
    pub home_dir: PathBuf,
    pub xdg_cache_home: PathBuf,
    pub xdg_config_home: PathBuf,
    pub xdg_data_home: PathBuf,
    pub xdg_state_home: PathBuf,
    pub query_flatpak: bool,
}

impl AppDiscoveryEnv {
    #[cfg(target_os = "linux")]
    pub fn from_process_env() -> Self {
        let home_dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".cache"));
        let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".config"));
        let xdg_data_home = std::env::var_os("XDG_DATA_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".local/share"));
        let xdg_state_home = std::env::var_os("XDG_STATE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".local/state"));

        Self {
            pacman_local_dir: PathBuf::from("/var/lib/pacman/local"),
            system_apps_dir: PathBuf::from("/usr/share/applications"),
            home_dir,
            xdg_cache_home,
            xdg_config_home,
            xdg_data_home,
            xdg_state_home,
            query_flatpak: true,
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn from_process_env() -> Self {
        let home_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("AppData").join("Local"));
        let roaming_appdata = std::env::var_os("APPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("AppData").join("Roaming"));
        Self {
            pacman_local_dir: PathBuf::new(),
            system_apps_dir: PathBuf::new(),
            home_dir,
            xdg_cache_home: local_appdata.clone(),
            xdg_config_home: roaming_appdata,
            xdg_data_home: local_appdata.clone(),
            xdg_state_home: local_appdata,
            query_flatpak: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PacmanPkgDesc {
    pub name: String,
    pub version: String,
    pub description: String,
    pub size_bytes: u64,
    pub is_explicit: bool,
    pub is_foreign: bool,
}

#[derive(Debug, Clone)]
pub struct DesktopEntryMeta {
    pub name: String,
    pub exec: Option<String>,
    pub startup_wm_class: Option<String>,
    pub is_application: bool,
    pub hidden_or_nodisplay: bool,
}

pub fn is_protected_package(pkg: &str) -> bool {
    let lower = pkg.trim().to_ascii_lowercase();
    PROTECTED_SYSTEM_PACKAGES.contains(&lower.as_str())
        || lower.starts_with("linux-cachyos")
        || lower.starts_with("nvidia-utils")
        || lower.starts_with("lib32-glibc")
}

pub fn validate_pacman_package_name(pkg: &str) -> Result<()> {
    if pkg.is_empty() || pkg.len() > 128 {
        return Err(StorageError::InvalidArgument(
            "package name must be 1..=128 characters".to_string(),
        ));
    }
    if pkg.starts_with('-') {
        return Err(StorageError::InvalidArgument(
            "package name must not start with '-'".to_string(),
        ));
    }
    if !pkg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '+' | '-'))
    {
        return Err(StorageError::InvalidArgument(format!(
            "package name `{pkg}` contains invalid characters"
        )));
    }
    Ok(())
}

pub fn validate_flatpak_app_id(app_id: &str) -> Result<()> {
    if app_id.is_empty() || app_id.len() > 255 || app_id.starts_with('-') {
        return Err(StorageError::InvalidArgument(
            "invalid Flatpak application ID".to_string(),
        ));
    }
    if !app_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(StorageError::InvalidArgument(format!(
            "invalid Flatpak application ID `{app_id}`"
        )));
    }
    Ok(())
}

pub fn parse_pacman_desc(content: &str) -> Option<PacmanPkgDesc> {
    let mut section = "";
    let mut name = None;
    let mut version = None;
    let mut description = String::new();
    let mut size_bytes = 0u64;
    let mut reason: Option<u8> = None;
    let mut has_installed_db = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            section = "";
            continue;
        }
        if line.starts_with('%') && line.ends_with('%') {
            section = line;
            continue;
        }
        match section {
            "%NAME%" => name = Some(line.to_string()),
            "%VERSION%" => version = Some(line.to_string()),
            "%DESC%" => {
                if !description.is_empty() {
                    description.push(' ');
                }
                description.push_str(line);
            }
            "%SIZE%" => {
                if let Ok(sz) = line.parse::<u64>() {
                    size_bytes = sz;
                }
            }
            "%REASON%" => {
                reason = line.parse::<u8>().ok();
            }
            "%INSTALLED_DB%" => {
                has_installed_db = true;
            }
            _ => {}
        }
    }

    Some(PacmanPkgDesc {
        name: name?,
        version: version.unwrap_or_default(),
        description,
        size_bytes,
        is_explicit: reason != Some(1),
        is_foreign: !has_installed_db,
    })
}

pub fn parse_pacman_files(content: &str) -> Vec<String> {
    let mut in_files = false;
    let mut out = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            in_files = false;
            continue;
        }
        if line == "%FILES%" {
            in_files = true;
            continue;
        }
        if line.starts_with('%') && line.ends_with('%') {
            in_files = false;
            continue;
        }
        if in_files {
            out.push(line.to_string());
        }
    }
    out
}

pub fn parse_desktop_entry(content: &str) -> Option<DesktopEntryMeta> {
    let mut in_desktop_entry = false;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut startup_wm_class: Option<String> = None;
    let mut entry_type: Option<String> = None;
    let mut no_display = false;
    let mut hidden = false;

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Type" => entry_type = Some(val.to_string()),
            "Name" if name.is_none() => name = Some(val.to_string()),
            "Exec" if exec.is_none() => exec = Some(val.to_string()),
            "StartupWMClass" if startup_wm_class.is_none() => {
                startup_wm_class = Some(val.to_string());
            }
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    let is_application = entry_type.as_deref() == Some("Application");
    Some(DesktopEntryMeta {
        name: name?,
        exec,
        startup_wm_class,
        is_application,
        hidden_or_nodisplay: no_display || hidden,
    })
}

#[cfg(target_os = "linux")]
fn index_top_subdirs(dir: &Path) -> BTreeMap<String, (PathBuf, u64)> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_symlink() || !meta.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if NEVER_DELETE_SUBDIRS.contains(&name.as_str()) {
            continue;
        }
        let size = directory_size_bytes(&path);
        out.insert(name.to_ascii_lowercase(), (path, size));
    }
    out
}

#[cfg(target_os = "linux")]
fn extract_exec_basename(exec: &str) -> Option<String> {
    let first = exec
        .split_whitespace()
        .find(|tok| !tok.contains('=') && *tok != "env")?;
    let trimmed = first.trim_matches(|c| c == '"' || c == '\'');
    let p = Path::new(trimmed);
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
}

#[cfg(target_os = "linux")]
fn extract_exec_file_path(exec: &str) -> Option<PathBuf> {
    let trimmed = exec.trim();
    let candidate = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next()?
    } else if let Some(rest) = trimmed.strip_prefix('\'') {
        rest.split('\'').next()?
    } else {
        trimmed
            .split_whitespace()
            .find(|tok| !tok.contains('=') && *tok != "env")?
    };
    let p = PathBuf::from(candidate);
    if p.is_absolute() && p.exists() {
        Some(p)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn build_candidate_slugs(
    pkg_name: Option<&str>,
    display_name: &str,
    desktop_metas: &[(String, DesktopEntryMeta)],
) -> HashSet<String> {
    let mut slugs = HashSet::new();

    let mut add_slug = |raw: &str| {
        let s = raw.trim();
        if s.len() < 2 {
            return;
        }
        let lower = s.to_ascii_lowercase();
        slugs.insert(lower.clone());
        for suffix in ["-bin", "-git", "-nightly", "-appimage", ".desktop"] {
            if let Some(stripped) = lower.strip_suffix(suffix) {
                if stripped.len() >= 2 {
                    slugs.insert(stripped.to_string());
                }
            }
        }
    };

    if let Some(pkg) = pkg_name {
        add_slug(pkg);
        let lower_pkg = pkg.to_ascii_lowercase();
        for (alias_pkg, extras) in CURATED_APP_ALIASES {
            if *alias_pkg == lower_pkg {
                for ex in *extras {
                    add_slug(ex);
                }
            }
        }
    }

    add_slug(display_name);
    for (file_path, meta) in desktop_metas {
        if let Some(stem) = Path::new(file_path).file_stem() {
            add_slug(&stem.to_string_lossy());
        }
        add_slug(&meta.name);
        if let Some(ref wm) = meta.startup_wm_class {
            add_slug(wm);
        }
        if let Some(ref exec) = meta.exec {
            if let Some(base) = extract_exec_basename(exec) {
                add_slug(&base);
            }
        }
    }

    // Remove overly generic words that could falsely match unrelated folders
    for generic in [
        "app", "apps", "desktop", "launcher", "client", "editor", "viewer", "player", "terminal",
        "browser", "manager", "system", "settings", "python", "bash", "sh", "env",
    ] {
        slugs.remove(generic);
    }
    slugs
}

#[cfg(target_os = "linux")]
struct XdgIndex {
    cache: BTreeMap<String, (PathBuf, u64)>,
    config: BTreeMap<String, (PathBuf, u64)>,
    data: BTreeMap<String, (PathBuf, u64)>,
    state: BTreeMap<String, (PathBuf, u64)>,
    flatpak_var: BTreeMap<String, (PathBuf, u64)>,
    home_mozilla: Option<(PathBuf, u64)>,
    home_thunderbird: Option<(PathBuf, u64)>,
    paru_clones: BTreeMap<String, (PathBuf, u64)>,
    yay_clones: BTreeMap<String, (PathBuf, u64)>,
}

#[cfg(target_os = "linux")]
impl XdgIndex {
    fn scan(env: &AppDiscoveryEnv) -> Self {
        let mozilla_dir = env.home_dir.join(".mozilla");
        let home_mozilla = if mozilla_dir.is_dir() {
            let sz = directory_size_bytes(&mozilla_dir);
            Some((mozilla_dir, sz))
        } else {
            None
        };
        let tb_dir = env.home_dir.join(".thunderbird");
        let home_thunderbird = if tb_dir.is_dir() {
            let sz = directory_size_bytes(&tb_dir);
            Some((tb_dir, sz))
        } else {
            None
        };

        Self {
            cache: index_top_subdirs(&env.xdg_cache_home),
            config: index_top_subdirs(&env.xdg_config_home),
            data: index_top_subdirs(&env.xdg_data_home),
            state: index_top_subdirs(&env.xdg_state_home),
            flatpak_var: index_top_subdirs(&env.home_dir.join(".var/app")),
            home_mozilla,
            home_thunderbird,
            paru_clones: index_top_subdirs(&env.xdg_cache_home.join("paru/clone")),
            yay_clones: index_top_subdirs(&env.xdg_cache_home.join("yay")),
        }
    }

    fn collect_for_slugs(
        &self,
        slugs: &HashSet<String>,
        flatpak_id: Option<&str>,
    ) -> (Vec<AppStoragePath>, Vec<AppStoragePath>) {
        let mut cache_paths = Vec::new();
        let mut storage_paths = Vec::new();
        let mut seen_paths = HashSet::new();

        let mut push_matches = |map: &BTreeMap<String, (PathBuf, u64)>,
                                kind: AppPathKind,
                                target: &mut Vec<AppStoragePath>| {
            for slug in slugs {
                if let Some((path, size)) = map.get(slug) {
                    let p_str = path.to_string_lossy().into_owned();
                    if seen_paths.insert(p_str.clone()) {
                        target.push(AppStoragePath {
                            kind,
                            path: p_str,
                            size_bytes: *size,
                        });
                    }
                }
            }
        };

        push_matches(&self.cache, AppPathKind::Cache, &mut cache_paths);
        push_matches(&self.paru_clones, AppPathKind::Cache, &mut cache_paths);
        push_matches(&self.yay_clones, AppPathKind::Cache, &mut cache_paths);
        push_matches(&self.config, AppPathKind::Config, &mut storage_paths);
        push_matches(&self.data, AppPathKind::Data, &mut storage_paths);
        push_matches(&self.state, AppPathKind::State, &mut storage_paths);

        if slugs.contains("firefox") {
            if let Some((ref p, sz)) = self.home_mozilla {
                let s = p.to_string_lossy().into_owned();
                if seen_paths.insert(s.clone()) {
                    storage_paths.push(AppStoragePath {
                        kind: AppPathKind::Data,
                        path: s,
                        size_bytes: sz,
                    });
                }
            }
        }
        if slugs.contains("thunderbird") {
            if let Some((ref p, sz)) = self.home_thunderbird {
                let s = p.to_string_lossy().into_owned();
                if seen_paths.insert(s.clone()) {
                    storage_paths.push(AppStoragePath {
                        kind: AppPathKind::Data,
                        path: s,
                        size_bytes: sz,
                    });
                }
            }
        }

        if let Some(fp_id) = flatpak_id {
            if let Some((fp_root, _)) = self.flatpak_var.get(&fp_id.to_ascii_lowercase()) {
                let fp_cache = fp_root.join("cache");
                if fp_cache.is_dir() {
                    let s = fp_cache.to_string_lossy().into_owned();
                    if seen_paths.insert(s.clone()) {
                        cache_paths.push(AppStoragePath {
                            kind: AppPathKind::Cache,
                            path: s,
                            size_bytes: directory_size_bytes(&fp_cache),
                        });
                    }
                }
                for sub in ["config", "data"] {
                    let sub_path = fp_root.join(sub);
                    if sub_path.is_dir() {
                        let s = sub_path.to_string_lossy().into_owned();
                        if seen_paths.insert(s.clone()) {
                            storage_paths.push(AppStoragePath {
                                kind: AppPathKind::FlatpakData,
                                path: s,
                                size_bytes: directory_size_bytes(&sub_path),
                            });
                        }
                    }
                }
            }
        }

        (cache_paths, storage_paths)
    }
}

#[cfg(target_os = "linux")]
pub fn discover_installed_apps(env: &AppDiscoveryEnv) -> Result<Vec<InstalledApp>> {
    discover_installed_apps_linux(env)
}

#[cfg(target_os = "windows")]
pub fn discover_installed_apps(_env: &AppDiscoveryEnv) -> Result<Vec<InstalledApp>> {
    crate::windows::discover_windows_installed_apps()
}

#[cfg(target_os = "android")]
pub fn discover_installed_apps(_env: &AppDiscoveryEnv) -> Result<Vec<InstalledApp>> {
    Ok(Vec::new())
}

#[cfg(target_os = "linux")]
fn discover_installed_apps_linux(env: &AppDiscoveryEnv) -> Result<Vec<InstalledApp>> {
    let mut apps = Vec::new();
    let xdg_index = XdgIndex::scan(env);

    // 1. Pre-parse system .desktop files
    let mut system_desktop_cache: HashMap<String, DesktopEntryMeta> = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(&env.system_apps_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            if let Ok(content) = std::fs::read_to_string(&path) {
                if let Some(meta) = parse_desktop_entry(&content) {
                    if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
                        system_desktop_cache.insert(fname.to_string(), meta);
                    }
                }
            }
        }
    }

    // 2. Scan pacman local database
    let mut matched_system_desktops: HashSet<String> = HashSet::new();
    if let Ok(pkg_dirs) = std::fs::read_dir(&env.pacman_local_dir) {
        for entry in pkg_dirs.flatten() {
            let dir_path = entry.path();
            if !dir_path.is_dir() {
                continue;
            }
            let Ok(desc_raw) = std::fs::read_to_string(dir_path.join("desc")) else {
                continue;
            };
            let Some(desc) = parse_pacman_desc(&desc_raw) else {
                continue;
            };

            let files_raw = std::fs::read_to_string(dir_path.join("files")).unwrap_or_default();
            let files = parse_pacman_files(&files_raw);

            let mut desktop_metas: Vec<(String, DesktopEntryMeta)> = Vec::new();
            let mut desktop_files: Vec<String> = Vec::new();
            for f in &files {
                if f.starts_with("usr/share/applications/") && f.ends_with(".desktop") {
                    let abs = format!("/{f}");
                    if let Some(fname) = Path::new(f).file_name().and_then(|n| n.to_str()) {
                        if let Some(meta) = system_desktop_cache.get(fname) {
                            if meta.is_application && !meta.hidden_or_nodisplay {
                                matched_system_desktops.insert(fname.to_string());
                                desktop_files.push(abs.clone());
                                desktop_metas.push((abs, meta.clone()));
                            }
                        }
                    }
                }
            }

            let is_gui_app = !desktop_metas.is_empty();
            let display_name = desktop_metas
                .first()
                .map(|(_, m)| m.name.clone())
                .unwrap_or_else(|| desc.name.clone());

            let slugs = build_candidate_slugs(Some(&desc.name), &display_name, &desktop_metas);
            let (cache_paths, storage_paths) = xdg_index.collect_for_slugs(&slugs, None);
            let cache_bytes: u64 = cache_paths.iter().map(|p| p.size_bytes).sum();
            let storage_bytes: u64 = storage_paths.iter().map(|p| p.size_bytes).sum();
            let total_bytes = desc
                .size_bytes
                .saturating_add(cache_bytes)
                .saturating_add(storage_bytes);

            let source = if desc.is_foreign {
                AppSourceKind::AurForeign
            } else {
                AppSourceKind::PacmanRepo
            };

            apps.push(InstalledApp {
                id: format!("{}:{}", source.as_str(), desc.name),
                name: display_name,
                package_name: Some(desc.name.clone()),
                version: desc.version,
                description: desc.description,
                source,
                is_gui_app,
                is_explicit: desc.is_explicit,
                is_protected: is_protected_package(&desc.name),
                system_bytes: desc.size_bytes,
                cache_bytes,
                storage_bytes,
                total_bytes,
                desktop_files,
                cache_paths,
                storage_paths,
                local_artifact_paths: Vec::new(),
            });
        }
    }

    // 3. Scan Flatpak apps if installed
    if env.query_flatpak && Path::new("/usr/bin/flatpak").exists() {
        if let Ok(out) = Command::new("/usr/bin/flatpak")
            .args(["list", "--app", "--columns=application,name,version,size"])
            .output()
        {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    let cols: Vec<&str> = line.split('\t').collect();
                    if cols.len() >= 2 {
                        let app_id = cols[0].trim().to_string();
                        let app_name = cols[1].trim().to_string();
                        let version = cols
                            .get(2)
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default();
                        let sys_bytes = cols
                            .get(3)
                            .and_then(|s| crate::btrfs::parse_human_or_bytes(s.trim()))
                            .unwrap_or(0);
                        let slugs = build_candidate_slugs(Some(&app_id), &app_name, &[]);
                        let (cache_paths, storage_paths) =
                            xdg_index.collect_for_slugs(&slugs, Some(&app_id));
                        let cache_bytes: u64 = cache_paths.iter().map(|p| p.size_bytes).sum();
                        let storage_bytes: u64 = storage_paths.iter().map(|p| p.size_bytes).sum();
                        apps.push(InstalledApp {
                            id: format!("flatpak:{app_id}"),
                            name: app_name,
                            package_name: Some(app_id),
                            version,
                            description: "Flatpak application".to_string(),
                            source: AppSourceKind::Flatpak,
                            is_gui_app: true,
                            is_explicit: true,
                            is_protected: false,
                            system_bytes: sys_bytes,
                            cache_bytes,
                            storage_bytes,
                            total_bytes: sys_bytes
                                .saturating_add(cache_bytes)
                                .saturating_add(storage_bytes),
                            desktop_files: Vec::new(),
                            cache_paths,
                            storage_paths,
                            local_artifact_paths: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    // 4. Scan user-local desktop / AppImage apps (~/.local/share/applications)
    let user_apps_dir = env.xdg_data_home.join("applications");
    if let Ok(entries) = std::fs::read_dir(&user_apps_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // Skip user overrides of already-discovered system .desktop files
            if matched_system_desktops.contains(fname) {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(meta) = parse_desktop_entry(&content) else {
                continue;
            };
            if !meta.is_application || meta.hidden_or_nodisplay {
                continue;
            }

            let abs_desktop = path.to_string_lossy().into_owned();
            let desktop_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let mut local_artifact_paths = vec![AppStoragePath {
                kind: AppPathKind::DesktopEntry,
                path: abs_desktop.clone(),
                size_bytes: desktop_size,
            }];
            let mut bin_size = 0u64;
            if let Some(ref exec) = meta.exec {
                if let Some(exec_path) = extract_exec_file_path(exec) {
                    if exec_path.starts_with(&env.home_dir) {
                        let sz = std::fs::metadata(&exec_path).map(|m| m.len()).unwrap_or(0);
                        bin_size = sz;
                        local_artifact_paths.push(AppStoragePath {
                            kind: AppPathKind::LocalBinary,
                            path: exec_path.to_string_lossy().into_owned(),
                            size_bytes: sz,
                        });
                    }
                }
            }

            let desktop_metas = vec![(abs_desktop.clone(), meta.clone())];
            let slugs = build_candidate_slugs(None, &meta.name, &desktop_metas);
            let (cache_paths, storage_paths) = xdg_index.collect_for_slugs(&slugs, None);
            let cache_bytes: u64 = cache_paths.iter().map(|p| p.size_bytes).sum();
            let storage_bytes: u64 = storage_paths.iter().map(|p| p.size_bytes).sum();
            let sys_bytes = desktop_size.saturating_add(bin_size);

            apps.push(InstalledApp {
                id: format!("local:{fname}"),
                name: meta.name,
                package_name: None,
                version: "local".to_string(),
                description: "User-local desktop application / AppImage".to_string(),
                source: AppSourceKind::LocalDesktop,
                is_gui_app: true,
                is_explicit: true,
                is_protected: false,
                system_bytes: sys_bytes,
                cache_bytes,
                storage_bytes,
                total_bytes: sys_bytes
                    .saturating_add(cache_bytes)
                    .saturating_add(storage_bytes),
                desktop_files: vec![abs_desktop],
                cache_paths,
                storage_paths,
                local_artifact_paths,
            });
        }
    }

    sort_apps(&mut apps, AppSortMode::TotalSize, false);
    Ok(apps)
}

pub fn sort_apps(apps: &mut [InstalledApp], mode: AppSortMode, ascending: bool) {
    apps.sort_by(|a, b| {
        let ord = match mode {
            AppSortMode::TotalSize => a.total_bytes.cmp(&b.total_bytes),
            AppSortMode::SystemSize => a.system_bytes.cmp(&b.system_bytes),
            AppSortMode::CacheSize => a.cache_bytes.cmp(&b.cache_bytes),
            AppSortMode::StorageSize => a.storage_bytes.cmp(&b.storage_bytes),
            AppSortMode::Name => a
                .name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase()),
        };
        let directed = if ascending { ord } else { ord.reverse() };
        directed.then_with(|| a.name.cmp(&b.name))
    });
}

pub fn filter_apps<'a>(
    apps: &'a [InstalledApp],
    mode: AppFilterMode,
    search: Option<&str>,
) -> Vec<&'a InstalledApp> {
    let needle = search
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    apps.iter()
        .filter(|app| match mode {
            AppFilterMode::GuiApps => app.is_gui_app,
            AppFilterMode::ExplicitPackages => app.is_explicit,
            AppFilterMode::AllPackages => true,
        })
        .filter(|app| {
            needle.as_ref().map_or(true, |q| {
                app.name.to_ascii_lowercase().contains(q)
                    || app
                        .package_name
                        .as_deref()
                        .is_some_and(|p| p.to_ascii_lowercase().contains(q))
                    || app.description.to_ascii_lowercase().contains(q)
            })
        })
        .collect()
}

pub fn clear_app_paths_checked(
    paths: &[AppStoragePath],
    env: &AppDiscoveryEnv,
) -> Result<(usize, u64)> {
    let allowed_bases = [
        env.xdg_cache_home.clone(),
        env.xdg_cache_home.join("paru/clone"),
        env.xdg_cache_home.join("yay"),
        env.xdg_config_home.clone(),
        env.xdg_data_home.clone(),
        env.xdg_data_home.join("applications"),
        env.xdg_state_home.clone(),
        env.home_dir.join(".var/app"),
        env.home_dir.clone(),
    ];

    let canon_home = std::fs::canonicalize(&env.home_dir)?;
    let canon_bases: Vec<PathBuf> = allowed_bases
        .iter()
        .filter_map(|b| std::fs::canonicalize(b).ok())
        .collect();

    let mut removed_count = 0usize;
    let mut freed_bytes = 0u64;

    for item in paths {
        let p = Path::new(&item.path);
        if !p.exists() {
            continue;
        }
        let canon_target = std::fs::canonicalize(p)?;
        if canon_target == canon_home || canon_bases.iter().any(|b| b == &canon_target) {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to delete base directory `{}`",
                canon_target.display()
            )));
        }

        let in_allowed_base = canon_bases.iter().any(|b| canon_target.starts_with(b));
        if !in_allowed_base {
            return Err(StorageError::GuardrailBlocked(format!(
                "refusing to delete app path outside user home: {}",
                canon_target.display()
            )));
        }

        if let Some(fname) = canon_target.file_name().and_then(|n| n.to_str()) {
            let blocked_win = cfg!(target_os = "windows")
                && matches!(
                    fname.to_ascii_lowercase().as_str(),
                    "local" | "roaming" | "locallow" | "microsoft" | "windows"
                );
            if NEVER_DELETE_SUBDIRS.contains(&fname) || blocked_win {
                return Err(StorageError::GuardrailBlocked(format!(
                    "refusing to delete protected user directory `{}`",
                    canon_target.display()
                )));
            }
        }

        let meta = std::fs::symlink_metadata(&canon_target)?;
        if meta.is_dir() && !meta.is_symlink() {
            let sz = directory_size_bytes(&canon_target);
            std::fs::remove_dir_all(&canon_target)?;
            freed_bytes = freed_bytes.saturating_add(sz);
            removed_count += 1;
        } else {
            let sz = meta.len();
            std::fs::remove_file(&canon_target)?;
            freed_bytes = freed_bytes.saturating_add(sz);
            removed_count += 1;
        }
    }

    Ok((removed_count, freed_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESC_FIXTURE: &str = "\
%NAME%
firefox

%VERSION%
162.0.1-1.1

%DESC%
Fast, Private & Safe Web Browser

%INSTALLED_DB%
cachyos-extra-v3

%SIZE%
325823067
";

    const FILES_FIXTURE: &str = "\
%FILES%
usr/
usr/bin/
usr/bin/firefox
usr/share/
usr/share/applications/
usr/share/applications/firefox.desktop
";

    const DESKTOP_FIXTURE: &str = "\
[Desktop Entry]
Type=Application
Name=Firefox
Exec=/usr/lib/firefox/firefox %u
StartupWMClass=firefox
";

    #[test]
    fn parses_pacman_desc_files_and_desktop() {
        let desc = parse_pacman_desc(DESC_FIXTURE).unwrap();
        assert_eq!(desc.name, "firefox");
        assert_eq!(desc.size_bytes, 325_823_067);
        assert!(desc.is_explicit);
        assert!(!desc.is_foreign);

        let files = parse_pacman_files(FILES_FIXTURE);
        assert!(files.contains(&"usr/share/applications/firefox.desktop".to_string()));

        let desktop = parse_desktop_entry(DESKTOP_FIXTURE).unwrap();
        assert_eq!(desktop.name, "Firefox");
        assert!(desktop.is_application);
        assert!(!desktop.hidden_or_nodisplay);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discovers_apps_and_cleans_cache_safely() {
        let tmp = tempfile::tempdir().unwrap();
        let pacman_local = tmp.path().join("pacman_local");
        let sys_apps = tmp.path().join("sys_apps");
        let home = tmp.path().join("home");
        let cache = home.join(".cache");
        let config = home.join(".config");
        let data = home.join(".local/share");
        let state = home.join(".local/state");

        std::fs::create_dir_all(pacman_local.join("firefox-162.0-1")).unwrap();
        std::fs::write(pacman_local.join("firefox-162.0-1/desc"), DESC_FIXTURE).unwrap();
        std::fs::write(pacman_local.join("firefox-162.0-1/files"), FILES_FIXTURE).unwrap();

        std::fs::create_dir_all(&sys_apps).unwrap();
        std::fs::write(sys_apps.join("firefox.desktop"), DESKTOP_FIXTURE).unwrap();

        std::fs::create_dir_all(cache.join("mozilla")).unwrap();
        std::fs::write(cache.join("mozilla/cache.bin"), vec![1u8; 4096]).unwrap();
        std::fs::create_dir_all(home.join(".mozilla")).unwrap();
        std::fs::write(home.join(".mozilla/profile.db"), vec![2u8; 8192]).unwrap();
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&state).unwrap();

        let env = AppDiscoveryEnv {
            pacman_local_dir: pacman_local,
            system_apps_dir: sys_apps,
            home_dir: home.clone(),
            xdg_cache_home: cache.clone(),
            xdg_config_home: config,
            xdg_data_home: data,
            xdg_state_home: state,
            query_flatpak: false,
        };

        let apps = discover_installed_apps(&env).unwrap();
        assert_eq!(apps.len(), 1);
        let ff = &apps[0];
        assert_eq!(ff.name, "Firefox");
        assert!(ff.is_gui_app);
        assert_eq!(ff.cache_bytes, 4096);
        assert_eq!(ff.storage_bytes, 8192);
        assert!(!ff.is_protected);

        // Clear cache only
        let (cnt, freed) = clear_app_paths_checked(&ff.cache_paths, &env).unwrap();
        assert_eq!(cnt, 1);
        assert_eq!(freed, 4096);
        assert!(!cache.join("mozilla").exists());
        assert!(home.join(".mozilla/profile.db").exists());

        // Refuses deleting base directories
        let bad = vec![AppStoragePath {
            kind: AppPathKind::Config,
            path: env.xdg_config_home.to_string_lossy().into_owned(),
            size_bytes: 0,
        }];
        let err = clear_app_paths_checked(&bad, &env).unwrap_err();
        assert_eq!(err.exit_code(), 4);
    }

    #[test]
    fn protects_critical_packages_and_validates_names() {
        assert!(is_protected_package("systemd"));
        assert!(is_protected_package("linux-cachyos"));
        assert!(is_protected_package("pacman"));
        assert!(!is_protected_package("firefox"));
        assert!(validate_pacman_package_name("firefox").is_ok());
        assert!(validate_pacman_package_name("-Rdd").is_err());
        assert!(validate_pacman_package_name("foo;id").is_err());
    }
}
