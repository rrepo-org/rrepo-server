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
