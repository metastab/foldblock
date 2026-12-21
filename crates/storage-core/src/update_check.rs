use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::model::now_epoch_secs;

pub const GITHUB_RELEASES_API_URL: &str =
    "https://api.github.com/repos/metastab/foldblock/releases/latest";
pub const GITHUB_RELEASES_PREFIX: &str = "https://github.com/metastab/foldblock/releases/";
pub const GITHUB_RELEASES_LATEST_WEB_URL: &str =
    "https://github.com/metastab/foldblock/releases/latest";
pub const CACHE_TTL_SECS: u64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable,
    Cached,
    Disabled,
    Offline,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub release_url: Option<String>,
    pub update_available: bool,
    pub checked_at_unix: u64,
    pub source: UpdateCheckStatus,
    pub message: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubLatestRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
}

pub fn current_package_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn strip_version_prefix(raw: &str) -> &str {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
}

pub fn parse_semver_triplet(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = strip_version_prefix(raw);
    if clean.is_empty() {
        return None;
    }
    let core = clean.split(['-', '+']).next().unwrap_or(clean);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver_triplet(current), parse_semver_triplet(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

pub fn is_valid_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.len() <= 512
        && trimmed.starts_with(GITHUB_RELEASES_PREFIX)
        && !trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub fn is_update_check_disabled() -> bool {
    matches!(
        std::env::var("FOLDBLOCK_NO_UPDATE_CHECK")
            .ok()
            .as_deref()
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("1" | "true" | "yes")
    )
}

pub fn default_update_cache_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .map(|p| p.join("AppData").join("Roaming"))
            })
            .map(|dir| dir.join("foldblock").join("update_check.json"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|h| h.join(".config"))
            })
            .map(|dir| dir.join("foldblock").join("update_check.json"))
    }
}

pub fn disabled_result(current_version: &str) -> UpdateCheckResult {
    UpdateCheckResult {
        current_version: current_version.to_string(),
        latest_version: None,
        release_url: None,
        update_available: false,
        checked_at_unix: now_epoch_secs(),
        source: UpdateCheckStatus::Disabled,
        message: Some("Update checks disabled via FOLDBLOCK_NO_UPDATE_CHECK.".to_string()),
    }
}

pub fn read_cached_update_check() -> Option<UpdateCheckResult> {
    if is_update_check_disabled() {
        return None;
    }
    let path = default_update_cache_path()?;
    read_cached_update_check_from(&path, current_package_version())
}

pub fn read_cached_update_check_from(
    path: &Path,
    current_version: &str,
) -> Option<UpdateCheckResult> {
    let raw = std::fs::read_to_string(path).ok()?;
    let mut cached: UpdateCheckResult = serde_json::from_str(&raw).ok()?;
    cached.current_version = current_version.to_string();
    cached.update_available = cached
        .latest_version
        .as_deref()
        .is_some_and(|lat| is_newer_version(current_version, lat));
    Some(cached)
}

pub fn is_cache_fresh(cached: &UpdateCheckResult, now_unix: u64, ttl_secs: u64) -> bool {
    cached.checked_at_unix > 0
        && now_unix >= cached.checked_at_unix
        && (now_unix - cached.checked_at_unix) < ttl_secs
}

pub fn check_for_updates(force: bool) -> UpdateCheckResult {
    check_for_updates_with(
        force,
        current_package_version(),
        now_epoch_secs(),
        is_update_check_disabled(),
        default_update_cache_path().as_deref(),
        fetch_github_latest_release_json,
    )
}

pub fn check_for_updates_with<F>(
    force: bool,
    current_version: &str,
    now_unix: u64,
    disabled: bool,
    cache_path: Option<&Path>,
    fetcher: F,
) -> UpdateCheckResult
where
    F: FnOnce(&str) -> std::result::Result<String, String>,
{
    if disabled {
        return disabled_result(current_version);
    }

    if !force {
        if let Some(path) = cache_path {
            if let Some(mut cached) = read_cached_update_check_from(path, current_version) {
                if is_cache_fresh(&cached, now_unix, CACHE_TTL_SECS)
                    && cached.source != UpdateCheckStatus::Offline
                {
                    cached.source = UpdateCheckStatus::Cached;
                    return cached;
                }
            }
        }
    }

    match fetcher(current_version)
        .and_then(|json| parse_github_release_response(&json, current_version, now_unix))
    {
        Ok(result) => {
            if let Some(path) = cache_path {
                let _ = write_cache_best_effort(path, &result);
            }
            result
        }
        Err(err) => UpdateCheckResult {
            current_version: current_version.to_string(),
            latest_version: None,
            release_url: None,
            update_available: false,
            checked_at_unix: now_unix,
            source: UpdateCheckStatus::Offline,
            message: Some(err),
        },
    }
}

