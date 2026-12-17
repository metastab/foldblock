use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;
use zbus::Connection;

#[derive(Debug, Clone, Serialize)]
pub struct DesktopAppEntry {
    pub desktop_id: String,
    pub name: String,
    pub icon: Option<String>,
    pub exec: String,
    pub terminal: bool,
    pub categories: Vec<String>,
    pub mime_types: Vec<String>,
    pub desktop_path: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OpenWithResponse {
    pub mime_type: String,
    pub default_app_id: Option<String>,
    pub recommended: Vec<DesktopAppEntry>,
    pub all_apps: Vec<DesktopAppEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EntryMetadataDto {
    pub path: String,
    pub permissions: String,
    pub mode_octal: String,
    pub is_symlink: bool,
    pub symlink_target: Option<String>,
    pub mtime_epoch: u64,
    pub size_bytes: u64,
    pub allocated_bytes: u64,
    pub mime_type: Option<String>,
}

fn find_bin_in_path(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        let p = PathBuf::from(program);
        return p.is_file().then_some(p);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(program);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

fn detect_terminal_bin() -> Result<PathBuf, String> {
    if let Ok(term) = std::env::var("TERMINAL") {
        let trimmed = term.trim();
        if !trimmed.is_empty() {
            if let Some(p) = find_bin_in_path(trimmed) {
                return Ok(p);
            }
        }
    }
    for cand in ["kitty", "alacritty", "foot", "wezterm", "konsole", "xterm"] {
        if let Some(p) = find_bin_in_path(cand) {
            return Ok(p);
        }
    }
    Err(
        "No terminal emulator found on $PATH (tried $TERMINAL, kitty, alacritty, foot, wezterm)"
            .to_string(),
    )
}

pub fn format_unix_mode(mode: u32) -> (String, String) {
    let ftype = match mode & 0o170000 {
        0o040000 => 'd',
        0o120000 => 'l',
        0o020000 => 'c',
        0o060000 => 'b',
        0o010000 => 'p',
        0o140000 => 's',
        _ => '-',
    };
    let perms = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    let mut rwx = String::with_capacity(10);
    rwx.push(ftype);
    for (idx, (bit, ch)) in perms.iter().enumerate() {
        let mut out_ch = if (mode & bit) != 0 { *ch } else { '-' };
        if (idx == 2 && (mode & 0o4000) != 0) || (idx == 5 && (mode & 0o2000) != 0) {
            out_ch = if out_ch == 'x' { 's' } else { 'S' };
        } else if idx == 8 && (mode & 0o1000) != 0 {
            out_ch = if out_ch == 'x' { 't' } else { 'T' };
        }
        rwx.push(out_ch);
    }
    let octal = format!("{:04o}", mode & 0o7777);
    (rwx, octal)
}

pub fn detect_mime_type(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".to_string();
    }
    if let Ok(out) = Command::new("xdg-mime")
        .args(["query", "filetype"])
        .arg(path)
        .output()
    {
        if out.status.success() {
            let mime = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !mime.is_empty() {
                return mime;
            }
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some(
            "txt" | "md" | "rs" | "ts" | "tsx" | "js" | "json" | "toml" | "yaml" | "yml" | "py"
            | "sh" | "conf",
        ) => "text/plain".to_string(),
        Some("png") => "image/png".to_string(),
        Some("jpg" | "jpeg") => "image/jpeg".to_string(),
        Some("pdf") => "application/pdf".to_string(),
        Some("mp4" | "mkv" | "webm") => "video/mp4".to_string(),
        Some("zip" | "zst" | "gz" | "xz" | "tar") => "application/x-compressed-tar".to_string(),
        _ => "application/octet-stream".to_string(),
    }
}

pub fn read_entry_metadata(path: &Path) -> Result<EntryMetadataDto, String> {
    let lmeta = std::fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    let is_symlink = lmeta.file_type().is_symlink();
    let symlink_target = if is_symlink {
        std::fs::read_link(path)
            .ok()
            .map(|t| t.to_string_lossy().into_owned())
    } else {
        None
    };

    let (permissions, mode_octal) = format_unix_mode(lmeta.permissions().mode());
    let mime_type = if is_symlink {
        Some("inode/symlink".to_string())
    } else {
        Some(detect_mime_type(path))
    };

    Ok(EntryMetadataDto {
        path: path.to_string_lossy().into_owned(),
        permissions,
        mode_octal,
        is_symlink,
        symlink_target,
        mtime_epoch: u64::try_from(lmeta.mtime()).unwrap_or(0),
        size_bytes: lmeta.len(),
        allocated_bytes: lmeta.blocks().saturating_mul(512),
        mime_type,
    })
}

fn xdg_application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));

