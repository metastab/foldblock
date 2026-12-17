use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use tokio::sync::{watch, Mutex, RwLock};
use zbus::message::Header;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedObjectPath;
use zbus::Connection;

use crate::polkit::{authorize_sender, HelperDbusError};

#[derive(Debug, Clone)]
pub struct JobSnapshot {
    pub id: String,
    pub object_path: String,
    pub operation: String,
    pub target: String,
    pub state: String,
    pub percent: u8,
    pub message: String,
}

#[derive(Clone)]
pub struct JobRegistry {
    next_id: Arc<AtomicU64>,
    jobs: Arc<RwLock<HashMap<String, JobEntry>>>,
}

struct JobEntry {
    snapshot: JobSnapshot,
    cancel_tx: watch::Sender<bool>,
}

impl JobRegistry {
    pub fn new() -> Self {
        Self {
            next_id: Arc::new(AtomicU64::new(1)),
            jobs: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn allocate_id(&self) -> String {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        format!("job_{n}")
    }

    pub async fn insert(&self, snap: JobSnapshot, cancel_tx: watch::Sender<bool>) {
        self.jobs.write().await.insert(
            snap.id.clone(),
            JobEntry {
                snapshot: snap,
                cancel_tx,
            },
        );
    }

    pub async fn update(&self, id: &str, state: Option<&str>, percent: u8, message: String) {
        if let Some(entry) = self.jobs.write().await.get_mut(id) {
            if let Some(st) = state {
                entry.snapshot.state = st.to_string();
            }
            entry.snapshot.percent = percent;
            entry.snapshot.message = message;
        }
    }

    pub async fn active_job_descriptions(&self) -> Vec<String> {
        self.jobs
            .read()
            .await
            .values()
            .filter(|e| e.snapshot.state == "running")
            .map(|e| {
                format!(
                    "{} ({} on {}): {}%",
                    e.snapshot.object_path,
                    e.snapshot.operation,
                    e.snapshot.target,
                    e.snapshot.percent
                )
            })
            .collect()
    }

    pub async fn active_count(&self) -> usize {
        self.jobs
            .read()
            .await
            .values()
            .filter(|e| e.snapshot.state == "running")
            .count()
    }

    pub async fn cancel_matching(&self, operation: &str, target: &str) -> usize {
        let guard = self.jobs.read().await;
        let mut count = 0;
        for entry in guard.values() {
            if entry.snapshot.state == "running"
                && entry.snapshot.operation == operation
                && entry.snapshot.target == target
            {
                let _ = entry.cancel_tx.send(true);
                count += 1;
            }
        }
        count
    }

    pub async fn snapshot(&self, id: &str) -> Option<JobSnapshot> {
        self.jobs.read().await.get(id).map(|e| e.snapshot.clone())
    }
}

pub struct JobObject {
    id: String,
    registry: JobRegistry,
    cancel_tx: watch::Sender<bool>,
    conn: Connection,
    last_activity: Arc<Mutex<tokio::time::Instant>>,
}

impl JobObject {
    pub fn new(
        id: String,
        registry: JobRegistry,
        cancel_tx: watch::Sender<bool>,
        conn: Connection,
        last_activity: Arc<Mutex<tokio::time::Instant>>,
    ) -> Self {
        Self {
            id,
            registry,
            cancel_tx,
            conn,
            last_activity,
        }
    }
}

#[zbus::interface(name = "org.storagemgr.Job1")]
impl JobObject {
    async fn cancel(&self, #[zbus(header)] header: Header<'_>) -> Result<(), HelperDbusError> {
        *self.last_activity.lock().await = tokio::time::Instant::now();
        authorize_sender(&self.conn, &header, "org.storagemgr.btrfs.maintain", true).await?;
        let _ = self.cancel_tx.send(true);
        self.registry
            .update(
                &self.id,
                Some("cancelled"),
                100,
                "Cancelled by caller".to_string(),
            )
            .await;
        Ok(())
    }

    #[zbus(property)]
    async fn job_id(&self) -> String {
        self.id.clone()
    }

    #[zbus(property)]
    async fn state(&self) -> String {
        self.registry
            .snapshot(&self.id)
            .await
            .map(|s| s.state)
            .unwrap_or_else(|| "unknown".to_string())
    }

    #[zbus(property)]
    async fn percent(&self) -> u8 {
        self.registry
            .snapshot(&self.id)
            .await
            .map(|s| s.percent)
            .unwrap_or(0)
    }

    #[zbus(property)]
    async fn message(&self) -> String {
        self.registry
            .snapshot(&self.id)
            .await
            .map(|s| s.message)
            .unwrap_or_default()
    }

    #[zbus(signal)]
    pub async fn progress(
        emitter: &SignalEmitter<'_>,
        percent: u8,
        message: &str,
    ) -> zbus::Result<()>;
}

pub fn make_job_object_path(job_id: &str) -> Result<OwnedObjectPath, HelperDbusError> {
    let raw = format!("/org/storagemgr/Jobs/{job_id}");
    OwnedObjectPath::try_from(raw)
        .map_err(|e| HelperDbusError::Internal(format!("invalid job object path: {e}")))
}
