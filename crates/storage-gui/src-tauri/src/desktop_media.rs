#[cfg(not(target_os = "android"))]
use std::collections::HashMap;
#[cfg(not(target_os = "android"))]
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "android"))]
use std::process::{Command, Stdio};
#[cfg(not(target_os = "android"))]
use std::sync::{Arc, OnceLock};
#[cfg(not(target_os = "android"))]
use std::time::{Duration, Instant};

#[cfg(not(target_os = "android"))]
use tokio::sync::{Mutex, Semaphore};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt as WinCommandExt;

#[cfg(not(target_os = "android"))]
const MAX_CACHE_ENTRIES: usize = 256;
#[cfg(not(target_os = "android"))]
const MAX_DIRECT_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_ENCODED_THUMB_BYTES: usize = 2 * 1024 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_ICON_FILE_BYTES: u64 = 512 * 1024;

#[cfg(not(target_os = "android"))]
pub struct DesktopMediaCache {
    thumbs: Mutex<HashMap<String, Option<String>>>,
    icons: Mutex<HashMap<String, Option<String>>>,
    #[cfg(target_os = "windows")]
    win_display_icons: Mutex<Option<HashMap<String, String>>>,
    permits: Arc<Semaphore>,
}

#[cfg(not(target_os = "android"))]
impl Default for DesktopMediaCache {
    fn default() -> Self {
        Self {
            thumbs: Mutex::new(HashMap::new()),
            icons: Mutex::new(HashMap::new()),
            #[cfg(target_os = "windows")]
            win_display_icons: Mutex::new(None),
            permits: Arc::new(Semaphore::new(4)),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl DesktopMediaCache {
    pub async fn get_thumb(&self, key: &str) -> Option<Option<String>> {
        self.thumbs.lock().await.get(key).cloned()
    }

    pub async fn set_thumb(&self, key: String, val: Option<String>) {
        let mut map = self.thumbs.lock().await;
        if map.len() >= MAX_CACHE_ENTRIES && !map.contains_key(&key) {
            if let Some(evict) = map.keys().next().cloned() {
                map.remove(&evict);
            }
        }
        map.insert(key, val);
    }

    pub async fn get_icon(&self, key: &str) -> Option<Option<String>> {
        self.icons.lock().await.get(key).cloned()
    }

    pub async fn set_icon(&self, key: String, val: Option<String>) {
        let mut map = self.icons.lock().await;
        if map.len() >= MAX_CACHE_ENTRIES && !map.contains_key(&key) {
            if let Some(evict) = map.keys().next().cloned() {
                map.remove(&evict);
            }
        }
        map.insert(key, val);
    }

    pub fn permits(&self) -> Arc<Semaphore> {
        self.permits.clone()
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 {
            chunk[1] as usize
        } else {
            0
        };
        let b2 = if chunk.len() > 2 {
            chunk[2] as usize
        } else {
            0
        };
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(not(target_os = "android"))]
fn find_bin_in_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand);
        }
        #[cfg(target_os = "windows")]
        {
            let exe = dir.join(format!("{name}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
    }
    None
}

#[cfg(not(target_os = "android"))]
fn ffmpeg_bin() -> Option<&'static Path> {
    static BIN: OnceLock<Option<PathBuf>> = OnceLock::new();
    BIN.get_or_init(|| find_bin_in_path("ffmpeg")).as_deref()
}

#[cfg(target_os = "linux")]
fn gdk_thumb_bin() -> Option<&'static Path> {
    static BIN: OnceLock<Option<PathBuf>> = OnceLock::new();
    BIN.get_or_init(|| find_bin_in_path("gdk-pixbuf-thumbnailer"))
        .as_deref()
}

#[cfg(not(target_os = "android"))]
fn image_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        "ico" => Some("image/x-icon"),
        _ => None,
    }
}

