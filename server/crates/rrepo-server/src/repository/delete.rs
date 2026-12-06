//! Package-version deletion across source and binary targets.

use std::collections::BTreeSet;

use r_metadata::Version;

use super::{Error, layout::Artifact, lock::WriteLock, rebuild};
use crate::storage::StorageClient;

/// Lists package/version pairs for interactive selection without acquiring a lock.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn choices(storage_client: &StorageClient) -> Result<Vec<(String, Version)>, Error> {
    let mut packages = BTreeSet::new();
    for key in storage_client.list_keys("packages/").await? {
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
pub async fn delete(
    storage_client: &StorageClient,
    packages: &[(String, Version)],
    progress: Option<&cliclack::ProgressBar>,
) -> Result<usize, Error> {
    if packages.is_empty() {
        return Ok(0);
    }
    let lock = WriteLock::acquire(storage_client).await?;
    if let Some(progress) = progress {
        progress.set_message("Finding matching archives");
    }
    // Select under the lock so concurrent publishers cannot change the matching set.
    let selected = async {
        let mut artifacts = Vec::new();
        for key in storage_client.list_keys("packages/").await? {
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
            if let Err(release_error) = lock.release(storage_client).await {
                tracing::warn!(
                    %release_error,
                    "could not release writer lock after failed archive selection; manual unlock may be required"
                );
            }
            return Err(error);
        }
    };
    if let Some(progress) = progress {
        progress.set_length(artifacts.len() as u64 + 1);
    }
    match delete_locked(storage_client, &artifacts, progress).await {
        Ok(count) => {
            if let Some(progress) = progress {
                progress.set_message("Releasing writer lock");
            }
            lock.release(storage_client).await?;
            if let Some(progress) = progress {
                progress.inc(1);
            }
            Ok(count)
        }
        Err(error) => Err(Error::Incomplete(Box::new(error))),
    }
}

async fn delete_locked(
    storage_client: &StorageClient,
    artifacts: &[Artifact],
    progress: Option<&cliclack::ProgressBar>,
) -> Result<usize, Error> {
    let mut targets = BTreeSet::new();
    for artifact in artifacts {
        if let Some(progress) = progress {
            progress.set_message(format!("Deleting {}", artifact.repository_path()));
        }
        storage_client
            .delete(&artifact.archive_key())
            .await
            .map_err(Error::Publish)?;
        if let Some(progress) = progress {
            progress.set_message(format!(
                "Deleting DESCRIPTION · {}",
                artifact.repository_path()
            ));
        }
        storage_client
            .delete(&artifact.description_key())
            .await
            .map_err(Error::Publish)?;
        targets.insert(artifact.target.clone());
        if let Some(progress) = progress {
            progress.inc(1);
        } else {
            tracing::info!(artifact = %artifact.repository_path(), "deleted package");
        }
    }
    if let Some(progress) = progress {
        progress.set_message("Rebuilding affected indexes");
    }
    rebuild::refresh(storage_client, &targets, None).await?;
    Ok(artifacts.len())
}
