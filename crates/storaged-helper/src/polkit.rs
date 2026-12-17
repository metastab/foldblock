use std::collections::HashMap;

use zbus::message::Header;
use zbus::zvariant::Value;
use zbus::Connection;

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.storagemgr.Error")]
pub enum HelperDbusError {
    #[zbus(name = "AuthDenied")]
    AuthDenied(String),
    #[zbus(name = "AuthCancelled")]
    AuthCancelled(String),
    #[zbus(name = "NoPolkitAgent")]
    NoPolkitAgent(String),
    #[zbus(name = "AuthRequired")]
    AuthRequired(String),
    #[zbus(name = "InvalidArgument")]
    InvalidArgument(String),
    #[zbus(name = "GuardrailBlocked")]
    GuardrailBlocked(String),
    #[zbus(name = "PlanInvalid")]
    PlanInvalid(String),
    #[zbus(name = "CommandFailed")]
    CommandFailed(String),
    #[zbus(name = "Unsupported")]
    Unsupported(String),
    #[zbus(name = "Internal")]
    Internal(String),
}

impl From<storage_core::error::StorageError> for HelperDbusError {
    fn from(err: storage_core::error::StorageError) -> Self {
        use storage_core::error::StorageError;
        match err {
            StorageError::AuthDenied(m) => Self::AuthDenied(m),
            StorageError::AuthCancelled(m) => Self::AuthCancelled(m),
            StorageError::NoPolkitAgent(m) => Self::NoPolkitAgent(m),
            StorageError::AuthRequired(m) => Self::AuthRequired(m),
            StorageError::InvalidArgument(m) => Self::InvalidArgument(m),
            StorageError::GuardrailBlocked(m) => Self::GuardrailBlocked(m),
            StorageError::PlanInvalid(m) => Self::PlanInvalid(m),
            StorageError::CommandFailed { .. } => Self::CommandFailed(err.to_string()),
            StorageError::Unsupported { .. } => Self::Unsupported(err.to_string()),
            other => Self::Internal(other.to_string()),
        }
    }
}

pub async fn authorize_sender(
    conn: &Connection,
    header: &Header<'_>,
    action_id: &str,
    interactive: bool,
) -> Result<(String, Option<u32>), HelperDbusError> {
    let sender = header
        .sender()
        .ok_or_else(|| HelperDbusError::AuthDenied("missing D-Bus sender header".to_string()))?
        .to_string();

    let caller_uid = lookup_sender_uid(conn, &sender).await;

    let authority = zbus::Proxy::new(
        conn,
        "org.freedesktop.PolicyKit1",
        "/org/freedesktop/PolicyKit1/Authority",
        "org.freedesktop.PolicyKit1.Authority",
    )
    .await
    .map_err(|e| HelperDbusError::Internal(format!("Polkit proxy error: {e}")))?;

    let mut subject_details: HashMap<&str, Value<'_>> = HashMap::new();
    subject_details.insert("name", Value::from(sender.as_str()));
    let subject: (&str, HashMap<&str, Value<'_>>) = ("system-bus-name", subject_details);

    let details: HashMap<&str, &str> = HashMap::new();
    let flags: u32 = if interactive { 0x1 } else { 0x0 };

    let res: Result<(bool, bool, HashMap<String, String>), zbus::Error> = authority
        .call(
            "CheckAuthorization",
            &(subject, action_id, details, flags, ""),
        )
        .await;

    match res {
        Ok((true, _, _)) => Ok((sender, caller_uid)),
        Ok((false, is_challenge, ret_details)) => {
            if ret_details
                .get("polkit.dismissed")
                .is_some_and(|v| v == "true")
            {
                Err(HelperDbusError::AuthCancelled(format!(
                    "Polkit authorization cancelled for action {action_id}"
                )))
            } else if !interactive && is_challenge {
                Err(HelperDbusError::AuthRequired(format!(
                    "Interactive authentication required for action {action_id} (re-run with --ask-auth)"
                )))
            } else if interactive && is_challenge {
                Err(HelperDbusError::NoPolkitAgent(format!(
                    "Polkit could not prompt for {action_id}; ensure a Polkit agent (e.g. hyprpolkitagent) is running"
                )))
            } else {
                Err(HelperDbusError::AuthDenied(format!(
                    "Polkit denied action {action_id}"
                )))
            }
        }
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("No authentication agent") || msg.contains("no authentication agent") {
                Err(HelperDbusError::NoPolkitAgent(format!(
                    "No Polkit authentication agent registered for session: {msg}"
                )))
            } else {
                Err(HelperDbusError::AuthDenied(format!(
                    "Polkit CheckAuthorization failed for {action_id}: {msg}"
                )))
            }
        }
    }
}

async fn lookup_sender_uid(conn: &Connection, sender: &str) -> Option<u32> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await.ok()?;
    let name = zbus::names::BusName::try_from(sender).ok()?;
    dbus.get_connection_unix_user(name).await.ok()
}