#[cfg(not(target_os = "android"))]
fn run_command_with_timeout(cmd: &mut Command, timeout: Duration) -> Option<Vec<u8>> {
    use std::io::Read;

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(target_os = "windows")]
    cmd.creation_flags(storage_core::windows::CREATE_NO_WINDOW);

    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        while let Ok(n) = stdout.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if buf.len().saturating_add(n) > MAX_ENCODED_THUMB_BYTES {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(buf)
    });

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let data = reader.join().ok().flatten()?;
                if status.success() && !data.is_empty() {
                    return Some(data);
                }
                return None;
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = reader.join();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn extract_ffmpeg_thumb(path: &Path, is_video: bool) -> Option<String> {
    let ffmpeg = ffmpeg_bin()?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-y", "-v", "error"]);
    if is_video {
        cmd.args(["-ss", "1"]);
    }
    cmd.arg("-i").arg(path).args([
        "-frames:v",
        "1",
        "-vf",
        "scale=96:-1",
        "-f",
        "image2pipe",
        "-vcodec",
        "png",
        "pipe:1",
    ]);
    let bytes = run_command_with_timeout(&mut cmd, Duration::from_millis(3500))?;
    if bytes.is_empty() || bytes.len() > MAX_ENCODED_THUMB_BYTES {
        return None;
    }
    Some(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

#[cfg(target_os = "linux")]
fn extract_gdk_thumb(path: &Path) -> Option<String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);

    let bin = gdk_thumb_bin()?;
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "foldblock_thumb_{}_{}.png",
        std::process::id(),
        seq
    ));
    let mut cmd = Command::new(bin);
    cmd.arg("-s").arg("96").arg(path).arg(&tmp);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut child = cmd.spawn().ok()?;
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if start.elapsed() >= Duration::from_millis(2500) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };

    let bytes = if ok { std::fs::read(&tmp).ok() } else { None };
    let _ = std::fs::remove_file(&tmp);
    let bytes = bytes?;
    if bytes.is_empty() || bytes.len() > MAX_ENCODED_THUMB_BYTES {
        return None;
    }
    Some(format!("data:image/png;base64,{}", encode_base64(&bytes)))
}

