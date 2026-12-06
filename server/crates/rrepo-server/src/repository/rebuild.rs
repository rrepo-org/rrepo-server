//! Index reconstruction from authoritative archive objects and saved descriptions.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

use futures_util::{StreamExt, TryStreamExt, future::join_all, stream};
use r_packages::PackageRecord;
use tokio::sync::Semaphore;

use super::{
    Error, index, invalid,
    layout::{Artifact, IndexFormat, Target},
    lock::WriteLock,
    metadata,
    progress::{ArtifactStage, Event, IndexStage, Phase, Reporter, report},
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

async fn inventory_all(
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

/// Rebuilds all indexes; full rebuilds also validate and repair descriptions.
///
/// # Errors
/// Failed writes or cancellation retain the writer lock. Active work drains on error.
pub async fn rebuild(
    storage_client: &StorageClient,
    full: bool,
    progress: Reporter<'_>,
) -> Result<usize, Error> {
    report(progress, Event::Phase(Phase::WaitingForLock));
    let lock = WriteLock::acquire(storage_client).await?;
    let result = async {
        report(progress, Event::Phase(Phase::Scanning));
        let inventory = inventory_all(storage_client).await?;
        let count = inventory.values().map(Vec::len).sum();
        report(
            progress,
            Event::Inventory {
                archives: count,
                indexes: inventory.len(),
            },
        );
        refresh_inventory(storage_client, inventory, full, progress).await?;
        Ok(count)
    }
    .await;
    match result {
        Ok(count) => {
            report(progress, Event::Phase(Phase::ReleasingLock));
            lock.release(storage_client).await?;
            report(progress, Event::Completed);
            Ok(count)
        }
        Err(error) => {
            if !matches!(&error, Error::Publish(_) | Error::Incomplete(_))
                && let Err(release_error) = lock.release(storage_client).await
            {
                tracing::warn!(%release_error, "could not release writer lock after failed rebuild; manual unlock may be required");
            }
            Err(error)
        }
    }
}

/// Refreshes affected targets under the caller's writer lock.
pub(super) async fn refresh(
    storage_client: &StorageClient,
    targets: &BTreeSet<Target>,
    progress: Reporter<'_>,
) -> Result<usize, Error> {
    let selected = stream::iter(targets.iter().map(|target| async move {
        Ok::<_, Error>((target.clone(), inventory(storage_client, target).await?))
    }))
    .buffer_unordered(storage_client.concurrency())
    .try_collect::<BTreeMap<_, _>>()
    .await?;
    let count = selected.values().map(Vec::len).sum();
    refresh_inventory(storage_client, selected, false, progress).await?;
    Ok(count)
}

async fn refresh_inventory(
    storage_client: &StorageClient,
    inventory: BTreeMap<Target, Vec<Artifact>>,
    full: bool,
    progress: Reporter<'_>,
) -> Result<(), Error> {
    // Separate from the client's I/O permits: archive jobs call storage internally.
    let permits = Semaphore::new(storage_client.concurrency());
    let failures = RefCell::new(Vec::new());
    join_all(inventory.iter().map(|(target, artifacts)| async {
        // join_all preserves inventory order and drains every admitted job.
        let records = join_all(artifacts.iter().map(|artifact| async {
            let _permit = permits.acquire().await.ok()?;
            match record(storage_client, artifact, full, progress).await {
                Ok(record) => Some(record),
                Err(error) => {
                    permits.close();
                    failures.borrow_mut().push(error);
                    None
                }
            }
        }))
        .await
        .into_iter()
        .collect::<Option<Vec<_>>>();
        if let Some(records) = records.filter(|_| !permits.is_closed())
            && let Err(error) = publish_index(storage_client, target, records, progress).await
        {
            permits.close();
            failures.borrow_mut().push(error);
        }
    }))
    .await;
    let failures = failures.into_inner();
    let publication_failed = failures
        .iter()
        .any(|error| matches!(error, Error::Publish(_)));
    match failures.into_iter().next() {
        Some(error) if publication_failed => Err(Error::Incomplete(Box::new(error))),
        Some(error) => Err(error),
        None => Ok(()),
    }
}

async fn publish_index(
    storage_client: &StorageClient,
    target: &Target,
    records: Vec<PackageRecord>,
    progress: Reporter<'_>,
) -> Result<(), Error> {
    let target_label = target.directory();
    let result = async {
        let (text, compressed) = index::render(records)?;
        let target_label = &target_label;
        stream::iter([
            (
                IndexFormat::Gzip,
                IndexStage::Gzip,
                compressed,
                "application/gzip",
            ),
            (
                IndexFormat::Plain,
                IndexStage::Plain,
                text.into_bytes(),
                "text/plain; charset=utf-8",
            ),
        ])
        .map(Ok::<_, Error>)
        .try_for_each(|(format, stage, bytes, content_type)| async move {
            report(
                progress,
                Event::Index {
                    target: target_label,
                    stage,
                },
            );
            storage_client
                .write(&target.index_key(format), bytes, content_type)
                .await
                .map_err(Error::Publish)
        })
        .await
    }
    .await;
    report(
        progress,
        Event::Index {
            target: &target_label,
            stage: if result.is_ok() {
                IndexStage::Published
            } else {
                IndexStage::Failed
            },
        },
    );
    result
}

async fn record(
    storage_client: &StorageClient,
    artifact: &Artifact,
    full: bool,
    progress: Reporter<'_>,
) -> Result<PackageRecord, Error> {
    let path = artifact.repository_path();
    // Target refresh after upload/delete need not display another artifact row.
    let artifact_progress = progress.filter(|_| full);
    let result = async {
        let key = artifact.description_key();
        let bytes = description(storage_client, artifact, full, artifact_progress).await?;
        let description = metadata::parse(&bytes, &key)?;
        let record = index::record(artifact, &description)?;
        let repaired =
            full && repair_description(storage_client, artifact, bytes, artifact_progress).await?;
        Ok::<_, Error>((record, repaired))
    }
    .await;
    report(progress, Event::RecordProcessed);
    match result {
        Ok((record, repaired)) => {
            report(
                artifact_progress,
                Event::Artifact {
                    path: &path,
                    stage: if repaired {
                        ArtifactStage::Repaired
                    } else {
                        ArtifactStage::Verified
                    },
                },
            );
            Ok(record)
        }
        Err(error) => {
            report(
                artifact_progress,
                Event::Artifact {
                    path: &path,
                    stage: ArtifactStage::Failed,
                },
            );
            Err(error)
        }
    }
}

async fn repair_description(
    storage_client: &StorageClient,
    artifact: &Artifact,
    bytes: Vec<u8>,
    progress: Reporter<'_>,
) -> Result<bool, Error> {
    let key = artifact.description_key();
    let path = artifact.repository_path();
    report(
        progress,
        Event::Artifact {
            path: &path,
            stage: ArtifactStage::CheckingDescription,
        },
    );
    let unchanged = match storage_client.read_bounded(&key, MAX_DESCRIPTION).await {
        Ok(saved) => saved == bytes,
        Err(storage::ReadError::Storage(error)) if error.is_not_found() => false,
        Err(storage::ReadError::TooLarge { .. }) => false,
        Err(error) => return Err(error.into()),
    };
    if !unchanged {
        report(
            progress,
            Event::Artifact {
                path: &path,
                stage: ArtifactStage::SavingDescription,
            },
        );
        storage_client
            .write(&key, bytes, "text/plain; charset=utf-8")
            .await
            .map_err(Error::Publish)?;
    }
    Ok(!unchanged)
}

async fn description(
    storage_client: &StorageClient,
    artifact: &Artifact,
    full: bool,
    progress: Reporter<'_>,
) -> Result<Vec<u8>, Error> {
    if full {
        let key = artifact.archive_key();
        let path = artifact.repository_path();
        report(
            progress,
            Event::Artifact {
                path: &path,
                stage: ArtifactStage::Downloading,
            },
        );
        let download = |received, total| {
            report(
                progress,
                Event::Download {
                    path: &path,
                    received,
                    total,
                },
            );
        };
        let archive = storage_client
            .read_bounded_with_progress(&key, MAX_ARCHIVE, Some(&download))
            .await?;
        report(
            progress,
            Event::Artifact {
                path: &path,
                stage: ArtifactStage::Extracting,
            },
        );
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

#[cfg(test)]
mod tests;
