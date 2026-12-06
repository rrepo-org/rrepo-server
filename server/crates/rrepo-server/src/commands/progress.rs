//! Native terminal rendering shared by the maintenance commands.

use std::{cell::RefCell, collections::BTreeMap};

use cliclack::{MultiProgress, ProgressBar};
use rrepo_server::repository::progress::{ArtifactStage, Event, IndexStage, Observer, Phase};

pub(super) enum Operation {
    Upload,
    Delete,
    Rebuild { full: bool },
}

pub(super) struct Progress {
    pub group: MultiProgress,
    overall: ProgressBar,
    operation: Operation,
    artifacts: RefCell<BTreeMap<String, ProgressBar>>,
    indexes: RefCell<BTreeMap<String, ProgressBar>>,
}

impl Progress {
    pub fn new(operation: Operation) -> Self {
        let title = match operation {
            Operation::Upload => "Upload",
            Operation::Delete => "Delete",
            Operation::Rebuild { full: true } => "Full rebuild",
            Operation::Rebuild { full: false } => "Rebuild",
        };
        let group = cliclack::multi_progress(title);
        let overall = group.add(cliclack::progress_bar(1));
        overall.start("Connecting to repository");
        Self {
            group,
            overall,
            operation,
            artifacts: RefCell::default(),
            indexes: RefCell::default(),
        }
    }

    fn artifact(&self, path: &str, stage: ArtifactStage) {
        let mut artifacts = self.artifacts.borrow_mut();
        let bar = artifacts.entry(path.to_owned()).or_insert_with(|| {
            self.group.add(match stage {
                ArtifactStage::Downloading => cliclack::progress_bar(0).with_download_template(),
                _ => cliclack::spinner(),
            })
        });
        let label = match stage {
            ArtifactStage::Downloading => "Downloading",
            ArtifactStage::Extracting => "Extracting DESCRIPTION",
            ArtifactStage::Validating => "Validating",
            ArtifactStage::CheckingDescription => "Checking DESCRIPTION",
            ArtifactStage::SavingDescription => "Saving DESCRIPTION",
            ArtifactStage::Uploading => "Uploading archive",
            ArtifactStage::DeletingArchive => "Deleting archive",
            ArtifactStage::DeletingDescription => "Deleting DESCRIPTION",
            ArtifactStage::Uploaded => "Uploaded",
            ArtifactStage::Deleted => "Deleted",
            ArtifactStage::Verified => "Verified",
            ArtifactStage::Repaired => "Updated DESCRIPTION",
            ArtifactStage::Failed => "Failed",
        };
        let message = format!("{label} · {path}");
        match stage {
            ArtifactStage::Downloading => bar.start(message),
            ArtifactStage::Failed => bar.error(message),
            ArtifactStage::Uploaded | ArtifactStage::Deleted => {
                bar.stop(message);
                self.overall.inc(1);
            }
            ArtifactStage::Verified | ArtifactStage::Repaired => bar.stop(message),
            _ => bar.clone().with_spinner_template().start(message),
        }
    }

    fn index(&self, target: &str, stage: IndexStage) {
        let mut indexes = self.indexes.borrow_mut();
        let bar = indexes.entry(target.to_owned()).or_insert_with(|| {
            let bar = self.group.add(cliclack::progress_bar(2));
            bar.start(format!("Indexes · {target}"));
            bar
        });
        match stage {
            IndexStage::Gzip => bar.set_message(format!("Saving PACKAGES.gz · {target}")),
            IndexStage::Plain => {
                bar.set_position(1);
                bar.set_message(format!("Saving PACKAGES · {target}"));
            }
            IndexStage::Published => {
                bar.set_position(2);
                bar.stop(format!("Indexes updated · {target}"));
                self.overall.inc(1);
            }
            IndexStage::Failed => bar.error(format!("Index update failed · {target}")),
        }
    }
}

impl Observer for Progress {
    fn observe(&self, event: Event<'_>) {
        match event {
            Event::Phase(phase) => self.overall.set_message(match phase {
                Phase::WaitingForLock => "Waiting for writer lock",
                Phase::Scanning => "Scanning repository",
                Phase::CheckingDestinations => "Checking upload destinations",
                Phase::ReleasingLock => "Releasing writer lock",
            }),
            Event::Inventory { archives, indexes } => {
                self.overall.set_length((archives + indexes + 1) as u64);
                self.overall.set_message("Processing repository");
            }
            Event::Artifact { path, stage } => self.artifact(path, stage),
            Event::Download {
                path,
                received,
                total,
            } => {
                if let Some(bar) = self.artifacts.borrow().get(path) {
                    bar.set_length(total);
                    bar.set_position(received);
                }
            }
            Event::Index { target, stage } => self.index(target, stage),
            Event::RecordProcessed => {
                if matches!(self.operation, Operation::Rebuild { .. }) {
                    self.overall.inc(1);
                }
            }
            Event::Completed => {
                self.overall.inc(1);
                self.overall.stop("Finished");
            }
        }
    }
}