#[cfg(not(target_os = "android"))]
fn read_direct_image_data_uri(path: &Path, max_bytes: u64) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    let mime = image_mime_for_ext(&ext)?;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > max_bytes {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > max_bytes {
        return None;
    }
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

#[cfg(not(target_os = "android"))]
pub async fn get_media_thumbnail_cached(
    cache: &DesktopMediaCache,
    path_str: &str,
    is_video: bool,
) -> Option<String> {
    let key = format!("{}:{}", if is_video { "v" } else { "i" }, path_str);
    if let Some(hit) = cache.get_thumb(&key).await {
        return hit;
    }
    let permit = cache.permits().acquire_owned().await.ok()?;
    let owned_path = path_str.to_string();
    let result = tokio::task::spawn_blocking(move || {
        let _keep = permit;
        let path = Path::new(&owned_path);
        if !path.is_file() {
            return None;
        }
        if is_video {
            return extract_ffmpeg_thumb(path, true);
        }
        #[cfg(target_os = "linux")]
        {
            if let Some(uri) = extract_gdk_thumb(path) {
                return Some(uri);
            }
            if let Some(uri) = extract_ffmpeg_thumb(path, false) {
                return Some(uri);
            }
            read_direct_image_data_uri(path, MAX_DIRECT_IMAGE_BYTES)
        }
        #[cfg(target_os = "windows")]
        {
            if let Some(uri) = read_direct_image_data_uri(path, MAX_DIRECT_IMAGE_BYTES) {
                return Some(uri);
            }
            extract_ffmpeg_thumb(path, false)
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            read_direct_image_data_uri(path, MAX_DIRECT_IMAGE_BYTES)
        }
    })
    .await
    .ok()
    .flatten();

    cache.set_thumb(key, result.clone()).await;
    result
}

#[cfg(target_os = "linux")]
fn read_icon_name_from_desktop_file(desktop_path: &Path) -> Option<String> {
    let content = std::fs::read_to_string(desktop_path).ok()?;
    let mut in_main = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if in_main {
            if let Some(val) = line.strip_prefix("Icon=") {
                let icon = val.trim();
                if !icon.is_empty() {
                    return Some(icon.to_string());
                }
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn resolve_linux_icon_path(icon: &str) -> Option<PathBuf> {
    if icon.contains('/') {
        let p = PathBuf::from(icon);
        return p.is_file().then_some(p);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut roots = Vec::new();
    if let Some(ref h) = home {
        roots.push(h.join(".local/share/icons/hicolor"));
        roots.push(h.join(".local/share/flatpak/exports/share/icons/hicolor"));
    }
    roots.push(PathBuf::from(
        "/var/lib/flatpak/exports/share/icons/hicolor",
    ));
    roots.push(PathBuf::from("/usr/share/icons/hicolor"));
    roots.push(PathBuf::from("/usr/share/icons/Adwaita"));
    roots.push(PathBuf::from("/usr/share/icons/breeze"));

    const SIZES: &[&str] = &[
        "48x48", "64x64", "32x32", "128x128", "256x256", "scalable", "96x96",
    ];
    const SUBDIRS: &[&str] = &["apps", "status", "places", "mimetypes"];
    const EXTS: &[&str] = &["png", "svg", "webp"];

    for root in &roots {
        if !root.is_dir() {
            continue;
        }
        for size in SIZES {
            for sub in SUBDIRS {
                let dir = root.join(size).join(sub);
                if !dir.is_dir() {
                    continue;
                }
                for ext in EXTS {
                    let cand = dir.join(format!("{icon}.{ext}"));
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }
    }

    let pixmaps = Path::new("/usr/share/pixmaps");
    for ext in EXTS {
        let cand = pixmaps.join(format!("{icon}.{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn clean_windows_icon_spec(raw: &str) -> Option<String> {
    let mut s = raw.trim().trim_matches('"').trim();
    if s.is_empty() {
        return None;
    }
    if let Some((head, tail)) = s.rsplit_once(',') {
        let idx = tail.trim();
        if !idx.is_empty() && idx.chars().all(|c| c.is_ascii_digit() || c == '-') {
            s = head.trim().trim_matches('"').trim();
        }
    }
    let mut expanded = s.to_string();
    for var in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "LOCALAPPDATA",
        "APPDATA",
        "SystemRoot",
        "WINDIR",
    ] {
        let Ok(val) = std::env::var(var) else {
            continue;
        };
        let token_lower = format!("%{}%", var.to_ascii_lowercase());
        if let Some(pos) = expanded.to_ascii_lowercase().find(&token_lower) {
            expanded.replace_range(pos..pos + token_lower.len(), &val);
        }
    }
    (!expanded.is_empty()).then_some(expanded)
}

#[cfg(target_os = "windows")]
fn extract_windows_associated_icon(path_str: &str) -> Option<String> {
    let p = Path::new(path_str);
    if !p.is_file() {
        return None;
    }
    let is_direct_icon = p
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("ico"));
    if let Some(uri) = is_direct_icon
        .then(|| read_direct_image_data_uri(p, MAX_ICON_FILE_BYTES))
        .flatten()
    {
        return Some(uri);
    }
    let script = r#"
Add-Type -AssemblyName System.Drawing
$target = $env:FOLDBLOCK_ICON_PATH
if (-not (Test-Path -LiteralPath $target)) { exit 1 }
$ico = [System.Drawing.Icon]::ExtractAssociatedIcon($target)
if ($null -eq $ico) { exit 1 }
$bmp = $ico.ToBitmap()
$ms = New-Object System.IO.MemoryStream
$bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
[Convert]::ToBase64String($ms.ToArray())
$ms.Dispose()
$bmp.Dispose()
$ico.Dispose()
"#;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("FOLDBLOCK_ICON_PATH", path_str);
    let out = run_command_with_timeout(&mut cmd, Duration::from_millis(4000))?;
    let b64 = String::from_utf8(out).ok()?.trim().to_string();
    if b64.is_empty() || b64.len() > (MAX_ICON_FILE_BYTES as usize * 2) {
        return None;
    }
    Some(format!("data:image/png;base64,{b64}"))
}

#[cfg(target_os = "windows")]
fn load_windows_display_icon_map() -> HashMap<String, String> {
    let script = r#"
$paths = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
$map = @{}
Get-ItemProperty -Path $paths -ErrorAction SilentlyContinue |
  Where-Object { $_.PSChildName -and $_.DisplayIcon } |
  ForEach-Object { $map[$_.PSChildName] = [string]$_.DisplayIcon }
$map | ConvertTo-Json -Compress
"#;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    let Some(raw) = run_command_with_timeout(&mut cmd, Duration::from_millis(6000)) else {
        return HashMap::new();
    };
    let text = String::from_utf8_lossy(&raw);
    let parsed: HashMap<String, String> = serde_json::from_str(text.trim()).unwrap_or_default();
    parsed
        .into_iter()
        .filter_map(|(k, v)| clean_windows_icon_spec(&v).map(|cleaned| (k, cleaned)))
        .collect()
}

#[cfg(not(target_os = "android"))]
pub async fn get_file_icon_cached(cache: &DesktopMediaCache, path_str: &str) -> Option<String> {
    let key = format!("file:{path_str}");
    if let Some(hit) = cache.get_icon(&key).await {
        return hit;
    }
    #[cfg(target_os = "windows")]
    let result = {
        let lower = path_str.to_ascii_lowercase();
        if !(lower.ends_with(".exe") || lower.ends_with(".msi")) {
            None
        } else {
            let permit = cache.permits().acquire_owned().await.ok()?;
            let owned = path_str.to_string();
            tokio::task::spawn_blocking(move || {
                let _keep = permit;
                extract_windows_associated_icon(&owned)
            })
            .await
            .ok()
            .flatten()
        }
    };
    #[cfg(not(target_os = "windows"))]
    let result: Option<String> = {
        let _ = path_str;
        None
    };

    cache.set_icon(key, result.clone()).await;
    result
}

#[cfg(not(target_os = "android"))]
pub async fn get_app_icon_cached(
    cache: &DesktopMediaCache,
    app_id: &str,
    desktop_files: &[String],
) -> Option<String> {
    let key = format!("app:{app_id}");
    if let Some(hit) = cache.get_icon(&key).await {
        return hit;
    }

    #[cfg(target_os = "linux")]
    let result = {
        let files = desktop_files.to_vec();
        let pkg_hint = app_id.to_string();
        tokio::task::spawn_blocking(move || {
            for df in &files {
                if let Some(icon_name) = read_icon_name_from_desktop_file(Path::new(df)) {
                    if let Some(icon_path) = resolve_linux_icon_path(&icon_name) {
                        if let Some(uri) =
                            read_direct_image_data_uri(&icon_path, MAX_ICON_FILE_BYTES)
                        {
                            return Some(uri);
                        }
                    }
                }
            }
            // Fallback: try package/app id directly if desktop_files were empty.
            let candidate = pkg_hint.rsplit(':').next().unwrap_or(&pkg_hint).trim();
            if !candidate.is_empty() {
                if let Some(icon_path) = resolve_linux_icon_path(candidate) {
                    return read_direct_image_data_uri(&icon_path, MAX_ICON_FILE_BYTES);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    };

    #[cfg(target_os = "windows")]
    let result = {
        let _ = desktop_files;
        let icon_target = {
            let mut guard = cache.win_display_icons.lock().await;
            if guard.is_none() {
                let loaded = tokio::task::spawn_blocking(load_windows_display_icon_map)
                    .await
                    .ok()
                    .unwrap_or_default();
                *guard = Some(loaded);
            }
            let key_id = app_id.strip_prefix("win:").unwrap_or(app_id);
            guard.as_ref().and_then(|m| m.get(key_id).cloned())
        };
        if let Some(target) = icon_target {
            let permit = cache.permits().acquire_owned().await.ok()?;
            tokio::task::spawn_blocking(move || {
                let _keep = permit;
                extract_windows_associated_icon(&target)
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        }
    };

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let result: Option<String> = {
        let _ = (app_id, desktop_files);
        None
    };

    cache.set_icon(key, result.clone()).await;
    result
}

#[cfg(target_os = "linux")]
pub fn open_path_default(path: &Path) -> Result<(), String> {
    let canonical = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    Command::new("xdg-open")
        .arg(&canonical)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open `{}`: {e}", canonical.display()))
}

#[cfg(target_os = "windows")]
pub fn open_path_default(path: &Path) -> Result<(), String> {
    crate::desktop::open_path_with_desktop_app(path, "windows.default", false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_rfc4648() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
    }
}
