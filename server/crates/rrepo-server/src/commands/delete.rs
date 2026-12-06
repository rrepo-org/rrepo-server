use super::interruptible;
use super::rebuild;
use crate::{
    Error,
    cli::{DeleteArgs, interactive},
    connection::{connect, resolve},
};
use cliclack::{MultiProgress, ProgressBar};
use futures_util::{StreamExt, TryStreamExt, stream};
use r_metadata::Version;
use rrepo_server::repository::Artifact;
use rrepo_server::{
    repository::{self, Error as RepositoryError, lock::WriteLock},
    storage::StorageClient,
};
use std::collections::BTreeSet;
use std::io::ErrorKind;

pub(crate) async fn run(args: DeleteArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · delete")?;
    }
    let mut progress = None;
    let mut setup = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;

        let packages = match (args.package, args.version) {
            (Some(package), Some(version)) => vec![(package, version)],
            (None, None) if interactive() => {
                let choices = repository::delete::choices(&storage_client).await?;
                if choices.is_empty() {
                    return Ok(0);
                }
                tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
                    cliclack::log::info("Type to filter · Space to select")?;
                    let mut select = choices.into_iter().fold(
                        cliclack::multiselect("Delete versions (source + binaries)")
                            .filter_mode()
                            .max_rows(10),
                        |select, (package, version)| {
                            let label = format!("{package} {version}");
                            select.item((package, version), label, "")
                        },
                    );
                    select.interact()
                })
                .await??
            }
            _ => {
                return Err(Error::InputRequired(
                    "delete requires a package name and version".into(),
                ));
            }
        };
        if interactive() {
            let group = cliclack::multi_progress("Delete");
            let spinner = group.add(cliclack::spinner());
            spinner.start("Waiting for writer lock");
            setup = Some(spinner);
            progress = Some(group);
        }
        Ok(delete(
            &storage_client,
            &packages,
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
            Err(_) => group.error("Deletion stopped"),
        }
    }
    match result {
        Ok(count) => {
            if interactive() {
                let message = match count {
                    0 => "No packages to delete.".into(),
                    _ => format!("Deleted {count} archives; indexes updated."),
                };
                cliclack::outro(message)?;
            } else {
                tracing::info!(
                    artifacts = count,
                    "delete complete; affected indexes rebuilt"
                );
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Deletion cancelled."
                } else {
                    "Deletion failed."
                });
            }
            Err(error)
        }
    }
}

async fn delete(
    storage_client: &StorageClient,
    packages: &[(String, Version)],
    progress: Option<&MultiProgress>,
    setup: Option<&ProgressBar>,
) -> Result<usize, RepositoryError> {
    if packages.is_empty() {
        return Ok(0);
    }
    if let Some(spinner) = setup {
        spinner.set_message("Waiting for writer lock");
    }
    let lock = WriteLock::acquire(storage_client).await?;
    if let Some(spinner) = setup {
        spinner.set_message("Scanning repository");
    }
    // Select under the lock so concurrent publishers cannot change the matching set.
    let artifacts = match repository::delete::select(storage_client, packages).await {
        Ok(artifacts) => artifacts,
        Err(error) => {
            if let Err(release_error) = lock.release(storage_client).await {
                tracing::warn!(%release_error, "could not release writer lock after failed archive selection; manual unlock may be required");
            }
            return Err(error);
        }
    };
    if let Some(spinner) = setup {
        spinner.clear();
    }
    let targets = artifacts
        .iter()
        .map(|artifact| artifact.target.clone())
        .collect::<BTreeSet<_>>();
    let result = async {
        stream::iter(&artifacts)
            .map(Ok::<_, RepositoryError>)
            .try_for_each(|artifact| delete_artifact(storage_client, artifact, progress))
            .await?;
        rebuild::refresh(storage_client, &targets, progress).await?;
        Ok::<_, RepositoryError>(artifacts.len())
    }
    .await;
    match result {
        Ok(count) => {
            lock.release(storage_client).await?;
            Ok(count)
        }
        Err(error) => Err(RepositoryError::Incomplete(Box::new(error))),
    }
}

async fn delete_artifact(
    storage_client: &StorageClient,
    artifact: &Artifact,
    progress: Option<&MultiProgress>,
) -> Result<(), RepositoryError> {
    let path = artifact.repository_path();
    let bar = progress.map(|group| {
        let bar = group.add(cliclack::spinner());
        bar.start(format!("Deleting archive · {path}"));
        bar
    });
    let result = async {
        storage_client
            .delete(&artifact.archive_key())
            .await
            .map_err(RepositoryError::Publish)?;
        if let Some(bar) = &bar {
            bar.set_message(format!("Deleting DESCRIPTION · {path}"));
        }
        storage_client
            .delete(&artifact.description_key())
            .await
            .map_err(RepositoryError::Publish)
    }
    .await;
    match (&bar, &result) {
        (Some(bar), Ok(())) => bar.stop(format!("Deleted · {path}")),
        (Some(bar), Err(_)) => bar.error(format!("Failed · {path}")),
        (None, Ok(())) => tracing::info!(artifact = %path, "deleted package"),
        (None, Err(_)) => {}
    }
    result
}
