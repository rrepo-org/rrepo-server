use super::interruptible;
use crate::{
    Error,
    cli::{RebuildArgs, interactive},
    connection::{connect, resolve},
};
use cliclack::{MultiProgress, ProgressBar};
use futures_util::{StreamExt, TryStreamExt, future::join_all, stream};
use r_packages::PackageRecord;
use rrepo_server::repository::{
    Artifact, IndexFormat, Target, index,
    rebuild::{self, MAX_ARCHIVE},
};
use rrepo_server::{
    repository::{Error as RepositoryError, lock::WriteLock},
    storage::StorageClient,
};
use std::io::ErrorKind;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
use tokio::sync::Semaphore;

pub(crate) async fn run(args: RebuildArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · rebuild")?;
    }
    let mut progress = None;
    let mut setup = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        if interactive() {
            let group =
                cliclack::multi_progress(if args.full { "Full rebuild" } else { "Rebuild" });
            let spinner = group.add(cliclack::spinner());
            spinner.start("Connecting to repository");
            setup = Some(spinner);
            progress = Some(group);
        }
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;
        Ok(rebuild(
            &storage_client,
            args.full,
            progress.as_ref(),
            setup.as_ref(),
        )
        .await?)
    })
    .await;
    if let Some(spinner) = &setup {
        spinner.clear();
    }
    if let Some(group) = &progress {
        match &result {
            Ok(_) => group.stop(),
            Err(Error::Cancelled) => group.cancel(),
            Err(_) => group.error("Rebuild stopped"),
        }
    }
    match result {
        Ok(count) => {
            if interactive() {
                cliclack::outro(format!("Indexes rebuilt for {count} archives."))?;
            } else {
                tracing::info!(packages = count, "rebuilt repository indexes");
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Rebuild cancelled."
                } else {
                    "Rebuild failed."
                });
            }
            Err(error)
        }
    }
}

async fn rebuild(
    storage_client: &StorageClient,
    full: bool,
    progress: Option<&MultiProgress>,
    setup: Option<&ProgressBar>,
) -> Result<usize, RepositoryError> {
    if let Some(spinner) = setup {
        spinner.set_message("Waiting for writer lock");
    }
    let lock = WriteLock::acquire(storage_client).await?;
    let result = async {
        if let Some(spinner) = setup {
            spinner.set_message("Scanning repository");
        }
        let inventory = rebuild::inventory_all(storage_client).await?;
        let count = inventory.values().map(Vec::len).sum();
        if let Some(spinner) = setup {
            spinner.clear();
        }
        refresh_inventory(storage_client, inventory, full, progress).await?;
        Ok(count)
    }
    .await;
    match result {
        Ok(count) => {
            lock.release(storage_client).await?;
            Ok(count)
        }
        Err(error) => {
            if !matches!(
                &error,
                RepositoryError::Publish(_) | RepositoryError::Incomplete(_)
            ) && let Err(release_error) = lock.release(storage_client).await
            {
                tracing::warn!(%release_error, "could not release writer lock after failed rebuild; manual unlock may be required");
            }
            Err(error)
        }
    }
}

