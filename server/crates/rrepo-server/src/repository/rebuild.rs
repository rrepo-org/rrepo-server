//! Repository inventory and description operations used by rebuild workflows.

use super::{
    Error, index, invalid,
    layout::{Artifact, Target},
    metadata,
};
use crate::storage::{self, StorageClient};
use r_packages::PackageRecord;
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Repository object keys and archive extensions are case-sensitive"
)]
pub(super) fn is_archive(key: &str) -> bool {
    key.ends_with(".tar.gz") || key.ends_with(".tgz") || key.ends_with(".zip")
}

/// Lists the authoritative archives in one target.
///
/// # Errors
/// Returns storage failures and invalid archive paths.
pub async fn inventory(
    storage_client: &StorageClient,
    target: &Target,
) -> Result<Vec<Artifact>, Error> {
    storage_client
        .list_keys(&format!("packages/{}/", target.directory()))
        .await?
        .into_iter()
        .collect::<BTreeSet<_>>()
        .iter()
        .filter(|key| is_archive(key))
        .map(|key| Artifact::parse(key))
        .collect()
}

/// Lists archives and existing index targets concurrently.
///
/// # Errors
/// Returns storage failures and invalid archive paths.
pub async fn inventory_all(
    storage_client: &StorageClient,
) -> Result<BTreeMap<Target, Vec<Artifact>>, Error> {
    let (packages, indexes) = tokio::try_join!(
        storage_client.list_keys("packages/"),
        storage_client.list_keys("indexes/"),
    )?;
    let targets = packages
        .into_iter()
        .collect::<BTreeSet<_>>()
        .iter()
        .filter(|key| is_archive(key))
        .map(|key| Artifact::parse(key))
        .try_fold(
            BTreeMap::from([(Target::Source, Vec::new())]),
            |mut targets, artifact| {
                let artifact = artifact?;
                targets
                    .entry(artifact.target.clone())
                    .or_default()
                    .push(artifact);
                Ok::<_, Error>(targets)
            },
        )?;
    // Existing indexes also identify targets whose last archive was removed.
    Ok(indexes
        .iter()
        .filter_map(|key| {
            let directory = key.strip_prefix("indexes/")?;
            let directory = directory
                .strip_suffix("/PACKAGES")
                .or_else(|| directory.strip_suffix("/PACKAGES.gz"))?;
            Target::parse_directory(directory)
        })
        .fold(targets, |mut targets, target| {
            targets.entry(target).or_default();
            targets
        }))
}

/// Reads a saved DESCRIPTION for ordinary index rebuilding.
///
/// # Errors
/// Reports a missing sidecar with the full-rebuild recovery instruction.
pub async fn read_description(
    storage_client: &StorageClient,
    artifact: &Artifact,
) -> Result<Vec<u8>, Error> {
    let key = artifact.description_key();
    storage_client
        .read_bounded(&key, MAX_DESCRIPTION)
        .await
        .map_err(|error| match error {
            storage::ReadError::Storage(error) if error.is_not_found() => {
                Error::MissingDescription(key)
            }
            error => error.into(),
        })
}

/// Validates a description against its archive and creates an index record.
///
/// # Errors
/// Returns invalid DESCRIPTION or archive metadata errors.
pub fn record(artifact: &Artifact, bytes: &[u8]) -> Result<PackageRecord, Error> {
    let description = metadata::parse(bytes, &artifact.description_key())?;
    index::record(artifact, &description)
}

/// Extracts DESCRIPTION without blocking the async executor.
///
/// # Errors
/// Returns archive errors or a failed extraction task.
pub async fn extract_description(artifact: &Artifact, archive: Vec<u8>) -> Result<Vec<u8>, Error> {
    let key = artifact.archive_key();
    let package = artifact.package().to_owned();
    tokio::task::spawn_blocking(move || r_archive::package_description(&archive, &package))
        .await?
        .map_err(|error| invalid(&key, error))
}

/// Checks whether a sidecar needs replacement, treating missing or oversized data as stale.
///
/// # Errors
/// Returns storage read failures.
pub async fn description_changed(
    storage_client: &StorageClient,
    artifact: &Artifact,
    bytes: &[u8],
) -> Result<bool, Error> {
    match storage_client
        .read_bounded(&artifact.description_key(), MAX_DESCRIPTION)
        .await
    {
        Ok(saved) => Ok(saved != bytes),
        Err(storage::ReadError::Storage(error)) if error.is_not_found() => Ok(true),
        Err(storage::ReadError::TooLarge { .. }) => Ok(true),
        Err(error) => Err(error.into()),
    }
}
