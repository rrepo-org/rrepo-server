use crate::storage;

/// Repository operation failure.
#[derive(Debug, thiserror::Error, miette::Diagnostic)]
pub enum Error {
    /// A mutation stopped after beginning publication.
    #[error("operation incomplete; writer lock retained: {0}")]
    #[diagnostic(help(
        "After stopping the writer, run unlock, then rebuild --full to recover indexes. Some artifacts may already have changed."
    ))]
    Incomplete(#[source] Box<Self>),
    /// Existing artifacts require explicit replacement.
    #[error("{0} already exists")]
    #[diagnostic(help("Pass --force to replace this artifact."))]
    Exists(String),
    /// Archive metadata and requested values do not determine the target.
    #[error("{path}: missing {field}")]
    #[diagnostic(help("Supply --{field}, or run interactively to select it."))]
    MissingTargetField { path: String, field: &'static str },
    /// Storage transport or service failure.
    #[error(transparent)]
    Storage(#[from] storage::Error),
    /// A publication request failed; its outcome may be uncertain.
    #[error("publication failed; writer lock retained for manual recovery: {0}")]
    Publish(#[source] storage::Error),
    /// A required sidecar is absent.
    #[error("{0} is missing; run rebuild --full")]
    MissingDescription(String),
    /// An artifact or description is inconsistent or invalid.
    #[error("{key}: {reason}")]
    Invalid { key: String, reason: String },
    /// Filesystem or compression failure.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Archive processing task failed.
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

impl From<storage::ReadError> for Error {
    fn from(error: storage::ReadError) -> Self {
        match error {
            storage::ReadError::Storage(source) => Self::Storage(source),
            storage::ReadError::TooLarge { key } => invalid(&key, "object size limit exceeded"),
        }
    }
}

pub(super) fn invalid(key: &str, reason: impl std::fmt::Display) -> Error {
    Error::Invalid {
        key: key.into(),
        reason: reason.to_string(),
    }
}
