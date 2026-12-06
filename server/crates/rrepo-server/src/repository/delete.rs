//! Package-version deletion across source and binary targets.

use std::collections::BTreeSet;

use r_metadata::Version;

use super::{Error, layout::Artifact, lock::WriteLock, rebuild};
use crate::storage::Storage;

/// Lists package/version pairs for interactive selection without acquiring a lock.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn choices(storage: &Storage) -> Result<Vec<(String, Version)>, Error> {
    let mut packages = BTreeSet::new();
    for key in storage.list_keys("packages/").await? {
        if rebuild::is_archive(&key) {
            let artifact = Artifact::parse(&key)?;
            packages.insert((artifact.package().to_owned(), artifact.version().clone()));
        }
    }
    Ok(packages.into_iter().collect())
}

/// Deletes selected package versions' sources and all binary builds under one writer lock.
/// Refreshes each affected target's indexes once.
/// Other packages and versions are retained. An absent version is a successful no-op.
///
/// # Errors
/// Publication failure retains the writer lock for recovery.
pub async fn delete(storage: &Storage, packages: &[(String, Version)]) -> Result<usize, Error> {
    if packages.is_empty() {
        return Ok(0);
    }
    let lock = WriteLock::acquire(storage).await?;
    // Select under the lock so concurrent publishers cannot change the matching set.
    let selected = async {
        let mut artifacts = Vec::new();
        for key in storage.list_keys("packages/").await? {
            if rebuild::is_archive(&key) {
                let artifact = Artifact::parse(&key)?;
                if packages.iter().any(|(package, version)| {
                    artifact.package() == package && artifact.version() == version
                }) {
                    artifacts.push(artifact);
                }
            }
        }
        Ok::<_, Error>(artifacts)
    }
    .await;
    let artifacts = match selected {
        Ok(artifacts) => artifacts,
        Err(error) => {
            lock.release(storage).await?;
            return Err(error);
        }
    };
    match delete_locked(storage, &artifacts).await {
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
