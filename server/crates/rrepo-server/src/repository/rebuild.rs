//! Source repository reconstruction from authoritative archive objects.

use crate::storage::Storage;

use super::{
    index,
    layout::{IndexFormat, SourceArtifact, Target},
    lock::WriteLock,
};
use crate::storage;

const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

/// Repository reconstruction failure. Existing indexes are retained on validation failure.
#[derive(Debug, thiserror::Error)]
pub enum RebuildError {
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
    /// Compression failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Archive processing task failed.
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

impl From<storage::ReadError> for RebuildError {
    fn from(error: storage::ReadError) -> Self {
        match error {
            storage::ReadError::Storage(source) => Self::Storage(source),
            storage::ReadError::TooLarge { key } => invalid(&key, "object size limit exceeded"),
        }
    }
}

pub(super) fn invalid(key: &str, reason: impl std::fmt::Display) -> RebuildError {
    RebuildError::Invalid {
        key: key.into(),
        reason: reason.to_string(),
    }
}

async fn inventory(container: &Storage) -> Result<Vec<SourceArtifact>, RebuildError> {
    let mut keys = container.list_keys("packages/source/").await?;
    keys.sort_unstable();
    keys.dedup();
    keys.iter()
        .filter(|key| key.ends_with(".tar.gz"))
        .map(|key| SourceArtifact::parse(key))
        .collect()
}

fn is_missing(error: &RebuildError) -> bool {
    matches!(error, RebuildError::Storage(source) if source.is_not_found())
}

/// Rebuilds the source index, optionally recreating descriptions from every archive.
///
/// Acquires the writer lock before scanning. Reads do not acquire locks.
/// Full rebuilding validates and publishes each changed description individually.
/// Indexes are written after all descriptions validate. Orphaned sidecars are ignored.
/// Cancellation or publication failure retains the lock for manual recovery.
///
/// # Errors
/// Reports missing descriptions, invalid archives/metadata, and storage failures.
pub async fn rebuild(container: &Storage, full: bool) -> Result<usize, RebuildError> {
    let lock = WriteLock::acquire(container).await?;
    let result = rebuild_locked(container, full).await;
    if !matches!(&result, Err(RebuildError::Publish(_))) {
        lock.release(container).await?;
    }
    result
}

async fn rebuild_locked(container: &Storage, full: bool) -> Result<usize, RebuildError> {
    let artifacts = inventory(container).await?;
    let mut records = Vec::new();
    for artifact in &artifacts {
        let key = artifact.description_key();
        let mut changed = false;
        let bytes = if full {
            let archive_key = artifact.archive_key();
            let archive = container.read_bounded(&archive_key, MAX_ARCHIVE).await?;
            let package = artifact.package().to_owned();
            let bytes = tokio::task::spawn_blocking(move || {
                r_archive::source_description(&archive, &package)
            })
            .await?
            .map_err(|e| invalid(&archive_key, e))?;
            let saved = container
                .read_bounded(&key, MAX_DESCRIPTION)
                .await
                .map_err(RebuildError::from);
            match saved {
                Ok(saved) if saved == bytes => {}
                Ok(_) => changed = true,
                Err(error)
                    if is_missing(&error) || matches!(error, RebuildError::Invalid { .. }) =>
                {
                    changed = true;
                }
                Err(error) => return Err(error),
            }
            bytes
        } else {
            container
                .read_bounded(&key, MAX_DESCRIPTION)
                .await
                .map_err(RebuildError::from)
                .map_err(|error| {
                    if is_missing(&error) {
                        RebuildError::MissingDescription(key.clone())
                    } else {
                        error
                    }
                })?
        };
        records.push(index::record(artifact, &bytes)?);
        if changed {
            container
                .write(&key, bytes, "text/plain; charset=utf-8")
                .await
                .map_err(RebuildError::Publish)?;
        }
    }
    let (text, compressed) = index::render(records)?;
    container
        .write(
            &Target::Source.index_key(IndexFormat::Gzip),
            compressed,
            "application/gzip",
        )
        .await
        .map_err(RebuildError::Publish)?;
    container
        .write(
            &Target::Source.index_key(IndexFormat::Plain),
            text.into_bytes(),
            "text/plain; charset=utf-8",
        )
        .await
        .map_err(RebuildError::Publish)?;
    Ok(artifacts.len())
}
