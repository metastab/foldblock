mod exec;
mod jobs;
mod polkit;

use std::sync::Arc;
use std::time::Duration;

use exec::{
    ensure_not_protected_for_destructive_op, resolve_and_validate_device, resolve_btrfs_mount,
    run_allowlisted, validate_path_token, validate_snapper_config, validate_snapshot_description,
    BIN_BTRFS, BIN_COMPSIZE, BIN_JOURNALCTL, BIN_PACCACHE, BIN_PACMAN, BIN_SMARTCTL, BIN_SNAPPER,
};
use jobs::{make_job_object_path, JobObject, JobRegistry, JobSnapshot};
use polkit::{authorize_sender, HelperDbusError};
use storage_core::apps::{is_protected_package, validate_pacman_package_name};
use storage_core::btrfs::{parse_btrfs_subvolumes, parse_btrfs_usage, parse_compsize};
use storage_core::cleanup::{
    scan_cleanup_plan, verify_action_plan, CleanupScanEnv, JOURNAL_KEEP_SIZE_ARG, MAX_KEEP_VERSIONS,
};
use storage_core::model::{
    now_epoch_secs, ActionPlan, BtrfsSummary, CleanupExecutionResult, CleanupTargetKind,
};
use storage_core::smart::parse_smartctl_json;
use storage_core::snapper::parse_snapper_json;
use tokio::process::Command;
use tokio::sync::{watch, Mutex};
use tracing::{error, info, warn};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

const IDLE_SHUTDOWN_SECS: u64 = 120;

struct HelperService {
    conn: Connection,
    jobs: JobRegistry,
    last_activity: Arc<Mutex<tokio::time::Instant>>,
}

impl HelperService {
    async fn touch(&self) {
        *self.last_activity.lock().await = tokio::time::Instant::now();
    }
}

#[zbus::interface(name = "org.storagemgr.Helper1")]
impl HelperService {
    async fn plan_cleanup(
        &self,
        #[zbus(header)] header: Header<'_>,
        targets: Vec<String>,
        keep_versions: u32,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.diagnostics.read",
            interactive,
        )
        .await?;

        if keep_versions > MAX_KEEP_VERSIONS {
            return Err(HelperDbusError::InvalidArgument(format!(
                "keep_versions must be <= {MAX_KEEP_VERSIONS}"
            )));
        }

        let parsed_targets: Vec<CleanupTargetKind> = if targets.is_empty() {
            vec![CleanupTargetKind::Pacman, CleanupTargetKind::Journal]
        } else {
            let mut v = Vec::new();
            for t in &targets {
                let kind = CleanupTargetKind::parse(t).ok_or_else(|| {
                    HelperDbusError::InvalidArgument(format!("unknown cleanup target `{t}`"))
                })?;
                if matches!(kind, CleanupTargetKind::Pacman | CleanupTargetKind::Journal) {
                    v.push(kind);
                }
            }
            v
        };

