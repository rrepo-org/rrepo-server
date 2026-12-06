//! Index reconstruction from authoritative archive objects and saved descriptions.

use std::collections::BTreeSet;

use super::{
    Error, index, invalid,
    layout::{Artifact, IndexFormat, Target},
    lock::WriteLock,
    metadata,
};
use crate::storage::{self, StorageClient};

pub(super) const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Repository object keys and archive extensions are case-sensitive"
)]
pub(super) fn is_archive(key: &str) -> bool {
    key.ends_with(".tar.gz") || key.ends_with(".tgz") || key.ends_with(".zip")
}

pub(super) async fn inventory(
    storage_client: &StorageClient,
    target: &Target,
) -> Result<Vec<Artifact>, Error> {
    let mut keys = storage_client
        .list_keys(&format!("packages/{}/", target.directory()))
        .await?;
    keys.sort_unstable();
    keys.dedup();
    keys.iter()
        .filter(|key| is_archive(key))
        .map(|key| Artifact::parse(key))
        .collect()
}

async fn targets(storage_client: &StorageClient) -> Result<BTreeSet<Target>, Error> {
    let mut targets = BTreeSet::from([Target::Source]);
    for key in storage_client.list_keys("packages/").await? {
        if is_archive(&key) {
            targets.insert(Artifact::parse(&key)?.target);
        }
    }
    // Include empty repositories whose last archive was removed out of band.
    for key in storage_client.list_keys("indexes/").await? {
        if let Some(directory) = key.strip_prefix("indexes/").and_then(|key| {
            key.strip_suffix("/PACKAGES")
                .or_else(|| key.strip_suffix("/PACKAGES.gz"))
        }) && let Some(target) = Target::parse_directory(directory)
        {
            targets.insert(target);
        }
    }
    Ok(targets)
}

/// Rebuilds all source and binary indexes, optionally re-extracting descriptions.
/// Each repaired description is validated and published before moving to the next archive.
///
/// # Errors
/// Reports metadata and storage failures. Failed writes or cancellation retain the writer lock.
pub async fn rebuild(storage_client: &StorageClient, full: bool) -> Result<usize, Error> {
    let lock = WriteLock::acquire(storage_client).await?;
    let result =
        async { refresh(storage_client, &targets(storage_client).await?, full).await }.await;
    if !matches!(&result, Err(Error::Publish(_))) {
        lock.release(storage_client).await?;
    }
    result
}

/// Caller already owns the repository writer lock.
pub(super) async fn refresh(
    storage_client: &StorageClient,
    targets: &BTreeSet<Target>,
    full: bool,
) -> Result<usize, Error> {
    let mut count = 0;
    for target in targets {
        let artifacts = inventory(storage_client, target).await?;
        let mut records = Vec::new();
        for artifact in &artifacts {
            let key = artifact.description_key();
            let bytes = description(storage_client, artifact, full).await?;
            let record = metadata::parse(&bytes, &key)?;
            records.push(index::record(artifact, &record)?);
            if full {
                let unchanged = match storage_client.read_bounded(&key, MAX_DESCRIPTION).await {
                    Ok(saved) => saved == bytes,
                    Err(storage::ReadError::Storage(error)) if error.is_not_found() => false,
                    Err(storage::ReadError::TooLarge { .. }) => false,
                    Err(error) => return Err(error.into()),
                };
                if !unchanged {
                    storage_client
                        .write(&key, bytes, "text/plain; charset=utf-8")
                        .await
                        .map_err(Error::Publish)?;
                }
            }
        }
        let (text, compressed) = index::render(records)?;
        storage_client
            .write(
                &target.index_key(IndexFormat::Gzip),
                compressed,
                "application/gzip",
            )
            .await
            .map_err(Error::Publish)?;
        storage_client
            .write(
                &target.index_key(IndexFormat::Plain),
                text.into_bytes(),
                "text/plain; charset=utf-8",
            )
            .await
            .map_err(Error::Publish)?;
        count += artifacts.len();
    }
    Ok(count)
}

async fn description(
    storage_client: &StorageClient,
    artifact: &Artifact,
    full: bool,
) -> Result<Vec<u8>, Error> {
    if full {
        let key = artifact.archive_key();
        let archive = storage_client.read_bounded(&key, MAX_ARCHIVE).await?;
        let package = artifact.package().to_owned();
        return tokio::task::spawn_blocking(move || {
            r_archive::package_description(&archive, &package)
        })
        .await?
        .map_err(|error| invalid(&key, error));
    }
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