pub fn parse_github_release_response(
    json: &str,
    current_version: &str,
    now_unix: u64,
) -> std::result::Result<UpdateCheckResult, String> {
    let payload: GithubLatestRelease =
        serde_json::from_str(json).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    let raw_tag = payload
        .tag_name
        .ok_or_else(|| "GitHub release response missing tag_name".to_string())?;
    let latest_clean = strip_version_prefix(&raw_tag).to_string();
    if parse_semver_triplet(&latest_clean).is_none() {
        return Err(format!(
            "Unrecognized release tag version format `{raw_tag}`"
        ));
    }
    let release_url = payload
        .html_url
        .filter(|u| is_valid_release_url(u))
        .or_else(|| Some(GITHUB_RELEASES_LATEST_WEB_URL.to_string()));
    let update_available = is_newer_version(current_version, &latest_clean);
    let source = if update_available {
        UpdateCheckStatus::UpdateAvailable
    } else {
        UpdateCheckStatus::UpToDate
    };
    Ok(UpdateCheckResult {
        current_version: strip_version_prefix(current_version).to_string(),
        latest_version: Some(latest_clean),
        release_url,
        update_available,
        checked_at_unix: now_unix,
        source,
        message: None,
    })
}

fn write_cache_best_effort(path: &Path, result: &UpdateCheckResult) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(result).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

fn fetch_github_latest_release_json(current_version: &str) -> std::result::Result<String, String> {
    let ua_header = format!("User-Agent: foldblock/{current_version}");
    let accept_header = "Accept: application/vnd.github+json";

    let mut cmd = Command::new(if cfg!(target_os = "windows") {
        "curl.exe"
    } else {
        "curl"
    });
    cmd.args([
        "-fsSL",
        "--connect-timeout",
        "5",
        "--max-time",
        "5",
        "-H",
        &ua_header,
        "-H",
        accept_header,
        GITHUB_RELEASES_API_URL,
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::windows::CREATE_NO_WINDOW);
    }

    match cmd.output() {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout).into_owned();
            if text.trim().is_empty() {
                Err("Empty response from GitHub Releases API".to_string())
            } else {
                Ok(text)
            }
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() {
                format!(
                    "Update check failed (HTTP/curl status {:?})",
                    out.status.code()
                )
            } else {
                stderr
            })
        }
        Err(curl_err) => {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                let ps_script = format!(
                    "$ProgressPreference='SilentlyContinue'; Invoke-RestMethod -Uri '{GITHUB_RELEASES_API_URL}' -Headers @{{'User-Agent'='foldblock/{current_version}';'Accept'='application/vnd.github+json'}} -TimeoutSec 5 | ConvertTo-Json -Compress"
                );
                if let Ok(out) = Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        &ps_script,
                    ])
                    .creation_flags(crate::windows::CREATE_NO_WINDOW)
                    .output()
                {
                    if out.status.success() {
                        let text = String::from_utf8_lossy(&out.stdout).into_owned();
                        if !text.trim().is_empty() {
                            return Ok(text);
                        }
                    }
                }
            }
            Err(format!(
                "Update check offline or curl unavailable: {curl_err}"
            ))
        }
    }
}