        let env = CleanupScanEnv::from_process_env();
        let plan = scan_cleanup_plan(&parsed_targets, keep_versions, &env)?;
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.diagnostics.read", op = "PlanCleanup", digest = %plan.plan_digest, "planned root cleanup");
        serde_json::to_string(&plan)
            .map_err(|e| HelperDbusError::Internal(format!("serialize plan: {e}")))
    }

    async fn execute_plan(
        &self,
        #[zbus(header)] header: Header<'_>,
        plan_json: String,
        expected_digest: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.btrfs.maintain",
            interactive,
        )
        .await?;

        let plan = validate_plan_for_execution(&plan_json, &expected_digest, now_epoch_secs())?;

        let mut executed_items = 0usize;
        let mut reclaimed_bytes_estimated = 0u64;
        let mut messages = Vec::new();

        for item in &plan.items {
            match item.target {
                CleanupTargetKind::Pacman => {
                    let keep = item.keep_versions.unwrap_or(plan.keep_versions);
                    if keep > MAX_KEEP_VERSIONS {
                        return Err(HelperDbusError::PlanInvalid(
                            "keep_versions exceeds safety limit".to_string(),
                        ));
                    }
                    let arg = format!("-rk{keep}");
                    let out = run_allowlisted(BIN_PACCACHE, &[&arg]).await?;
                    if !out.status.success() {
                        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        return Err(HelperDbusError::CommandFailed(format!(
                            "paccache failed: {stderr}"
                        )));
                    }
                    executed_items += 1;
                    reclaimed_bytes_estimated =
                        reclaimed_bytes_estimated.saturating_add(item.reclaimable_bytes);
                    messages.push(format!("paccache {arg}: ok"));
                }
                CleanupTargetKind::Journal => {
                    let arg = format!("--vacuum-size={JOURNAL_KEEP_SIZE_ARG}");
                    let out = run_allowlisted(BIN_JOURNALCTL, &[&arg]).await?;
                    if !out.status.success() {
                        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                        return Err(HelperDbusError::CommandFailed(format!(
                            "journalctl vacuum failed: {stderr}"
                        )));
                    }
                    executed_items += 1;
                    reclaimed_bytes_estimated =
                        reclaimed_bytes_estimated.saturating_add(item.reclaimable_bytes);
                    messages.push(format!("journalctl {arg}: ok"));
                }
                CleanupTargetKind::Aur | CleanupTargetKind::Shaders => {
                    // User-space caches are intentionally skipped by the root helper
                    // and cleaned unprivileged by `storagectl`.
                    messages.push(format!(
                        "{}: skipped by root helper (handled unprivileged)",
                        item.target.as_str()
                    ));
                }
            }
        }

        info!(
            uid = ?uid,
            sender = %sender,
            action = "org.storagemgr.btrfs.maintain",
            op = "ExecutePlan",
            digest = %plan.plan_digest,
            executed_items,
            "executed cleanup plan"
        );

        let result = CleanupExecutionResult {
            plan_digest: plan.plan_digest,
            executed_items,
            reclaimed_bytes_estimated,
            messages,
        };
        serde_json::to_string(&result)
            .map_err(|e| HelperDbusError::Internal(format!("serialize result: {e}")))
    }

    async fn read_smart(
        &self,
        #[zbus(header)] header: Header<'_>,
        device_or_uuid: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.diagnostics.read",
            interactive,
        )
        .await?;

        let dev_path = resolve_and_validate_device(&device_or_uuid)?;
        let dev_str = dev_path.to_string_lossy().into_owned();
        let out = run_allowlisted(BIN_SMARTCTL, &["-j", "-H", "-A", &dev_str]).await?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        // smartctl uses exit status bitmask even on healthy/warning JSON output; parse JSON if non-empty
        if stdout.trim().is_empty() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(HelperDbusError::CommandFailed(format!(
                "smartctl produced no output: {stderr}"
            )));
        }
        let smart = parse_smartctl_json(&dev_str, &stdout)?;
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.diagnostics.read", target = %dev_str, passed = smart.passed, "read SMART");
        serde_json::to_string(&smart)
            .map_err(|e| HelperDbusError::Internal(format!("serialize SMART: {e}")))
    }

    async fn inspect_btrfs(
        &self,
        #[zbus(header)] header: Header<'_>,
        mount_point: String,
        include_compsize: bool,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.diagnostics.read",
            interactive,
        )
        .await?;

        let canon_mount = resolve_btrfs_mount(&mount_point)?;
        let mount_str = canon_mount.to_string_lossy().into_owned();

        let usage_out =
            run_allowlisted(BIN_BTRFS, &["filesystem", "usage", "-b", &mount_str]).await?;
        let usage = if usage_out.status.success() {
            Some(parse_btrfs_usage(
                &mount_str,
                &String::from_utf8_lossy(&usage_out.stdout),
            )?)
        } else {
            None
        };

        let subvol_out = run_allowlisted(BIN_BTRFS, &["subvolume", "list", &mount_str]).await?;
        if !subvol_out.status.success() {
            let stderr = String::from_utf8_lossy(&subvol_out.stderr)
                .trim()
                .to_string();
            return Err(HelperDbusError::CommandFailed(format!(
                "btrfs subvolume list failed: {stderr}"
            )));
        }
        let subvolumes = parse_btrfs_subvolumes(&String::from_utf8_lossy(&subvol_out.stdout))?;

        let compsize = if include_compsize && std::path::Path::new(BIN_COMPSIZE).exists() {
            match run_allowlisted(BIN_COMPSIZE, &[&mount_str]).await {
                Ok(out) if out.status.success() => {
                    parse_compsize(&mount_str, &String::from_utf8_lossy(&out.stdout)).ok()
                }
                _ => None,
            }
        } else {
            None
        };

        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.diagnostics.read", target = %mount_str, subvols = subvolumes.len(), "inspected Btrfs");

        let summary = BtrfsSummary {
            mount_point: mount_str,
            usage,
            subvolumes,
            compsize,
        };
        serde_json::to_string(&summary)
            .map_err(|e| HelperDbusError::Internal(format!("serialize BtrfsSummary: {e}")))
    }

    async fn list_snapshots(
        &self,
        #[zbus(header)] header: Header<'_>,
        config: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.diagnostics.read",
            interactive,
        )
        .await?;

        let filter = if config.trim().is_empty() {
            None
        } else {
            validate_snapper_config(&config)?;
            Some(config.as_str())
        };

        let out = if let Some(cfg) = filter {
            run_allowlisted(BIN_SNAPPER, &["--jsonout", "-c", cfg, "list"]).await?
        } else {
            run_allowlisted(BIN_SNAPPER, &["--jsonout", "list"]).await?
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(HelperDbusError::CommandFailed(format!(
                "snapper list failed: {stderr}"
            )));
        }
        let snaps = parse_snapper_json(filter, &String::from_utf8_lossy(&out.stdout))?;
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.diagnostics.read", count = snaps.len(), "listed snapper snapshots");
        serde_json::to_string(&snaps)
            .map_err(|e| HelperDbusError::Internal(format!("serialize snapshots: {e}")))
    }

    async fn create_snapshot(
        &self,
        #[zbus(header)] header: Header<'_>,
        config: String,
        description: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.btrfs.snapshot.create",
            interactive,
        )
        .await?;

        let cfg = if config.trim().is_empty() {
            "root"
        } else {
            config.as_str()
        };
        validate_snapper_config(cfg)?;
        let desc = if description.trim().is_empty() {
            "storagectl manual snapshot"
        } else {
            description.as_str()
        };
        validate_snapshot_description(desc)?;

        let out = run_allowlisted(
            BIN_SNAPPER,
            &["-c", cfg, "create", "--print-number", "--description", desc],
        )
        .await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(HelperDbusError::CommandFailed(format!(
                "snapper create failed: {stderr}"
            )));
        }
        let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.btrfs.snapshot.create", config = cfg, snapshot_id = %id, "created snapshot");
        Ok(id)
    }

    async fn delete_snapshot(
        &self,
        #[zbus(header)] header: Header<'_>,
        config: String,
        snapshot_id: u64,
        dry_run: bool,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.btrfs.snapshot.delete",
            interactive,
        )
        .await?;

        if snapshot_id == 0 {
            return Err(HelperDbusError::GuardrailBlocked(
                "refusing to delete snapper snapshot 0 (active current subvolume)".to_string(),
            ));
        }

        let cfg = if config.trim().is_empty() {
            "root"
        } else {
            config.as_str()
        };
        validate_snapper_config(cfg)?;

        if dry_run {
            let list_out = run_allowlisted(BIN_SNAPPER, &["--jsonout", "-c", cfg, "list"]).await?;
            if !list_out.status.success() {
                let stderr = String::from_utf8_lossy(&list_out.stderr).trim().to_string();
                return Err(HelperDbusError::CommandFailed(format!(
                    "snapper list failed: {stderr}"
                )));
            }
            let snaps = parse_snapper_json(Some(cfg), &String::from_utf8_lossy(&list_out.stdout))?;
            let found = snaps.iter().any(|s| s.number == snapshot_id);
            if !found {
                return Err(HelperDbusError::InvalidArgument(format!(
                    "snapshot #{snapshot_id} not found in config `{cfg}`"
                )));
            }
            return Ok(format!(
                "dry-run: would delete snapshot #{snapshot_id} from config `{cfg}`"
            ));
        }

        let id_str = snapshot_id.to_string();
        let out = run_allowlisted(BIN_SNAPPER, &["-c", cfg, "delete", &id_str]).await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(HelperDbusError::CommandFailed(format!(
                "snapper delete failed: {stderr}"
            )));
        }
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.btrfs.snapshot.delete", config = cfg, snapshot_id, "deleted snapshot");
        Ok(format!(
            "deleted snapshot #{snapshot_id} from config `{cfg}`"
        ))
    }

    async fn start_btrfs_job(
        &self,
        #[zbus(header)] header: Header<'_>,
        operation: String,
        mount_point: String,
        dusage: u8,
        interactive: bool,
    ) -> Result<OwnedObjectPath, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.btrfs.maintain",
            interactive,
        )
        .await?;

        if operation != "scrub" && operation != "balance" {
            return Err(HelperDbusError::InvalidArgument(format!(
                "unsupported btrfs job operation `{operation}` (expected `scrub` or `balance`)"
            )));
        }
        if operation == "balance" && dusage > 100 {
            return Err(HelperDbusError::InvalidArgument(
                "balance --dusage must be 0..=100".to_string(),
            ));
        }

        let canon_mount = resolve_btrfs_mount(&mount_point)?;
        let mount_str = canon_mount.to_string_lossy().into_owned();

        let job_id = self.jobs.allocate_id();
        let obj_path = make_job_object_path(&job_id)?;
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        let snap = JobSnapshot {
            id: job_id.clone(),
            object_path: obj_path.to_string(),
            operation: operation.clone(),
            target: mount_str.clone(),
            state: "running".to_string(),
            percent: 0,
            message: format!("Starting btrfs {operation} on {mount_str}"),
        };
        self.jobs.insert(snap, cancel_tx.clone()).await;

        let job_obj = JobObject::new(
            job_id.clone(),
            self.jobs.clone(),
            cancel_tx,
            self.conn.clone(),
            self.last_activity.clone(),
        );
        self.conn
            .object_server()
            .at(obj_path.as_str(), job_obj)
            .await
            .map_err(|e| HelperDbusError::Internal(format!("register job object: {e}")))?;

        let conn_clone = self.conn.clone();
        let jobs_clone = self.jobs.clone();
        let last_act = self.last_activity.clone();
        let op_clone = operation.clone();
        let mount_clone = mount_str.clone();
        let obj_path_str = obj_path.to_string();
        let job_id_clone = job_id.clone();

        tokio::spawn(async move {
            let mut cmd = Command::new(BIN_BTRFS);
            if op_clone == "scrub" {
                cmd.args(["scrub", "start", "-B", &mount_clone]);
            } else {
                let dusage_arg = format!("-dusage={dusage}");
                cmd.args(["balance", "start", &dusage_arg, &mount_clone]);
            }
            cmd.kill_on_drop(true);

            let emitter = SignalEmitter::new(&conn_clone, obj_path_str.as_str()).ok();
            if let Some(ref em) = emitter {
                let _ = JobObject::progress(
                    em,
                    5,
                    &format!("Running btrfs {op_clone} on {mount_clone}"),
                )
                .await;
            }

            let mut child = match cmd.spawn() {
                Ok(c) => c,
                Err(e) => {
                    let msg = format!("failed to spawn btrfs {op_clone}: {e}");
                    jobs_clone
                        .update(&job_id_clone, Some("failed"), 100, msg.clone())
                        .await;
                    if let Some(ref em) = emitter {
                        let _ = JobObject::progress(em, 100, &msg).await;
                    }
                    return;
                }
            };

            let mut tick = tokio::time::interval(Duration::from_secs(2));
            let mut pct: u8 = 10;
            loop {
                tokio::select! {
                    status = child.wait() => {
                        *last_act.lock().await = tokio::time::Instant::now();
                        match status {
                            Ok(st) if st.success() => {
                                let msg = format!("btrfs {op_clone} completed on {mount_clone}");
                                jobs_clone.update(&job_id_clone, Some("completed"), 100, msg.clone()).await;
                                if let Some(ref em) = emitter {
                                    let _ = JobObject::progress(em, 100, &msg).await;
                                }
                            }
                            Ok(st) => {
                                let msg = format!("btrfs {op_clone} exited with status {st}");
                                jobs_clone.update(&job_id_clone, Some("failed"), 100, msg.clone()).await;
                                if let Some(ref em) = emitter {
                                    let _ = JobObject::progress(em, 100, &msg).await;
                                }
                            }
                            Err(e) => {
                                let msg = format!("btrfs {op_clone} wait error: {e}");
                                jobs_clone.update(&job_id_clone, Some("failed"), 100, msg.clone()).await;
                                if let Some(ref em) = emitter {
                                    let _ = JobObject::progress(em, 100, &msg).await;
                                }
                            }
                        }
                        break;
                    }
                    _ = cancel_rx.changed() => {
                        if *cancel_rx.borrow() {
                            let _ = child.kill().await;
                            let _ = Command::new(BIN_BTRFS)
                                .args([op_clone.as_str(), "cancel", &mount_clone])
                                .status()
                                .await;
                            let msg = format!("btrfs {op_clone} cancelled");
                            jobs_clone.update(&job_id_clone, Some("cancelled"), 100, msg.clone()).await;
                            if let Some(ref em) = emitter {
                                let _ = JobObject::progress(em, 100, &msg).await;
                            }
                            break;
                        }
                    }
                    _ = tick.tick() => {
                        pct = (pct + 5).min(95);
                        let msg = format!("btrfs {op_clone} in progress on {mount_clone}");
                        jobs_clone.update(&job_id_clone, None, pct, msg.clone()).await;
                        if let Some(ref em) = emitter {
                            let _ = JobObject::progress(em, pct, &msg).await;
                        }
                    }
                }
            }
        });

        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.btrfs.maintain", op = %operation, target = %mount_str, job = %obj_path, "started btrfs job");
        Ok(obj_path)
    }

    async fn get_btrfs_op_status(
        &self,
        #[zbus(header)] header: Header<'_>,
        operation: String,
        mount_point: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.diagnostics.read",
            interactive,
        )
        .await?;

        if operation != "scrub" && operation != "balance" {
            return Err(HelperDbusError::InvalidArgument(format!(
                "unsupported btrfs operation `{operation}`"
            )));
        }
        let canon_mount = resolve_btrfs_mount(&mount_point)?;
        let mount_str = canon_mount.to_string_lossy().into_owned();
        let out = run_allowlisted(BIN_BTRFS, &[&operation, "status", &mount_str]).await?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(text.trim().to_string())
    }

    async fn cancel_btrfs_op(
        &self,
        #[zbus(header)] header: Header<'_>,
        operation: String,
        mount_point: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.btrfs.maintain",
            interactive,
        )
        .await?;

        if operation != "scrub" && operation != "balance" {
            return Err(HelperDbusError::InvalidArgument(format!(
                "unsupported btrfs operation `{operation}`"
            )));
        }
        let canon_mount = resolve_btrfs_mount(&mount_point)?;
        let mount_str = canon_mount.to_string_lossy().into_owned();

        let _ = self.jobs.cancel_matching(&operation, &mount_str).await;
        let out = run_allowlisted(BIN_BTRFS, &[&operation, "cancel", &mount_str]).await?;
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.btrfs.maintain", op = %operation, target = %mount_str, "cancelled btrfs op");
        Ok(text.trim().to_string())
    }

    async fn list_active_jobs(&self) -> Vec<String> {
        self.touch().await;
        self.jobs.active_job_descriptions().await
    }

    /// Reserved preflight guardrail endpoint for future destructive device actions.
    async fn preflight_destructive(
        &self,
        #[zbus(header)] header: Header<'_>,
        target: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.device.destructive",
            interactive,
        )
        .await?;
        validate_path_token(&target, "target")?;
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo")
            .map_err(|e| HelperDbusError::Internal(e.to_string()))?;
        let swaps = std::fs::read_to_string("/proc/swaps").unwrap_or_default();
        ensure_not_protected_for_destructive_op(&target, &mountinfo, &swaps)?;
        info!(uid = ?uid, sender = %sender, action = "org.storagemgr.device.destructive", target = %target, "destructive preflight passed (v1 stub)");
        Err(HelperDbusError::Unsupported(
            "destructive disk partitioning is not implemented in v1".to_string(),
        ))
    }

    async fn remove_package(
        &self,
        #[zbus(header)] header: Header<'_>,
        package_name: String,
        interactive: bool,
    ) -> Result<String, HelperDbusError> {
        self.touch().await;
        let (sender, uid) = authorize_sender(
            &self.conn,
            &header,
            "org.storagemgr.package.remove",
            interactive,
        )
        .await?;

        validate_package_removal_guardrail(&package_name)?;

        let check_out = run_allowlisted(BIN_PACMAN, &["-Q", "--", &package_name]).await?;
        if !check_out.status.success() {
            return Err(HelperDbusError::InvalidArgument(format!(
                "package `{package_name}` is not installed"
            )));
        }

        let out =
            run_allowlisted(BIN_PACMAN, &["-Rns", "--noconfirm", "--", &package_name]).await?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            return Err(HelperDbusError::CommandFailed(format!(
                "pacman -Rns failed for `{package_name}`: {detail}"
            )));
        }

        info!(
            uid = ?uid,
            sender = %sender,
            action = "org.storagemgr.package.remove",
            package = %package_name,
            "removed package via pacman -Rns"
        );
        Ok(format!("removed package `{package_name}`"))
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let jobs = JobRegistry::new();
    let last_activity = Arc::new(Mutex::new(tokio::time::Instant::now()));

    let conn = Connection::system().await?;
    let service = HelperService {
        conn: conn.clone(),
        jobs: jobs.clone(),
        last_activity: last_activity.clone(),
    };

    conn.object_server()
        .at("/org/storagemgr/Helper1", service)
        .await?;
    conn.request_name("org.storagemgr.Helper1").await?;
    info!("storaged-helper acquired org.storagemgr.Helper1 on system D-Bus");

    let idle_timeout = Duration::from_secs(IDLE_SHUTDOWN_SECS);
    let mut check_tick = tokio::time::interval(Duration::from_secs(10));

    loop {
        tokio::select! {
            _ = check_tick.tick() => {
                let elapsed = last_activity.lock().await.elapsed();
                let active = jobs.active_count().await;
                if active == 0 && elapsed >= idle_timeout {
                    info!("idle timeout ({IDLE_SHUTDOWN_SECS}s) reached with 0 active jobs; exiting");
                    break;
                }
            }
            _ = wait_for_shutdown() => {
                warn!("received shutdown signal; exiting storaged-helper");
                break;
            }
        }
    }

    if let Err(e) = conn.release_name("org.storagemgr.Helper1").await {
        error!("failed to release D-Bus name cleanly: {e}");
    }
    Ok(())
}

