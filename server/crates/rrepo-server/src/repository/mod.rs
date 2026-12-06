//! Source repository reconstruction from authoritative archive objects.

mod index;
mod layout;

use azure_core::error::ErrorKind;
use azure_storage_blobs::prelude::ContainerClient;

use crate::storage;
use layout::SourceArtifact;
pub(crate) use layout::{IndexFormat, Platform, RSeries, Target};

const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

/// Repository reconstruction failure. Existing indexes are retained on validation failure.
#[derive(Debug, thiserror::Error)]
pub enum RebuildError {
    /// Storage transport or service failure.
    #[error(transparent)]
    Storage(#[from] azure_core::Error),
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

fn invalid(key: &str, reason: impl std::fmt::Display) -> RebuildError {
    RebuildError::Invalid {
        key: key.into(),
        reason: reason.to_string(),
    }
}

async fn inventory(container: &ContainerClient) -> Result<Vec<SourceArtifact>, RebuildError> {
    let mut keys = storage::list_keys(container, "packages/source/").await?;
    keys.sort_unstable();
    keys.dedup();
    keys.iter()
        .filter(|key| key.ends_with(".tar.gz"))
        .map(|key| SourceArtifact::parse(key))
        .collect()
}

fn is_missing(error: &RebuildError) -> bool {
    matches!(error, RebuildError::Storage(source) if matches!(source.kind(), ErrorKind::HttpResponse {status, ..} if *status == azure_core::StatusCode::NotFound))
}

/// Rebuilds the source index, optionally recreating descriptions from every archive.
///
/// Validates all descriptions before publishing. Orphaned sidecars are ignored.
/// Full rebuilding processes archives sequentially and only writes changed sidecars.
/// Run one rebuild at a time, with archive mutations paused during the operation.
///
/// # Errors
/// Reports missing descriptions, invalid archives/metadata, and storage failures.
pub async fn rebuild(container: &ContainerClient, full: bool) -> Result<usize, RebuildError> {
    let artifacts = inventory(container).await?;
    let mut records = Vec::new();
    let mut repairs = Vec::new();
    for artifact in &artifacts {
        let key = artifact.description_key();
        let bytes = if full {
            let archive_key = artifact.archive_key();
            let archive = storage::read_bounded(container, &archive_key, MAX_ARCHIVE).await?;
            let package = artifact.package().to_owned();
            let bytes = tokio::task::spawn_blocking(move || {
                r_archive::source_description(&archive, &package)
            })
            .await?
            .map_err(|e| invalid(&archive_key, e))?;
            let saved = storage::read_bounded(container, &key, MAX_DESCRIPTION)
                .await
                .map_err(RebuildError::from);
            match saved {
                Ok(saved) if saved == bytes => {}
                Ok(_) => repairs.push((key, bytes.clone())),
                Err(error)
                    if is_missing(&error) || matches!(error, RebuildError::Invalid { .. }) =>
                {
                    repairs.push((key, bytes.clone()));
                }
                Err(error) => return Err(error),
            }
            bytes
        } else {
            storage::read_bounded(container, &key, MAX_DESCRIPTION)
                .await
                .map_err(RebuildError::from)
                .map_err(|error| {
                    if is_missing(&error) {
                        RebuildError::MissingDescription(key)
                    } else {
                        error
                    }
                })?
        };
        records.push(index::record(artifact, &bytes)?);
    }
    let (text, compressed) = index::render(records)?;
    for (key, bytes) in repairs {
        storage::write(container, &key, bytes, "text/plain; charset=utf-8").await?;
    }
    storage::write(
        container,
        &Target::Source.index_key(IndexFormat::Gzip),
        compressed,
        "application/gzip",
    )
    .await?;
    storage::write(
        container,
        &Target::Source.index_key(IndexFormat::Plain),
        text.into_bytes(),
        "text/plain; charset=utf-8",
    )
    .await?;
    Ok(artifacts.len())
}