pub fn open_url_in_browser_detached(url: &str) -> std::result::Result<(), String> {
    if !is_valid_release_url(url) {
        return Err(format!("Refused to open unexpected release URL `{url}`"));
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("rundll32.exe");
        cmd.args(["url.dll,FileProtocolHandler", url]);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open browser: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::process::Stdio;
        let mut cmd = Command::new("xdg-open");
        cmd.arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to run xdg-open: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_and_v_prefix_work() {
        assert_eq!(strip_version_prefix("v0.1.3"), "0.1.3");
        assert_eq!(strip_version_prefix("V1.2.0"), "1.2.0");
        assert_eq!(parse_semver_triplet("v0.1.3"), Some((0, 1, 3)));
        assert_eq!(parse_semver_triplet("1.2.3-rc1+build"), Some((1, 2, 3)));
        assert!(is_newer_version("0.1.2", "v0.1.3"));
        assert!(is_newer_version("0.1.2", "0.2.0"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
        assert!(!is_newer_version("0.1.2", "v0.1.2"));
        assert!(!is_newer_version("0.2.0", "0.1.9"));
    }

    #[test]
    fn release_url_validation_restricts_to_foldblock_releases() {
        assert!(is_valid_release_url(
            "https://github.com/metastab/foldblock/releases/tag/v0.2.0"
        ));
        assert!(!is_valid_release_url("https://evil.example.com/payload"));
        assert!(!is_valid_release_url(
            "https://github.com/metastab/foldblock/releases/tag/v0.2.0 && calc"
        ));
    }

    #[test]
    fn disabled_mode_skips_network_and_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("update_check.json");
        let res = check_for_updates_with(true, "0.1.2", 1_700_000_000, true, Some(&cache), |_| {
            panic!("fetcher must not run when disabled");
        });
        assert_eq!(res.source, UpdateCheckStatus::Disabled);
        assert!(!res.update_available);
        assert!(!cache.exists());
    }

    #[test]
    fn cache_ttl_serves_cached_for_24h_then_refreshes() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("update_check.json");
        let sample_v13 = r#"{"tag_name":"v0.1.3","html_url":"https://github.com/metastab/foldblock/releases/tag/v0.1.3"}"#;

        let first = check_for_updates_with(false, "0.1.2", 1_000_000, false, Some(&cache), |_| {
            Ok(sample_v13.to_string())
        });
        assert_eq!(first.source, UpdateCheckStatus::UpdateAvailable);
        assert!(first.update_available);
        assert_eq!(first.latest_version.as_deref(), Some("0.1.3"));

        // Within 24h (86_400s), fetcher is NOT called and source is Cached.
        let cached = check_for_updates_with(
            false,
            "0.1.2",
            1_000_000 + 3_600,
            false,
            Some(&cache),
            |_| panic!("cache should avoid network call within 24h"),
        );
        assert_eq!(cached.source, UpdateCheckStatus::Cached);
        assert!(cached.update_available);
        assert_eq!(cached.latest_version.as_deref(), Some("0.1.3"));

        // Upgrading local version invalidates update_available even from cached entry.
        let upgraded = read_cached_update_check_from(&cache, "0.1.3").unwrap();
        assert!(!upgraded.update_available);

        // After 24h, fetcher runs again cleanly.
        let sample_v14 = r#"{"tag_name":"v0.1.4","html_url":"https://github.com/metastab/foldblock/releases/tag/v0.1.4"}"#;
        let expired = check_for_updates_with(
            false,
            "0.1.2",
            1_000_000 + CACHE_TTL_SECS,
            false,
            Some(&cache),
            |_| Ok(sample_v14.to_string()),
        );
        assert_eq!(expired.source, UpdateCheckStatus::UpdateAvailable);
        assert_eq!(expired.latest_version.as_deref(), Some("0.1.4"));

        // `force = true` bypasses fresh cache immediately.
        let sample_v15 = r#"{"tag_name":"v0.1.5","html_url":"https://github.com/metastab/foldblock/releases/tag/v0.1.5"}"#;
        let forced = check_for_updates_with(
            true,
            "0.1.2",
            1_000_000 + CACHE_TTL_SECS + 10,
            false,
            Some(&cache),
            |_| Ok(sample_v15.to_string()),
        );
        assert_eq!(forced.latest_version.as_deref(), Some("0.1.5"));
    }

    #[test]
    fn offline_failure_is_calm_and_non_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("update_check.json");
        let res = check_for_updates_with(false, "0.1.2", 500, false, Some(&cache), |_| {
            Err("network unreachable".to_string())
        });
        assert_eq!(res.source, UpdateCheckStatus::Offline);
        assert!(!res.update_available);
        assert!(res.message.unwrap().contains("network unreachable"));
    }
}
