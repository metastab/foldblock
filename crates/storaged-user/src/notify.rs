use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use storage_core::model::{HealthSeverity, StorageAlert};
use tokio::sync::Mutex;
use tracing::{debug, warn};
use zbus::zvariant::Value;

pub const DEFAULT_NOTIFY_COOLDOWN: Duration = Duration::from_secs(15 * 60);

#[derive(Clone)]
pub struct AlertNotifier {
    cooldown: Duration,
    last_sent: Arc<Mutex<HashMap<String, Instant>>>,
    enabled: bool,
}

impl AlertNotifier {
    pub fn new(cooldown: Duration, enabled: bool) -> Self {
        Self {
            cooldown,
            last_sent: Arc::new(Mutex::new(HashMap::new())),
            enabled,
        }
    }

    pub async fn should_send(&self, key: &str, now: Instant) -> bool {
        let mut guard = self.last_sent.lock().await;
        if let Some(prev) = guard.get(key) {
            if now.duration_since(*prev) < self.cooldown {
                return false;
            }
        }
        guard.insert(key.to_string(), now);
        true
    }

    pub async fn notify_alerts(&self, alerts: &[StorageAlert]) {
        if !self.enabled || alerts.is_empty() {
            return;
        }
        let now = Instant::now();
        for alert in alerts {
            if alert.severity == HealthSeverity::Ok {
                continue;
            }
            if alert.mount_point.as_deref() == Some("/boot/efi") {
                continue;
            }
            let cooldown_key = alert
                .mount_point
                .clone()
                .unwrap_or_else(|| alert.id.clone());
            if !self.should_send(&cooldown_key, now).await {
                debug!("suppressing notification for {cooldown_key} within cooldown");
                continue;
            }
            if let Err(e) = send_desktop_notification(alert).await {
                warn!("failed to send desktop notification: {e}");
            }
        }
    }
}

async fn send_desktop_notification(alert: &StorageAlert) -> zbus::Result<()> {
    let conn = zbus::Connection::session().await?;
    let proxy = zbus::Proxy::new(
        &conn,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .await?;

    let urgency: u8 = match alert.severity {
        HealthSeverity::Critical => 2,
        HealthSeverity::Warning | HealthSeverity::Busy => 1,
        HealthSeverity::Ok => 0,
    };

    let summary = match alert.severity {
        HealthSeverity::Critical => "Storage Critical Alert",
        HealthSeverity::Warning => "Storage Space Warning",
        HealthSeverity::Busy => "Storage Device Busy",
        HealthSeverity::Ok => "Storage Status",
    };

    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::U8(urgency));

    let actions: Vec<&str> = Vec::new();
    let _: u32 = proxy
        .call(
            "Notify",
            &(
                "storaged-user",
                0u32,
                "drive-harddisk",
                summary,
                alert.message.as_str(),
                actions,
                hints,
                8000i32,
            ),
        )
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn respects_per_mount_cooldown() {
        let notifier = AlertNotifier::new(Duration::from_secs(900), false);
        let t0 = Instant::now();
        assert!(notifier.should_send("/boot", t0).await);
        assert!(
            !notifier
                .should_send("/boot", t0 + Duration::from_secs(60))
                .await
        );
        assert!(
            notifier
                .should_send("/", t0 + Duration::from_secs(60))
                .await
        );
        assert!(
            notifier
                .should_send("/boot", t0 + Duration::from_secs(901))
                .await
        );
    }
}
