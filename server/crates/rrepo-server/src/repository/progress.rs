//! Operation events; callers decide how to display them.

#[derive(Clone, Copy)]
pub enum Phase {
    WaitingForLock,
    Scanning,
    CheckingDestinations,
    ReleasingLock,
}

#[derive(Clone, Copy)]
pub enum ArtifactStage {
    Downloading,
    Extracting,
    Validating,
    CheckingDescription,
    SavingDescription,
    Uploading,
    DeletingArchive,
    DeletingDescription,
    Uploaded,
    Deleted,
    Verified,
    Repaired,
    Failed,
}

#[derive(Clone, Copy)]
pub enum IndexStage {
    Gzip,
    Plain,
    Published,
    Failed,
}

pub enum Event<'a> {
    Phase(Phase),
    Inventory {
        archives: usize,
        indexes: usize,
    },
    Artifact {
        path: &'a str,
        stage: ArtifactStage,
    },
    Download {
        path: &'a str,
        received: u64,
        total: u64,
    },
    Index {
        target: &'a str,
        stage: IndexStage,
    },
    RecordProcessed,
    Completed,
}

/// Receives repository events without imposing a terminal or rendering library.
pub trait Observer {
    fn observe(&self, event: Event<'_>);
}

pub type Reporter<'a> = Option<&'a dyn Observer>;

pub(super) fn report(reporter: Reporter<'_>, event: Event<'_>) {
    if let Some(reporter) = reporter {
        reporter.observe(event);
    }
}
