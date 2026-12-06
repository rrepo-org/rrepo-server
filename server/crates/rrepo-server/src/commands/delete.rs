use std::{cell::RefCell, collections::BTreeMap, io::ErrorKind};

use rrepo_server::repository;

use super::interruptible;
use crate::{
    Error,
    cli::{DeleteArgs, interactive},
    connection::{connect, resolve},
};
use cliclack::ProgressBar;
use rrepo_server::repository::progress::{ArtifactStage, Event, IndexStage, Phase};

#[allow(
    clippy::too_many_lines,
    reason = "Keep native progress updates with the command that owns them"
)]
pub(crate) async fn run(args: DeleteArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · delete")?;
    }
    let mut progress = None;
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
            let overall = group.add(cliclack::progress_bar(1));
            overall.start("Connecting to repository");
            progress = Some((group, overall));
        }
        let artifacts = RefCell::new(BTreeMap::<String, ProgressBar>::new());
        let indexes = RefCell::new(BTreeMap::<String, ProgressBar>::new());
        let on_progress = |event: Event<'_>| {
            let Some((group, overall)) = &progress else {
                if let Event::Artifact {
                    path,
                    stage: ArtifactStage::Deleted,
                } = event
                {
                    tracing::info!(artifact = path, "deleted package");
                }
                return;
            };
            match event {
                Event::Phase(phase) => overall.set_message(match phase {
                    Phase::WaitingForLock => "Waiting for writer lock",
                    Phase::Scanning => "Scanning repository",
                    Phase::CheckingDestinations => "Checking upload destinations",
                    Phase::ReleasingLock => "Releasing writer lock",
                }),
                Event::Inventory { archives, indexes } => {
                    overall.set_length((archives + indexes + 1) as u64);
                    overall.set_message("Processing repository");
                }
                Event::Artifact { path, stage } => {
                    let label = match stage {
                        ArtifactStage::DeletingArchive => "Deleting archive",
                        ArtifactStage::DeletingDescription => "Deleting DESCRIPTION",
                        ArtifactStage::Deleted => "Deleted",
                        ArtifactStage::Failed => "Failed",
                        _ => return,
                    };
                    let mut artifacts = artifacts.borrow_mut();
                    let bar = artifacts
                        .entry(path.to_owned())
                        .or_insert_with(|| group.add(cliclack::spinner()));
                    let message = format!("{label} · {path}");
                    match stage {
                        ArtifactStage::Failed => bar.error(message),
                        ArtifactStage::Deleted => {
                            bar.stop(message);
                            overall.inc(1);
                        }
                        _ => bar.start(message),
                    }
                }
                Event::Index { target, stage } => {
                    let mut indexes = indexes.borrow_mut();
                    let bar = indexes.entry(target.to_owned()).or_insert_with(|| {
                        let bar = group.add(cliclack::progress_bar(2));
                        bar.start(format!("Indexes · {target}"));
                        bar
                    });
                    match stage {
                        IndexStage::Gzip => {
                            bar.set_message(format!("Saving PACKAGES.gz · {target}"));
                        }
                        IndexStage::Plain => {
                            bar.set_position(1);
                            bar.set_message(format!("Saving PACKAGES · {target}"));
                        }
                        IndexStage::Published => {
                            bar.set_position(2);
                            bar.stop(format!("Indexes updated · {target}"));
                            overall.inc(1);
                        }
                        IndexStage::Failed => bar.error(format!("Index update failed · {target}")),
                    }
                }
                Event::Download { .. } | Event::RecordProcessed => {}
                Event::Completed => {
                    overall.inc(1);
                    overall.stop("Finished");
                }
            }
        };
        Ok(repository::delete::delete(&storage_client, &packages, &on_progress).await?)
    })
    .await;
    if let Some((group, _)) = &progress {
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