/// Refreshes affected targets under the calling command's writer lock.
pub(super) async fn refresh(
    storage_client: &StorageClient,
    targets: &BTreeSet<Target>,
    progress: Option<&MultiProgress>,
) -> Result<usize, RepositoryError> {
    let selected = stream::iter(targets.iter().map(|target| async move {
        Ok::<_, RepositoryError>((
            target.clone(),
            rebuild::inventory(storage_client, target).await?,
        ))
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
    progress: Option<&MultiProgress>,
) -> Result<(), RepositoryError> {
    // Separate from the client's I/O permits: archive jobs call storage internally.
    let permits = Semaphore::new(storage_client.concurrency());
    let failures = RefCell::new(Vec::new());
    join_all(inventory.iter().map(|(target, artifacts)| async {
        let target_bar = progress.filter(|_| !full).map(|group| {
            let bar = group.add(cliclack::progress_bar(artifacts.len() as u64 + 2));
            bar.start(format!("Reading descriptions · {}", target.directory()));
            bar
        });
        // join_all preserves inventory order and drains every admitted job.
        let records = join_all(artifacts.iter().map(|artifact| async {
            let _permit = permits.acquire().await.ok()?;
            let result = record(storage_client, artifact, full, progress).await;
            if let Some(bar) = &target_bar {
                bar.inc(1);
            }
            match result {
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
        if let Some(records) = records.filter(|_| !permits.is_closed()) {
            let bar = target_bar.or_else(|| {
                progress.map(|group| {
                    let bar = group.add(cliclack::progress_bar(2));
                    bar.start(format!("Indexes · {}", target.directory()));
                    bar
                })
            });
            if let Err(error) = publish_index(storage_client, target, records, bar.as_ref()).await {
                permits.close();
                failures.borrow_mut().push(error);
            }
        } else if let Some(bar) = target_bar {
            bar.error(format!("Index rebuild stopped · {}", target.directory()));
        }
    }))
    .await;
    let failures = failures.into_inner();
    let publication_failed = failures
        .iter()
        .any(|error| matches!(error, RepositoryError::Publish(_)));
    match failures.into_iter().next() {
        Some(error) if publication_failed => Err(RepositoryError::Incomplete(Box::new(error))),
        Some(error) => Err(error),
        None => Ok(()),
    }
}

async fn publish_index(
    storage_client: &StorageClient,
    target: &Target,
    records: Vec<PackageRecord>,
    bar: Option<&ProgressBar>,
) -> Result<(), RepositoryError> {
    let target_label = target.directory();
    let result = async {
        let (text, compressed) = index::render(records)?;
        let target_label = &target_label;
        stream::iter([
            (
                IndexFormat::Gzip,
                "PACKAGES.gz",
                compressed,
                "application/gzip",
            ),
            (
                IndexFormat::Plain,
                "PACKAGES",
                text.into_bytes(),
                "text/plain; charset=utf-8",
            ),
        ])
        .map(Ok::<_, RepositoryError>)
        .try_for_each(|(format, filename, bytes, content_type)| async move {
            if let Some(bar) = bar {
                bar.set_message(format!("Saving {filename} · {target_label}"));
            }
            storage_client
                .write(&target.index_key(format), bytes, content_type)
                .await
                .map_err(RepositoryError::Publish)?;
            if let Some(bar) = bar {
                bar.inc(1);
            }
            Ok(())
        })
        .await
    }
    .await;
    if let Some(bar) = bar {
        match &result {
            Ok(()) => bar.stop(format!("Indexes updated · {target_label}")),
            Err(_) => bar.error(format!("Index update failed · {target_label}")),
        }
    }
    result
}

async fn record(
    storage_client: &StorageClient,
    artifact: &Artifact,
    full: bool,
    progress: Option<&MultiProgress>,
) -> Result<PackageRecord, RepositoryError> {
    if !full {
        let bytes = rebuild::read_description(storage_client, artifact).await?;
        return rebuild::record(artifact, &bytes);
    }
    let path = artifact.repository_path();
    let bar = progress.map(|group| {
        let bar = group.add(cliclack::progress_bar(0).with_download_template());
        bar.start(format!("Downloading · {path}"));
        bar
    });
    let result = async {
        let download = |received, total| {
            if let Some(bar) = &bar {
                bar.set_length(total);
                bar.set_position(received);
            }
        };
        let archive = storage_client
            .read_bounded_with_progress(&artifact.archive_key(), MAX_ARCHIVE, Some(&download))
            .await?;
        if let Some(bar) = &bar {
            bar.clone()
                .with_spinner_template()
                .start(format!("Extracting DESCRIPTION · {path}"));
        }
        let bytes = rebuild::extract_description(artifact, archive).await?;
        let record = rebuild::record(artifact, &bytes)?;
        if let Some(bar) = &bar {
            bar.set_message(format!("Checking DESCRIPTION · {path}"));
        }
        let repaired = rebuild::description_changed(storage_client, artifact, &bytes).await?;
        if repaired {
            if let Some(bar) = &bar {
                bar.set_message(format!("Saving DESCRIPTION · {path}"));
            }
            storage_client
                .write(
                    &artifact.description_key(),
                    bytes,
                    "text/plain; charset=utf-8",
                )
                .await
                .map_err(RepositoryError::Publish)?;
        }
        Ok::<_, RepositoryError>((record, repaired))
    }
    .await;
    if let Some(bar) = bar {
        match &result {
            Ok((_, true)) => bar.stop(format!("Updated DESCRIPTION · {path}")),
            Ok((_, false)) => bar.stop(format!("Verified · {path}")),
            Err(_) => bar.error(format!("Failed · {path}")),
        }
    }
    result.map(|(record, _)| record)
}
