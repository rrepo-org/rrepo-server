use std::path::PathBuf;

/// Result type used by this crate.
pub type Result<T> = std::result::Result<T, Error>;

/// Archive extraction failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A filesystem operation failed at a known path.
    #[error("I/O failure at {path}: {source}")]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// The artifact signature does not identify a supported binary archive.
    #[error("unsupported archive format (signature: {signature:02x?})")]
    UnsupportedArchiveFormat {
        /// Leading bytes of the artifact, up to six bytes.
        signature: Vec<u8>,
    },
    /// An archive failed structural, compression integrity, or resource-limit validation.
    #[error("invalid archive: {0}")]
    InvalidArchive(String),
}

pub(crate) trait IoContext<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        let path = path.into();
        self.map_err(|source| Error::Io { path, source })
    }
}
