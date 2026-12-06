use crate::{connection::ConfigError, storage};

#[derive(Debug, thiserror::Error, miette::Diagnostic)]
pub(crate) enum Error {
    #[error("{0}")]
    #[diagnostic(help(
        "Pass the required command arguments, or use an interactive terminal. With Docker, use -it and mount the package directory."
    ))]
    InputRequired(String),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error(transparent)]
    Read(#[from] storage::ReadError),
    #[error("operation cancelled; inspect the writer lock before restarting")]
    Cancelled,
    #[error(transparent)]
    #[diagnostic(transparent)]
    Repository(#[from] rrepo_server::repository::Error),
    #[error(transparent)]
    #[diagnostic(transparent)]
    Configuration(#[from] ConfigError),
    #[error("cannot access configured bucket: {0}")]
    Storage(#[from] storage::Error),
    #[error("I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("connection history: {0}")]
    History(String),
}