    if let Some(dh) = data_home {
        dirs.push(dh.join("applications"));
        dirs.push(dh.join("flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    dirs.push(PathBuf::from("/usr/local/share/applications"));
    dirs.push(PathBuf::from("/usr/share/applications"));
    dirs
}

fn mimeapps_list_paths() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".local/share")));

    if let Some(ch) = config_home {
        out.push(ch.join("mimeapps.list"));
    }
    if let Some(dh) = data_home {
        out.push(dh.join("applications/mimeapps.list"));
    }
    out.push(PathBuf::from("/etc/xdg/mimeapps.list"));
    out.push(PathBuf::from("/usr/share/applications/mimeapps.list"));
    out
}

pub fn parse_desktop_file_content(
    desktop_id: &str,
    desktop_path: &Path,
    content: &str,
) -> Option<DesktopAppEntry> {
    let mut in_main = false;
    let mut app_type = String::new();
    let mut name = String::new();
    let mut icon = None;
    let mut exec = String::new();
    let mut terminal = false;
    let mut no_display = false;
    let mut hidden = false;
    let mut categories = Vec::new();
    let mut mime_types = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Type" => app_type = val.to_string(),
            "Name" if name.is_empty() => name = val.to_string(),
            "Icon" => icon = (!val.is_empty()).then_some(val.to_string()),
            "Exec" => exec = val.to_string(),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "Categories" => {
                categories = val
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
            }
            "MimeType" => {
                mime_types = val
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
            }
            _ => {}
        }
    }

    if app_type != "Application" || no_display || hidden || name.is_empty() || exec.is_empty() {
        return None;
    }

    Some(DesktopAppEntry {
        desktop_id: desktop_id.to_string(),
        name,
        icon,
        exec,
        terminal,
        categories,
        mime_types,
        desktop_path: desktop_path.to_string_lossy().into_owned(),
        is_default: false,
    })
}

fn discover_desktop_apps() -> HashMap<String, DesktopAppEntry> {
    let mut by_id = HashMap::new();
    for dir in xdg_application_dirs() {
        if !dir.is_dir() {
            continue;
        }
        let mut stack = vec![dir.clone()];
        while let Some(cur) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&cur) else {
                continue;
            };
            for ent in entries.flatten() {
                let path = ent.path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(&dir) else {
                    continue;
                };
                let desktop_id = rel
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "-");
                if by_id.contains_key(&desktop_id) {
                    continue;
                }
                if let Ok(raw) = std::fs::read_to_string(&path) {
                    if let Some(parsed) = parse_desktop_file_content(&desktop_id, &path, &raw) {
                        by_id.insert(desktop_id, parsed);
                    }
                }
            }
        }
    }
    by_id
}

#[derive(Default)]
struct MimeAssocRank {
    defaults: Vec<String>,
    added: Vec<String>,
    removed: HashSet<String>,
}

