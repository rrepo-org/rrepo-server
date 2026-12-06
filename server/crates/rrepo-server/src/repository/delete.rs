//! Package-version deletion across source and binary targets.

use std::collections::BTreeSet;

use futures_util::{StreamExt, TryStreamExt, stream};
use r_metadata::Version;

use super::{
    Error,
    layout::Artifact,
    lock::WriteLock,
    progress::{ArtifactStage, Event, Phase, Reporter, report},
    rebuild,
};
use crate::storage::StorageClient;

/// Lists package/version pairs for interactive selection without acquiring a lock.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn choices(storage_client: &StorageClient) -> Result<Vec<(String, Version)>, Error> {
    storage_client
        .list_keys("packages/")
        .await?
        .iter()
        .filter(|key| rebuild::is_archive(key))
        .map(|key| {
            Artifact::parse(key)
                .map(|artifact| (artifact.package().to_owned(), artifact.version().clone()))
        })
        .collect::<Result<BTreeSet<_>, _>>()
        .map(|packages| packages.into_iter().collect())
}

/// Deletes selected versions across all targets, refreshing affected indexes once.
///
/// # Errors
/// Publication failure retains the writer lock for recovery.
pub async fn delete(
    storage_client: &StorageClient,
    packages: &[(String, Version)],
    progress: Reporter<'_>,
) -> Result<usize, Error> {
    if packages.is_empty() {
        return Ok(0);
    }
    report(progress, Event::Phase(Phase::WaitingForLock));
    let lock = WriteLock::acquire(storage_client).await?;
    report(progress, Event::Phase(Phase::Scanning));
    // Select under the lock so concurrent publishers cannot change the matching set.
    let selected = async {
        storage_client
            .list_keys("packages/")
            .await?
            .iter()
            .filter(|key| rebuild::is_archive(key))
            .map(|key| Artifact::parse(key))
            .filter_map(|artifact| match artifact {
                Ok(artifact) => packages
                    .iter()
                    .any(|(package, version)| {
                        artifact.package() == package && artifact.version() == version
                    })
                    .then_some(Ok(artifact)),
                Err(error) => Some(Err(error)),
            })
            .collect::<Result<Vec<_>, Error>>()
    }
    .await;
    let artifacts = match selected {
        Ok(artifacts) => artifacts,
        Err(error) => {
            if let Err(release_error) = lock.release(storage_client).await {
                tracing::warn!(%release_error, "could not release writer lock after failed archive selection; manual unlock may be required");
            }
            return Err(error);
        }
    };
    let targets = artifacts
        .iter()
        .map(|artifact| artifact.target.clone())
        .collect::<BTreeSet<_>>();
    report(
        progress,
        Event::Inventory {
            archives: artifacts.len(),
            indexes: targets.len(),
        },
    );
    let result = async {
        stream::iter(&artifacts)
            .map(Ok::<_, Error>)
            .try_for_each(|artifact| delete_artifact(storage_client, artifact, progress))
            .await?;
        rebuild::refresh(storage_client, &targets, progress).await?;
        Ok::<_, Error>(artifacts.len())
    }
    .await;
    match result {
        Ok(count) => {
            report(progress, Event::Phase(Phase::ReleasingLock));
            lock.release(storage_client).await?;
            report(progress, Event::Completed);
            Ok(count)
        }
        Err(error) => Err(Error::Incomplete(Box::new(error))),
    }
}

async fn delete_artifact(
    storage_client: &StorageClient,
    artifact: &Artifact,
    progress: Reporter<'_>,
) -> Result<(), Error> {
    let path = artifact.repository_path();
    let result = async {
        report(
            progress,
            Event::Artifact {
                path: &path,
                stage: ArtifactStage::DeletingArchive,
            },
        );
        storage_client
            .delete(&artifact.archive_key())
            .await
            .map_err(Error::Publish)?;
        report(
            progress,
            Event::Artifact {
                path: &path,
                stage: ArtifactStage::DeletingDescription,
            },
        );
        storage_client
            .delete(&artifact.description_key())
            .await
            .map_err(Error::Publish)
    }
    .await;
    report(
        progress,
        Event::Artifact {
            path: &path,
            stage: if result.is_ok() {
                ArtifactStage::Deleted
            } else {
                ArtifactStage::Failed
            },
        },
    );
    if progress.is_none() && result.is_ok() {
        tracing::info!(artifact = %path, "deleted package");
    }
    result
}
