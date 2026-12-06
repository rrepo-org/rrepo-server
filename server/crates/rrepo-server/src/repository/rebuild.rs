//! Index reconstruction from authoritative archive objects and saved descriptions.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cliclack::{MultiProgress, ProgressBar};
use futures_util::{StreamExt, stream::FuturesUnordered};
use r_packages::PackageRecord;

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

async fn inventory_all(
    storage_client: &StorageClient,
) -> Result<BTreeMap<Target, Vec<Artifact>>, Error> {
    let mut targets = BTreeMap::from([(Target::Source, Vec::new())]);
    let mut keys = storage_client.list_keys("packages/").await?;
    keys.sort_unstable();
    keys.dedup();
    for key in keys {
        if is_archive(&key) {
            let artifact = Artifact::parse(&key)?;
            targets
                .entry(artifact.target.clone())
                .or_default()
                .push(artifact);
        }
    }
    // Refresh empty targets whose last archive was removed out of band.
    for key in storage_client.list_keys("indexes/").await? {
        if let Some(directory) = key.strip_prefix("indexes/").and_then(|key| {
            key.strip_suffix("/PACKAGES")
                .or_else(|| key.strip_suffix("/PACKAGES.gz"))
        }) && let Some(target) = Target::parse_directory(directory)
        {
            targets.entry(target).or_default();
        }
    }
    Ok(targets)
}

