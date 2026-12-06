use std::{cell::RefCell, collections::BTreeMap, io::ErrorKind};

use rrepo_server::repository::rebuild;

use super::interruptible;
use crate::{
    Error,
    cli::{RebuildArgs, interactive},
    connection::{connect, resolve},
};
use cliclack::ProgressBar;
use rrepo_server::repository::progress::{ArtifactStage, Event, IndexStage, Phase};

#[allow(
    clippy::too_many_lines,
    reason = "Keep native progress updates with the command that owns them"
)]
pub(crate) async fn run(args: RebuildArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · rebuild")?;
    }
    let mut progress = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        if interactive() {
            let group =
                cliclack::multi_progress(if args.full { "Full rebuild" } else { "Rebuild" });
            let overall = group.add(cliclack::progress_bar(1));
            overall.start("Connecting to repository");
            progress = Some((group, overall));
        }
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;
        let artifacts = RefCell::new(BTreeMap::<String, ProgressBar>::new());
        let indexes = RefCell::new(BTreeMap::<String, ProgressBar>::new());
        let on_progress = |event: Event<'_>| {
            let Some((group, overall)) = &progress else {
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
                        ArtifactStage::Downloading => "Downloading",
                        ArtifactStage::Extracting => "Extracting DESCRIPTION",
                        ArtifactStage::CheckingDescription => "Checking DESCRIPTION",
                        ArtifactStage::SavingDescription => "Saving DESCRIPTION",
                        ArtifactStage::Verified => "Verified",
                        ArtifactStage::Repaired => "Updated DESCRIPTION",
                        ArtifactStage::Failed => "Failed",
                        _ => return,
                    };
                    let mut artifacts = artifacts.borrow_mut();
                    let bar = artifacts.entry(path.to_owned()).or_insert_with(|| {
                        group.add(cliclack::progress_bar(0).with_download_template())
                    });
                    let message = format!("{label} · {path}");
                    match stage {
                        ArtifactStage::Failed => bar.error(message),
                        ArtifactStage::Downloading => bar.start(message),
                        ArtifactStage::Verified | ArtifactStage::Repaired => bar.stop(message),
                        _ => bar.clone().with_spinner_template().start(message),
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
                Event::Download {
                    path,
                    received,
                    total,
                } => {
                    if let Some(bar) = artifacts.borrow().get(path) {
                        bar.set_length(total);
                        bar.set_position(received);
                    }
                }
                Event::RecordProcessed => overall.inc(1),
                Event::Completed => {
                    overall.inc(1);
                    overall.stop("Finished");
                }
            }
        };
        Ok(rebuild(&storage_client, args.full, &on_progress).await?)
    })
    .await;
    if let Some((group, _)) = &progress {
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
