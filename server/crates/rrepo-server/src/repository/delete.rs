//! Explicit source and binary artifact deletion.

use std::collections::BTreeSet;

use super::{Error, layout::Artifact, lock::WriteLock, rebuild};
use crate::storage::Storage;

/// Lists existing archive paths for interactive selection, without acquiring a lock.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn choices(storage: &Storage) -> Result<Vec<String>, Error> {
    let mut paths = Vec::new();
    for key in storage.list_keys("packages/").await? {
        if rebuild::is_archive(&key) {
            paths.push(Artifact::parse(&key)?.repository_path());
        }
    }
    paths.sort_unstable();
    Ok(paths)
}

/// Deletes only the selected artifacts and sidecars, then refreshes their indexes.
/// Already absent archives are harmless; other targets and versions are retained.
///
/// # Errors
/// Rejects invalid paths. Publication failure retains the writer lock for recovery.
pub async fn delete(storage: &Storage, paths: &[String]) -> Result<usize, Error> {
    let artifacts: Vec<_> = paths
        .iter()
        .map(|path| Artifact::from_repository_path(path))
        .collect::<Result<_, _>>()?;
    let lock = WriteLock::acquire(storage).await?;
    let result = delete_locked(storage, &artifacts).await;
    match result {
        Ok(count) => {
            lock.release(storage).await?;
            Ok(count)
        }
        Err(error) => Err(Error::Incomplete(Box::new(error))),
    }
}

async fn delete_locked(storage: &Storage, artifacts: &[Artifact]) -> Result<usize, Error> {
    let mut targets = BTreeSet::new();
    for artifact in artifacts {
        storage
            .delete(&artifact.archive_key())
            .await
            .map_err(Error::Publish)?;
        storage
            .delete(&artifact.description_key())
            .await
            .map_err(Error::Publish)?;
        targets.insert(artifact.target.clone());
        tracing::info!(artifact = %artifact.repository_path(), "deleted package");
    }
    rebuild::refresh(storage, &targets, false).await?;
    Ok(artifacts.len())
}
