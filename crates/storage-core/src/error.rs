use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::model::{BlockingProcess, SCHEMA_VERSION};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonErrorEnvelope {
    pub schema_version: u32,
    pub error: JsonErrorBody,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("failed to parse {context}: {message}")]
    Parse { context: String, message: String },

    #[error("invalid argument: {0}")]
    InvalidArgument(String),

    #[error("authorization denied: {0}")]
    AuthDenied(String),

    #[error("authorization cancelled by user: {0}")]
    AuthCancelled(String),

    #[error("no Polkit authentication agent available: {0}")]
    NoPolkitAgent(String),

    #[error("interactive authentication required: {0}")]
    AuthRequired(String),

    #[error("safety guardrail blocked operation: {0}")]
    GuardrailBlocked(String),

    #[error("invalid or expired cleanup plan: {0}")]
    PlanInvalid(String),

    #[error("target device or mount {target} is busy{}", format_blockers(.blockers))]
    DeviceBusy {
        target: String,
        blockers: Vec<BlockingProcess>,
    },

    #[error("daemon unavailable: {0}")]
    DaemonUnavailable(String),

    #[error("command `{program}` failed (exit {code:?}): {stderr}")]
    CommandFailed {
        program: String,
        code: Option<i32>,
        stderr: String,
    },

    #[error("operation `{operation}` is not supported on filesystem `{filesystem}`")]
    Unsupported {
        filesystem: String,
        operation: String,
    },
}

fn format_blockers(blockers: &[BlockingProcess]) -> String {
    if blockers.is_empty() {
        return String::new();
    }
    let summary = blockers
        .iter()
        .take(5)
        .map(|b| format!("{} (pid {}, {})", b.comm, b.pid, b.fd_target))
        .collect::<Vec<_>>()
        .join(", ");
    format!("; held by: {summary}")
}

impl StorageError {
    /// Stable CLI exit codes defined in the specification:
    /// 0: Success (not an error)
    /// 1: General runtime / I/O error
    /// 2: Invalid CLI arguments or validation failure
    /// 3: Polkit authorization denied, cancelled, or no Polkit agent available
    /// 4: Safety guardrail blocked operation (or expired/mismatched plan digest)
    /// 5: Target device is busy (mounted or held by open file descriptors)
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Io(_)
            | Self::Parse { .. }
            | Self::DaemonUnavailable(_)
            | Self::CommandFailed { .. } => 1,
            Self::InvalidArgument(_) | Self::Unsupported { .. } => 2,
            Self::AuthDenied(_)
            | Self::AuthCancelled(_)
            | Self::NoPolkitAgent(_)
            | Self::AuthRequired(_) => 3,
            Self::GuardrailBlocked(_) | Self::PlanInvalid(_) => 4,
            Self::DeviceBusy { .. } => 5,
        }
    }

    pub fn error_code(&self) -> &'static str {
        match self {
            Self::Io(_) => "IO_ERROR",
            Self::Parse { .. } => "PARSE_ERROR",
            Self::InvalidArgument(_) => "INVALID_ARGUMENT",
            Self::AuthDenied(_) => "AUTH_DENIED",
            Self::AuthCancelled(_) => "AUTH_CANCELLED",
            Self::NoPolkitAgent(_) => "NO_POLKIT_AGENT",
            Self::AuthRequired(_) => "AUTH_REQUIRED",
            Self::GuardrailBlocked(_) => "GUARDRAIL_BLOCKED",
            Self::PlanInvalid(_) => "PLAN_INVALID",
            Self::DeviceBusy { .. } => "DEVICE_BUSY",
            Self::DaemonUnavailable(_) => "DAEMON_UNAVAILABLE",
            Self::CommandFailed { .. } => "COMMAND_FAILED",
            Self::Unsupported { .. } => "UNSUPPORTED_FILESYSTEM",
        }
    }

    pub fn to_json_envelope(&self) -> JsonErrorEnvelope {
        JsonErrorEnvelope {
            schema_version: SCHEMA_VERSION,
            error: JsonErrorBody {
                code: self.error_code().to_string(),
                message: self.to_string(),
            },
        }
    }
}

pub type Result<T> = std::result::Result<T, StorageError>;