fn parse_mimeapps_for_type(mime_type: &str) -> MimeAssocRank {
    let mut rank = MimeAssocRank::default();
    let target_lower = mime_type.to_ascii_lowercase();

    for path in mimeapps_list_paths() {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut section = String::new();
        for raw_line in raw.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line.to_string();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.trim().to_ascii_lowercase() != target_lower {
                continue;
            }
            let ids = v
                .split(';')
                .map(str::trim)
                .filter(|s| s.ends_with(".desktop"));
            match section.as_str() {
                "[Default Applications]" => {
                    for id in ids {
                        if !rank.defaults.iter().any(|x| x == id) {
                            rank.defaults.push(id.to_string());
                        }
                    }
                }
                "[Added Associations]" => {
                    for id in ids {
                        if !rank.added.iter().any(|x| x == id) {
                            rank.added.push(id.to_string());
                        }
                    }
                }
                "[Removed Associations]" => {
                    for id in ids {
                        rank.removed.insert(id.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(sys_default) = Command::new("xdg-mime")
        .args(["query", "default", &target_lower])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| s.ends_with(".desktop"))
    {
        if !rank.defaults.iter().any(|x| x == &sys_default) {
            rank.defaults.insert(0, sys_default);
        }
    }

    rank
}

pub fn list_open_with_apps_for_path(path: &Path) -> Result<OpenWithResponse, String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let mime_type = detect_mime_type(&canonical);
    let mime_lower = mime_type.to_ascii_lowercase();

    let by_id = discover_desktop_apps();
    let rank = parse_mimeapps_for_type(&mime_lower);

    let default_app_id = rank
        .defaults
        .iter()
        .find(|id| by_id.contains_key(id.as_str()))
        .cloned();

    let mut seen_rec = HashSet::new();
    let mut recommended = Vec::new();

    // 1. Default app pinned first
    if let Some(ref def_id) = default_app_id {
        if let Some(mut app) = by_id.get(def_id).cloned() {
            app.is_default = true;
            seen_rec.insert(app.desktop_id.clone());
            recommended.push(app);
        }
    }

    // 2. Added associations from mimeapps.list
    for id in &rank.added {
        if !rank.removed.contains(id) && !seen_rec.contains(id) {
            if let Some(app) = by_id.get(id).cloned() {
                seen_rec.insert(app.desktop_id.clone());
                recommended.push(app);
            }
        }
    }

    // 3. Apps explicitly declaring exact MIME or text/* compatibility
    let mut compat: Vec<DesktopAppEntry> = by_id
        .values()
        .filter(|app| {
            if seen_rec.contains(&app.desktop_id) || rank.removed.contains(&app.desktop_id) {
                return false;
            }
            app.mime_types.iter().any(|m| {
                m == &mime_lower
                    || (mime_lower.starts_with("text/") && (m == "text/plain" || m == "text/*"))
            })
        })
        .cloned()
        .collect();
    compat.sort_by_key(|a| a.name.to_lowercase());
    recommended.extend(compat);

    let mut all_apps: Vec<DesktopAppEntry> = by_id
        .into_values()
        .map(|mut app| {
            app.is_default = default_app_id.as_deref() == Some(app.desktop_id.as_str());
            app
        })
        .collect();
    all_apps.sort_by_key(|a| a.name.to_lowercase());

    Ok(OpenWithResponse {
        mime_type,
        default_app_id,
        recommended,
        all_apps,
    })
}

pub fn split_desktop_exec_tokens(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut escape = false;

    for ch in exec.chars() {
        if escape {
            current.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && in_quotes {
            escape = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if ch.is_whitespace() && !in_quotes {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        current.push(ch);
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

pub fn expand_exec_args(tokens: Vec<String>, target_path: &Path) -> (Option<String>, Vec<String>) {
    let target_str = target_path.to_string_lossy().into_owned();
    let mut replaced = false;
    let mut out = Vec::new();

    for tok in tokens {
        match tok.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                out.push(target_str.clone());
                replaced = true;
            }
            "%i" | "%c" | "%k" => {}
            _ if tok.contains("%f")
                || tok.contains("%u")
                || tok.contains("%F")
                || tok.contains("%U") =>
            {
                let s = tok
                    .replace("%f", &target_str)
                    .replace("%F", &target_str)
                    .replace("%u", &target_str)
                    .replace("%U", &target_str);
                out.push(s);
                replaced = true;
            }
            _ => out.push(tok),
        }
    }

    if !replaced && !out.is_empty() {
        out.push(target_str);
    }

    if out.is_empty() {
        (None, Vec::new())
    } else {
        let prog = out.remove(0);
        (Some(prog), out)
    }
}

fn spawn_detached(cmd: &mut Command) -> Result<(), String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    cmd.spawn()
        .map(|_child| ())
        .map_err(|e| format!("Failed to launch application: {e}"))
}

pub fn open_path_with_desktop_app(
    path: &Path,
    desktop_id: &str,
    set_default: bool,
) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let by_id = discover_desktop_apps();
    let entry = by_id
        .get(desktop_id)
        .ok_or_else(|| format!("Desktop entry `{desktop_id}` not found"))?;

    if set_default {
        let mime = detect_mime_type(&canonical);
        let status = Command::new("xdg-mime")
            .args(["default", desktop_id, &mime])
            .status()
            .map_err(|e| format!("Failed to invoke xdg-mime: {e}"))?;
        if !status.success() {
            return Err(format!(
                "xdg-mime default failed for `{desktop_id}` on `{mime}`"
            ));
        }
    }

    if entry.terminal {
        let terminal = detect_terminal_bin()?;
        let tokens = split_desktop_exec_tokens(&entry.exec);
        let (prog, args) = expand_exec_args(tokens, &canonical);
        let prog = prog.ok_or_else(|| format!("Empty Exec= command in `{desktop_id}`"))?;
        let mut cmd = Command::new(terminal);
        cmd.arg("-e").arg(prog).args(args);
        if let Some(parent) = canonical.parent() {
            cmd.current_dir(parent);
        }
        return spawn_detached(&mut cmd);
    }

    if find_bin_in_path("gio").is_some() {
        let mut cmd = Command::new("gio");
        cmd.arg("launch").arg(&entry.desktop_path).arg(&canonical);
        if spawn_detached(&mut cmd).is_ok() {
            return Ok(());
        }
    }

    let mut cmd = Command::new("gtk-launch");
    cmd.arg(desktop_id).arg(&canonical);
    spawn_detached(&mut cmd)
}

pub fn open_path_with_custom_command(
    path: &Path,
    program: &str,
    args: Vec<String>,
) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let prog = program.trim();
    if prog.is_empty() {
        return Err("Custom command program cannot be empty".to_string());
    }
    let canon_str = canonical.to_string_lossy().into_owned();
    let mut final_args = Vec::with_capacity(args.len() + 1);
    let mut replaced = false;
    for arg in args {
        if arg == "{}" {
            final_args.push(canon_str.clone());
            replaced = true;
        } else {
            final_args.push(arg);
        }
    }
    if !replaced {
        final_args.push(canon_str);
    }

    let mut cmd = Command::new(prog);
    cmd.args(final_args);
    spawn_detached(&mut cmd)
}

fn encode_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut encoded = String::from("file://");
    for b in raw.as_bytes() {
        let ch = *b as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '/' | '-' | '_' | '.' | '~') {
            encoded.push(ch);
        } else {
            encoded.push_str(&format!("%{:02X}", b));
        }
    }
    encoded
}

pub async fn reveal_path_in_file_manager(path: &Path) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let uri = encode_file_uri(&canonical);

    if let Ok(conn) = Connection::session().await {
        if let Ok(proxy) = zbus::Proxy::new(
            &conn,
            "org.freedesktop.FileManager1",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
        )
        .await
        {
            if proxy
                .call::<_, _, ()>("ShowItems", &(vec![uri], ""))
                .await
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    let fallback_dir = if canonical.is_dir() {
        canonical
    } else {
        canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(canonical)
    };
    let mut cmd = Command::new("xdg-open");
    cmd.arg(&fallback_dir);
    spawn_detached(&mut cmd)
}

pub fn open_terminal_at_path(path: &Path) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    let target_dir = if canonical.is_dir() {
        canonical
    } else {
        canonical
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or(canonical)
    };
    let terminal = detect_terminal_bin()?;
    let mut cmd = Command::new(terminal);
    cmd.current_dir(&target_dir);
    spawn_detached(&mut cmd)
}

pub fn copy_text_wayland(text: &str) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("wl-copy failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("failed to write to wl-copy: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_unix_modes_correctly() {
        assert_eq!(
            format_unix_mode(0o040755),
            ("drwxr-xr-x".into(), "0755".into())
        );
        assert_eq!(
            format_unix_mode(0o100644),
            ("-rw-r--r--".into(), "0644".into())
        );
        assert_eq!(
            format_unix_mode(0o120777),
            ("lrwxrwxrwx".into(), "0777".into())
        );
    }

    #[test]
    fn parses_desktop_entry_and_expands_exec() {
        let sample = "\
[Desktop Entry]
Type=Application
Name=Helix Editor
Exec=/usr/bin/hx %F
Terminal=true
MimeType=text/plain;text/x-rust;
NoDisplay=false
";
        let parsed = parse_desktop_file_content(
            "helix.desktop",
            Path::new("/usr/share/applications/helix.desktop"),
            sample,
        )
        .unwrap();
        assert_eq!(parsed.name, "Helix Editor");
        assert!(parsed.terminal);
        assert!(parsed.mime_types.contains(&"text/x-rust".to_string()));

        let tokens = split_desktop_exec_tokens(&parsed.exec);
        let (prog, args) = expand_exec_args(tokens, Path::new("/tmp/a b.rs"));
        assert_eq!(prog.as_deref(), Some("/usr/bin/hx"));
        assert_eq!(args, vec!["/tmp/a b.rs"]);
    }
}
