use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::btrfs::parse_human_or_bytes;
use crate::error::{Result, StorageError};
#[cfg(any(target_os = "linux", test))]
use crate::model::CleanupActionMode;
use crate::model::{
    now_epoch_secs, ActionPlan, CleanupItem, CleanupTargetKind, RiskTier, SCHEMA_VERSION,
};

#[cfg(any(target_os = "android", test))]
pub mod android_duplicates;
#[cfg(any(target_os = "android", test))]
pub mod android_junk;

pub const DEFAULT_PLAN_TTL_SECS: u64 = 600;
pub const MAX_PLAN_TTL_SECS: u64 = 3600;
pub const JOURNAL_KEEP_SIZE_ARG: &str = "64M";
pub const JOURNAL_KEEP_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_KEEP_VERSIONS: u32 = 20;

#[derive(Debug, Clone)]
pub struct CleanupScanEnv {
    pub xdg_cache_home: PathBuf,
    pub home_dir: PathBuf,
    pub pacman_cache_dir: PathBuf,
}

impl CleanupScanEnv {
    #[cfg(target_os = "linux")]
    pub fn from_process_env() -> Self {
        let home_dir = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let xdg_cache_home = std::env::var_os("XDG_CACHE_HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".cache"));
        Self {
            xdg_cache_home,
            home_dir,
            pacman_cache_dir: PathBuf::from("/var/cache/pacman/pkg"),
        }
    }

    #[cfg(not(target_os = "linux"))]
    pub fn from_process_env() -> Self {
        let home_dir = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let xdg_cache_home = std::env::var_os("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join("AppData").join("Local"));
        Self {
            xdg_cache_home,
            home_dir,
            pacman_cache_dir: PathBuf::new(),
        }
    }
}

pub fn parse_paccache_dry_run(output: &str) -> u64 {
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("no candidate packages found") {
            return 0;
        }
        if let Some((_, rest)) = lower.split_once("disk space saved:") {
            let trimmed = rest.trim().trim_end_matches(')').trim();
            if let Some(bytes) = parse_human_or_bytes(trimmed) {
                return bytes;
            }
        }
    }
    0
}

pub fn parse_journal_disk_usage(output: &str) -> u64 {
    // Example: "Archived and active journals take up 49.1M in the file system."
    let lower = output.to_ascii_lowercase();
    if let Some((_, after)) = lower.split_once("take up ") {
        if let Some((size_part, _)) = after.split_once(" in the file system") {
            if let Some(bytes) = parse_human_or_bytes(size_part.trim()) {
                return bytes;
            }
        }
        if let Some(first_token) = after.split_whitespace().next() {
            if let Some(bytes) = parse_human_or_bytes(first_token.trim_end_matches('.')) {
                return bytes;
            }
        }
    }
    0
}

pub fn directory_size_bytes(root: &Path) -> u64 {
    if !root.exists() {
        return 0;
    }
    let mut stack = vec![root.to_path_buf()];
    let mut total = 0u64;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_symlink() {
                continue;
            }
            #[cfg(target_os = "windows")]
            if crate::windows::windows_is_reparse_point(&meta) {
                continue;
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

#[derive(Serialize)]
struct DigestInput<'a> {
    schema_version: u32,
    created_at_epoch: u64,
    expires_at_epoch: u64,
    keep_versions: u32,
    items: &'a [CleanupItem],
}

pub fn compute_plan_digest(
    created_at_epoch: u64,
    expires_at_epoch: u64,
    keep_versions: u32,
    items: &[CleanupItem],
) -> Result<String> {
    let payload = DigestInput {
        schema_version: SCHEMA_VERSION,
        created_at_epoch,
        expires_at_epoch,
        keep_versions,
        items,
    };
    let encoded = serde_json::to_vec(&payload).map_err(|e| StorageError::Parse {
        context: "action plan serialization".to_string(),
        message: e.to_string(),
    })?;
    let hash = Sha256::digest(&encoded);
    Ok(hex::encode(hash))
}

pub fn build_action_plan(
    mut items: Vec<CleanupItem>,
    keep_versions: u32,
    now_epoch: u64,
    ttl_secs: u64,
) -> Result<ActionPlan> {
    if keep_versions > MAX_KEEP_VERSIONS {
        return Err(StorageError::InvalidArgument(format!(
            "--keep must be <= {MAX_KEEP_VERSIONS}"
        )));
    }
    items.sort_by(|a, b| a.target.cmp(&b.target).then_with(|| a.path.cmp(&b.path)));
    let total_reclaimable_bytes = items.iter().map(|i| i.reclaimable_bytes).sum();
    let max_risk_tier = items
        .iter()
        .map(|i| i.risk_tier)
        .max()
        .unwrap_or(RiskTier::Low);
    let expires_at_epoch = now_epoch.saturating_add(ttl_secs);
    let plan_digest = compute_plan_digest(now_epoch, expires_at_epoch, keep_versions, &items)?;

    Ok(ActionPlan {
        schema_version: SCHEMA_VERSION,
        plan_digest,
        created_at_epoch: now_epoch,
        expires_at_epoch,
        keep_versions,
        total_reclaimable_bytes,
        max_risk_tier,
        items,
    })
}

pub fn verify_action_plan(plan: &ActionPlan, expected_digest: &str, now_epoch: u64) -> Result<()> {
    if plan.schema_version != SCHEMA_VERSION {
        return Err(StorageError::PlanInvalid(format!(
            "unsupported plan schema_version {}",
            plan.schema_version
        )));
    }
    if plan.keep_versions > MAX_KEEP_VERSIONS {
        return Err(StorageError::PlanInvalid(format!(
            "keep_versions {} exceeds safety cap {MAX_KEEP_VERSIONS}",
            plan.keep_versions
        )));
    }
    if plan.expires_at_epoch < plan.created_at_epoch
        || plan.expires_at_epoch.saturating_sub(plan.created_at_epoch) > MAX_PLAN_TTL_SECS
    {
        return Err(StorageError::PlanInvalid(
            "plan TTL exceeds maximum allowed window".to_string(),
        ));
    }
    if now_epoch > plan.expires_at_epoch {
        return Err(StorageError::PlanInvalid(format!(
            "plan {} expired at epoch {} (now: {now_epoch}); re-run `storagectl clean scan`",
            plan.plan_digest, plan.expires_at_epoch
        )));
    }
    let recomputed = compute_plan_digest(
        plan.created_at_epoch,
        plan.expires_at_epoch,
        plan.keep_versions,
        &plan.items,
    )?;
    if recomputed != plan.plan_digest || plan.plan_digest != expected_digest {
        return Err(StorageError::PlanInvalid(
            "plan digest mismatch (plan may have been modified or forged)".to_string(),
        ));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn scan_cleanup_items(
    targets: &[CleanupTargetKind],
    keep_versions: u32,
    env: &CleanupScanEnv,
) -> Result<Vec<CleanupItem>> {
    if keep_versions > MAX_KEEP_VERSIONS {
        return Err(StorageError::InvalidArgument(format!(
            "--keep must be <= {MAX_KEEP_VERSIONS}"
        )));
    }
    let mut items = Vec::new();

    for target in targets {
        match target {
            CleanupTargetKind::Pacman => {
                let reclaimable = query_paccache_reclaimable(keep_versions);
                if reclaimable > 0 {
                    items.push(CleanupItem {
                        target: CleanupTargetKind::Pacman,
                        path: env.pacman_cache_dir.display().to_string(),
                        description: format!(
                            "Prune pacman package cache keeping latest {keep_versions} version(s)"
                        ),
                        reclaimable_bytes: reclaimable,
                        risk_tier: RiskTier::Low,
                        command_hint: format!("paccache -rk{keep_versions}"),
                        requires_root: true,
                        keep_versions: Some(keep_versions),
                        user_decides: false,
                        note: None,
                        action_mode: CleanupActionMode::ExternalCommand,
                        file_filter: None,
                    });
                }
            }
            CleanupTargetKind::Aur => {
                let aur_dirs = [
                    ("paru clone cache", env.xdg_cache_home.join("paru/clone")),
                    ("yay build cache", env.xdg_cache_home.join("yay")),
                ];
                for (desc, dir) in aur_dirs {
                    let bytes = directory_size_bytes(&dir);
                    if bytes > 0 {
                        items.push(CleanupItem {
                            target: CleanupTargetKind::Aur,
                            path: dir.display().to_string(),
                            description: format!("Clear {desc}"),
                            reclaimable_bytes: bytes,
                            risk_tier: RiskTier::Low,
                            command_hint: format!("remove contents of {}", dir.display()),
                            requires_root: false,
                            keep_versions: None,
                            user_decides: false,
                            note: None,
                            action_mode: CleanupActionMode::ClearDirContents,
                            file_filter: None,
                        });
                    }
                }
            }
            CleanupTargetKind::Journal => {
                let used = query_journal_disk_usage();
                let reclaimable = used.saturating_sub(JOURNAL_KEEP_BYTES);
                if reclaimable > 0 {
                    items.push(CleanupItem {
                        target: CleanupTargetKind::Journal,
                        path: "/var/log/journal".to_string(),
                        description: format!(
                            "Vacuum systemd journal logs down to {JOURNAL_KEEP_SIZE_ARG}"
                        ),
                        reclaimable_bytes: reclaimable,
                        risk_tier: RiskTier::Medium,
                        command_hint: format!("journalctl --vacuum-size={JOURNAL_KEEP_SIZE_ARG}"),
                        requires_root: true,
                        keep_versions: None,
                        user_decides: false,
                        note: None,
                        action_mode: CleanupActionMode::ExternalCommand,
                        file_filter: None,
                    });
                }
            }
            CleanupTargetKind::Shaders => {
                let shader_dirs = [
                    (
                        "Mesa shader cache",
                        env.xdg_cache_home.join("mesa_shader_cache"),
                    ),
                    ("NVIDIA shader cache", env.xdg_cache_home.join("nvidia")),
                    (
                        "Steam shader cache",
                        env.home_dir
                            .join(".local/share/Steam/steamapps/shadercache"),
                    ),
                ];
                for (desc, dir) in shader_dirs {
                    let bytes = directory_size_bytes(&dir);
                    if bytes > 0 {
                        items.push(CleanupItem {
                            target: CleanupTargetKind::Shaders,
                            path: dir.display().to_string(),
                            description: format!("Clear {desc}"),
                            reclaimable_bytes: bytes,
                            risk_tier: RiskTier::Low,
                            command_hint: format!("remove contents of {}", dir.display()),
                            requires_root: false,
                            keep_versions: None,
                            user_decides: false,
                            note: None,
                            action_mode: CleanupActionMode::ClearDirContents,
                            file_filter: None,
                        });
                    }
                }
            }
        }
    }

    Ok(items)
}

#[cfg(target_os = "windows")]
pub fn scan_cleanup_items(
    targets: &[CleanupTargetKind],
    keep_versions: u32,
    env: &CleanupScanEnv,
) -> Result<Vec<CleanupItem>> {
    if keep_versions > MAX_KEEP_VERSIONS {
        return Err(StorageError::InvalidArgument(format!(
            "--keep must be <= {MAX_KEEP_VERSIONS}"
        )));
    }
    Ok(crate::windows::scan_windows_cleanup_items(targets, env))
}

#[cfg(target_os = "android")]
pub fn scan_cleanup_items(
    targets: &[CleanupTargetKind],
    keep_versions: u32,
    _env: &CleanupScanEnv,
) -> Result<Vec<CleanupItem>> {
    if keep_versions > MAX_KEEP_VERSIONS {
        return Err(StorageError::InvalidArgument(format!(
            "--keep must be <= {MAX_KEEP_VERSIONS}"
        )));
    }
    Ok(crate::platform::android::scan_android_cleanup_items(
        targets,
    ))
}

#[cfg(target_os = "linux")]
pub fn default_cleanup_targets() -> Vec<CleanupTargetKind> {
    vec![
        CleanupTargetKind::Pacman,
        CleanupTargetKind::Aur,
        CleanupTargetKind::Journal,
        CleanupTargetKind::Shaders,
    ]
}

#[cfg(target_os = "windows")]
pub fn default_cleanup_targets() -> Vec<CleanupTargetKind> {
    vec![
        CleanupTargetKind::Temp,
        CleanupTargetKind::Shaders,
        CleanupTargetKind::RecycleBin,
        CleanupTargetKind::DevCache,
        CleanupTargetKind::Browser,
        CleanupTargetKind::AppCache,
        CleanupTargetKind::Updates,
        CleanupTargetKind::Review,
    ]
}

#[cfg(target_os = "android")]
pub fn default_cleanup_targets() -> Vec<CleanupTargetKind> {
    vec![
        CleanupTargetKind::Thumbnails,
        CleanupTargetKind::EmptyDirs,
        CleanupTargetKind::Trash,
        CleanupTargetKind::Downloads,
    ]
}

pub fn scan_cleanup_plan(
    targets: &[CleanupTargetKind],
    keep_versions: u32,
    env: &CleanupScanEnv,
) -> Result<ActionPlan> {
    let items = scan_cleanup_items(targets, keep_versions, env)?;
    build_action_plan(
        items,
        keep_versions,
        now_epoch_secs(),
        DEFAULT_PLAN_TTL_SECS,
    )
}

#[cfg(target_os = "linux")]
fn query_paccache_reclaimable(keep_versions: u32) -> u64 {
    let arg = format!("-dk{keep_versions}");
    let Ok(out) = std::process::Command::new("/usr/bin/paccache")
        .arg(&arg)
        .output()
    else {
        return 0;
    };
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    parse_paccache_dry_run(&combined)
}

#[cfg(target_os = "linux")]
fn query_journal_disk_usage() -> u64 {
    let Ok(out) = std::process::Command::new("/usr/bin/journalctl")
        .arg("--disk-usage")
        .output()
    else {
        return 0;
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_journal_disk_usage(&stdout)
}

#[cfg(target_os = "linux")]
pub fn allowed_user_cleanup_roots(env: &CleanupScanEnv) -> Vec<PathBuf> {
    vec![
        env.xdg_cache_home.join("paru/clone"),
        env.xdg_cache_home.join("yay"),
        env.xdg_cache_home.join("mesa_shader_cache"),
        env.xdg_cache_home.join("nvidia"),
        env.home_dir
            .join(".local/share/Steam/steamapps/shadercache"),
    ]
}

#[cfg(target_os = "windows")]
pub fn allowed_user_cleanup_roots(env: &CleanupScanEnv) -> Vec<PathBuf> {
    crate::windows::windows_allowed_cleanup_roots(env)
}

#[cfg(target_os = "android")]
pub fn allowed_user_cleanup_roots(_env: &CleanupScanEnv) -> Vec<PathBuf> {
    crate::platform::android::android_allowed_cleanup_roots(Path::new(
        crate::platform::android::PRIMARY_STORAGE_ROOT,
    ))
}

pub fn clear_directory_contents_checked(
    target_path: &Path,
    allowed_roots: &[PathBuf],
) -> Result<u64> {
    let canonical_target = std::fs::canonicalize(target_path)?;
    let is_allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|canon_root| canon_root == canonical_target)
            .unwrap_or(false)
    });
    if !is_allowed {
        return Err(StorageError::GuardrailBlocked(format!(
            "refusing to clean non-allowlisted user cache path: {}",
            target_path.display()
        )));
    }
    let before = directory_size_bytes(&canonical_target);
    for entry in std::fs::read_dir(&canonical_target)? {
        let entry = entry?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)?;
        if meta.is_dir() && !meta.is_symlink() {
            #[cfg(target_os = "windows")]
            if crate::windows::windows_is_reparse_point(&meta) {
                let _ = std::fs::remove_dir(&path);
                continue;
            }
            #[cfg(target_os = "windows")]
            {
                let _ = remove_dir_best_effort(&path);
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::fs::remove_dir_all(&path)?;
            }
        } else {
            #[cfg(target_os = "windows")]
            {
                let _ = std::fs::remove_file(&path);
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::fs::remove_file(&path)?;
            }
        }
    }
    let after = directory_size_bytes(&canonical_target);
    Ok(before.saturating_sub(after))
}

#[cfg(target_os = "windows")]
fn remove_dir_best_effort(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if meta.file_type().is_symlink() || crate::windows::windows_is_reparse_point(&meta) {
                let _ = std::fs::remove_dir(&path);
            } else {
                let _ = remove_dir_best_effort(&path);
            }
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    std::fs::remove_dir(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_paccache_and_journal_outputs() {
        assert_eq!(
            parse_paccache_dry_run("==> no candidate packages found for pruning\n"),
            0
        );
        let pac = "==> finished dry run: 24 candidates (disk space saved: 1.5 GiB)\n";
        assert_eq!(
            parse_paccache_dry_run(pac),
            (1.5 * 1024.0 * 1024.0 * 1024.0) as u64
        );

        let j = "Archived and active journals take up 256.0M in the file system.\n";
        assert_eq!(parse_journal_disk_usage(j), 256 * 1024 * 1024);
    }

    #[test]
    fn plan_digest_verification_catches_tampering_and_expiry() {
        let item = CleanupItem {
            target: CleanupTargetKind::Pacman,
            path: "/var/cache/pacman/pkg".to_string(),
            description: "Prune".to_string(),
            reclaimable_bytes: 1_000_000,
            risk_tier: RiskTier::Low,
            command_hint: "paccache -rk3".to_string(),
            requires_root: true,
            keep_versions: Some(3),
            user_decides: false,
            note: None,
            action_mode: CleanupActionMode::ExternalCommand,
            file_filter: None,
        };
        let mut plan = build_action_plan(vec![item], 3, 1000, 600).expect("build");
        verify_action_plan(&plan, &plan.plan_digest.clone(), 1200).expect("valid");

        // Expired
        let err = verify_action_plan(&plan, &plan.plan_digest.clone(), 1700).unwrap_err();
        assert_eq!(err.exit_code(), 4);

        // Tampered item
        let orig_digest = plan.plan_digest.clone();
        plan.items[0].path = "/etc".to_string();
        let err = verify_action_plan(&plan, &orig_digest, 1200).unwrap_err();
        assert_eq!(err.exit_code(), 4);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn scans_temp_user_cache_and_cleans_safely() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("cache");
        let home = tmp.path().join("home");
        let mesa = cache.join("mesa_shader_cache");
        std::fs::create_dir_all(&mesa).unwrap();
        std::fs::write(mesa.join("shader.bin"), vec![0u8; 4096]).unwrap();

        let env = CleanupScanEnv {
            xdg_cache_home: cache.clone(),
            home_dir: home,
            pacman_cache_dir: tmp.path().join("pacman"),
        };
        let items = scan_cleanup_items(&[CleanupTargetKind::Shaders], 3, &env).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].reclaimable_bytes, 4096);

        let roots = allowed_user_cleanup_roots(&env);
        let removed = clear_directory_contents_checked(&mesa, &roots).unwrap();
        assert_eq!(removed, 4096);
        assert_eq!(directory_size_bytes(&mesa), 0);

        let outside = tmp.path().join("evil");
        std::fs::create_dir_all(&outside).unwrap();
        let blocked = clear_directory_contents_checked(&outside, &roots).unwrap_err();
        assert_eq!(blocked.exit_code(), 4);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_cleanup_guardrail_blocks_non_allowlisted() {
        let tmp = tempfile::tempdir().unwrap();
        let mesa = tmp.path().join("mesa_shader_cache");
        std::fs::create_dir_all(&mesa).unwrap();
        std::fs::write(mesa.join("a.bin"), vec![1u8; 2048]).unwrap();

        let env = CleanupScanEnv {
            xdg_cache_home: tmp.path().to_path_buf(),
            home_dir: tmp.path().to_path_buf(),
            pacman_cache_dir: PathBuf::new(),
        };
        let roots = allowed_user_cleanup_roots(&env);
        let freed = clear_directory_contents_checked(&mesa, &roots).unwrap();
        assert_eq!(freed, 2048);

        let outside = tmp.path().join("evil");
        std::fs::create_dir_all(&outside).unwrap();
        let blocked = clear_directory_contents_checked(&outside, &roots).unwrap_err();
        assert_eq!(blocked.exit_code(), 4);
    }
}