async fn wait_for_shutdown() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sigterm) => {
                tokio::select! {
                    _ = ctrl_c => {}
                    _ = sigterm.recv() => {}
                }
            }
            Err(_) => {
                let _ = ctrl_c.await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
    }
}

fn validate_plan_for_execution(
    plan_json: &str,
    expected_digest: &str,
    now_epoch: u64,
) -> Result<ActionPlan, HelperDbusError> {
    let plan: ActionPlan = serde_json::from_str(plan_json)
        .map_err(|e| HelperDbusError::PlanInvalid(format!("malformed plan JSON: {e}")))?;
    verify_action_plan(&plan, expected_digest, now_epoch)?;
    Ok(plan)
}

fn validate_package_removal_guardrail(package_name: &str) -> Result<(), HelperDbusError> {
    validate_pacman_package_name(package_name)?;
    if is_protected_package(package_name) {
        return Err(HelperDbusError::GuardrailBlocked(format!(
            "refusing to uninstall protected core package `{package_name}`"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use storage_core::cleanup::build_action_plan;
    use storage_core::model::{CleanupActionMode, CleanupItem, RiskTier};

    #[test]
    fn helper_plan_validation_rejects_mismatch_and_expiry() {
        let item = CleanupItem {
            target: CleanupTargetKind::Pacman,
            path: "/var/cache/pacman/pkg".to_string(),
            description: "Prune pacman".to_string(),
            reclaimable_bytes: 1024,
            risk_tier: RiskTier::Low,
            command_hint: "paccache -rk3".to_string(),
            requires_root: true,
            keep_versions: Some(3),
            user_decides: false,
            note: None,
            action_mode: CleanupActionMode::ExternalCommand,
            file_filter: None,
        };
        let plan = build_action_plan(vec![item], 3, 2000, 600).unwrap();
        let json = serde_json::to_string(&plan).unwrap();

        assert!(validate_plan_for_execution(&json, &plan.plan_digest, 2100).is_ok());

        let mismatch = validate_plan_for_execution(&json, "deadbeef", 2100).unwrap_err();
        assert!(matches!(mismatch, HelperDbusError::PlanInvalid(_)));

        let expired = validate_plan_for_execution(&json, &plan.plan_digest, 2700).unwrap_err();
        assert!(matches!(expired, HelperDbusError::PlanInvalid(_)));
    }

    #[test]
    fn helper_rejects_protected_and_invalid_packages() {
        assert!(matches!(
            validate_package_removal_guardrail("systemd"),
            Err(HelperDbusError::GuardrailBlocked(_))
        ));
        assert!(matches!(
            validate_package_removal_guardrail("-Rdd"),
            Err(HelperDbusError::InvalidArgument(_))
        ));
        assert!(validate_package_removal_guardrail("firefox").is_ok());
    }
}