/// Rebuilds all indexes with bounded concurrent archive processing.
/// Full rebuilds validate and publish each description within its archive job.
///
/// # Errors
/// Reports metadata and storage failures. Failed writes or cancellation retain the writer lock.
pub async fn rebuild(
    storage_client: &StorageClient,
    full: bool,
    progress: Option<&MultiProgress>,
) -> Result<usize, Error> {
    let overall = progress.map(|group| {
        let bar = group.add(cliclack::progress_bar(1));
        bar.start("Waiting for writer lock");
        bar
    });
    let lock = WriteLock::acquire(storage_client).await?;
    let result = async {
        if let Some(bar) = &overall {
            bar.set_message("Scanning repository");
        }
        let inventory = inventory_all(storage_client).await?;
        let count = inventory.values().map(Vec::len).sum::<usize>();
        if let Some(bar) = &overall {
            bar.set_length((count + inventory.len() * 2 + 1) as u64);
            bar.set_message("Rebuilding indexes");
        }
        refresh_inventory(storage_client, inventory, full, progress, overall.as_ref()).await?;
        Ok(count)
    }
    .await;
    match result {
        Ok(count) => {
            if let Some(bar) = &overall {
                bar.set_message("Releasing writer lock");
            }
            lock.release(storage_client).await?;
            if let Some(bar) = &overall {
                bar.inc(1);
                bar.stop("Rebuild finished");
            }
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

/// Refreshes only affected targets. Caller already owns the writer lock.
pub(super) async fn refresh(
    storage_client: &StorageClient,
    targets: &BTreeSet<Target>,
    progress: Option<&MultiProgress>,
) -> Result<usize, Error> {
    let mut selected = BTreeMap::new();
    for target in targets {
        selected.insert(target.clone(), inventory(storage_client, target).await?);
    }
    let count = selected.values().map(Vec::len).sum();
    refresh_inventory(storage_client, selected, false, progress, None).await?;
    Ok(count)
}

enum Job {
    Archive {
        artifact: Artifact,
        position: usize,
    },
    Index {
        target: Target,
        records: Vec<PackageRecord>,
    },
}

struct TargetRecords {
    expected: usize,
    records: BTreeMap<usize, PackageRecord>,
}

async fn refresh_inventory(
    storage_client: &StorageClient,
    inventory: BTreeMap<Target, Vec<Artifact>>,
    full: bool,
    progress: Option<&MultiProgress>,
    overall: Option<&ProgressBar>,
) -> Result<(), Error> {
    let mut pending = VecDeque::new();
    let mut targets = BTreeMap::new();
    for (target, artifacts) in inventory {
        if artifacts.is_empty() {
            pending.push_back(Job::Index {
                target,
                records: Vec::new(),
            });
        } else {
            targets.insert(
                target,
                TargetRecords {
                    expected: artifacts.len(),
                    records: BTreeMap::new(),
                },
            );
            pending.extend(
                artifacts
                    .into_iter()
                    .enumerate()
                    .map(|(position, artifact)| Job::Archive { artifact, position }),
            );
        }
    }
    let mut jobs = FuturesUnordered::new();
    for _ in 0..storage_client.concurrency() {
        if let Some(job) = pending.pop_front() {
            jobs.push(run_job(storage_client, job, full, progress, overall));
        }
    }
    let mut failure = None;
    let mut publication_failed = false;
    while let Some(result) = jobs.next().await {
        match result {
            Ok(Some((target, position, record))) if failure.is_none() => {
                let state = targets
                    .get_mut(&target)
                    .expect("archive target is inventoried");
                state.records.insert(position, record);
                if state.records.len() == state.expected {
                    let state = targets.remove(&target).expect("completed target exists");
                    // Publish ready targets without waiting for unrelated archives.
                    // Inventory order makes output independent of completion order.
                    pending.push_front(Job::Index {
                        target,
                        records: state.records.into_values().collect(),
                    });
                }
            }
            Ok(_) => {}
            Err(error) => {
                publication_failed |= matches!(&error, Error::Publish(_));
                failure.get_or_insert(error);
            }
        }
        // Index writes use the same job budget. After a failure, drain active
        // archive and index jobs without starting any remaining work.
        if failure.is_none()
            && let Some(job) = pending.pop_front()
        {
            jobs.push(run_job(storage_client, job, full, progress, overall));
        }
    }
    match failure {
        Some(error) if publication_failed => Err(Error::Incomplete(Box::new(error))),
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Archive jobs produce a record; index jobs only publish their completed target.
async fn run_job(
    storage_client: &StorageClient,
    job: Job,
    full: bool,
    progress: Option<&MultiProgress>,
    overall: Option<&ProgressBar>,
) -> Result<Option<(Target, usize, PackageRecord)>, Error> {
    match job {
        Job::Archive { artifact, position } => {
            let result = record(storage_client, &artifact, full, progress).await;
            if let Some(bar) = overall {
                bar.inc(1);
            }
            result.map(|record| Some((artifact.target, position, record)))
        }
        Job::Index { target, records } => {
            publish_index(storage_client, &target, records, progress, overall).await?;
            Ok(None)
        }
    }
}

async fn publish_index(
    storage_client: &StorageClient,
    target: &Target,
    records: Vec<PackageRecord>,
    progress: Option<&MultiProgress>,
    overall: Option<&ProgressBar>,
) -> Result<(), Error> {
    let (text, compressed) = index::render(records)?;
    let publication = progress.map(|group| {
        let bar = group.add(cliclack::progress_bar(2));
        bar.start(format!("Indexes · {}", target.directory()));
        bar
    });
    for (format, bytes, content_type) in [
        (IndexFormat::Gzip, compressed, "application/gzip"),
        (
            IndexFormat::Plain,
            text.into_bytes(),
            "text/plain; charset=utf-8",
        ),
    ] {
        if let Some(bar) = &publication {
            bar.set_message(format!("Saving · {}", target.index_key(format)));
        }
        storage_client
            .write(&target.index_key(format), bytes, content_type)
            .await
            .map_err(Error::Publish)?;
        if let Some(bar) = &publication {
            bar.inc(1);
        }
        if let Some(bar) = overall {
            bar.inc(1);
        }
    }
    if let Some(bar) = publication {
        bar.stop(format!("Indexes updated · {}", target.directory()));
    }
    Ok(())
}

async fn record(
    storage_client: &StorageClient,
    artifact: &Artifact,
    full: bool,
    progress: Option<&MultiProgress>,
) -> Result<PackageRecord, Error> {
    let progress = progress
        .filter(|_| full)
        .map(|group| group.add(cliclack::progress_bar(0).with_download_template()));
    let result = async {
        let key = artifact.description_key();
        let bytes = description(storage_client, artifact, full, progress.as_ref()).await?;
        let description = metadata::parse(&bytes, &key)?;
        let record = index::record(artifact, &description)?;
        let repaired =
            full && repair_description(storage_client, artifact, bytes, progress.as_ref()).await?;
        Ok::<_, Error>((record, repaired))
    }
    .await;
    match result {
        Ok((record, repaired)) => {
            if let Some(bar) = progress {
                let status = if repaired {
                    "Updated DESCRIPTION"
                } else {
                    "Verified"
                };
                bar.stop(format!("{status} · {}", artifact.repository_path()));
            }
            Ok(record)
        }
        Err(error) => {
            if let Some(bar) = progress {
                bar.error(format!("Failed · {}", artifact.repository_path()));
            }
            Err(error)
        }
    }
}

async fn repair_description(
    storage_client: &StorageClient,
    artifact: &Artifact,
    bytes: Vec<u8>,
    progress: Option<&ProgressBar>,
) -> Result<bool, Error> {
    let key = artifact.description_key();
    if let Some(bar) = progress {
        bar.set_message(format!(
            "Checking DESCRIPTION · {}",
            artifact.repository_path()
        ));
    }
    let unchanged = match storage_client.read_bounded(&key, MAX_DESCRIPTION).await {
        Ok(saved) => saved == bytes,
        Err(storage::ReadError::Storage(error)) if error.is_not_found() => false,
        Err(storage::ReadError::TooLarge { .. }) => false,
        Err(error) => return Err(error.into()),
    };
    if !unchanged {
        if let Some(bar) = progress {
            bar.set_message(format!(
                "Saving DESCRIPTION · {}",
                artifact.repository_path()
            ));
        }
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
    progress: Option<&ProgressBar>,
) -> Result<Vec<u8>, Error> {
    if full {
        let key = artifact.archive_key();
        if let Some(bar) = progress {
            bar.start(format!("Downloading · {}", artifact.repository_path()));
        }
        let archive = storage_client
            .read_bounded_with_progress(&key, MAX_ARCHIVE, progress)
            .await?;
        if let Some(bar) = progress {
            bar.clone().with_spinner_template().start(format!(
                "Extracting DESCRIPTION · {}",
                artifact.repository_path()
            ));
        }
        let package = artifact.package().to_owned();
        let description =
            tokio::task::spawn_blocking(move || r_archive::package_description(&archive, &package))
                .await?
                .map_err(|error| invalid(&key, error))?;
        return Ok(description);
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
