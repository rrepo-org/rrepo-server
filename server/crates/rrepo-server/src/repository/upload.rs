//! Local package inspection and batch uploads.

use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use futures_util::{StreamExt, stream::FuturesUnordered};

use super::{
    Error, invalid,
    layout::Artifact,
    lock::WriteLock,
    metadata,
    rebuild::{self, MAX_ARCHIVE},
};
use crate::storage::StorageClient;

/// Kind of package archive requested for upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum ArtifactKind {
    Source,
    Windows,
    Macos,
    Linux,
}

/// Optional constraints resolved against archive metadata before publication.
#[derive(Clone, Default)]
pub struct RequestedTarget {
    pub kind: Option<ArtifactKind>,
    pub platform: Option<String>,
    pub linux_distro: Option<String>,
    pub r_series: Option<super::RSeries>,
}

/// One inspected local archive. Archive bytes are read individually during upload.
pub struct Upload {
    path: PathBuf,
    artifact: Artifact,
}

/// Inspects a local archive and resolves its destination without touching storage.
///
/// # Errors
/// Reports malformed archives, conflicting requests, and missing target fields.
pub fn prepare(path: PathBuf, requested: &RequestedTarget) -> Result<Upload, Error> {
    let (_, description) = read_archive(&path)?;
    let record = metadata::parse(&description, &path.display().to_string())?;
    let target = metadata::resolve(&path, &record, requested)?;
    let artifact = Artifact::from_filename(target, filename(&path)?)?;
    metadata::validate_artifact(&artifact, &record)?;
    Ok(Upload { path, artifact })
}

fn filename(path: &Path) -> Result<&str, Error> {
    path.file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| {
            invalid(
                &path.display().to_string(),
                "archive filename must be UTF-8",
            )
        })
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Repository archive names require lowercase extensions"
)]
fn read_archive(path: &Path) -> Result<(Vec<u8>, Vec<u8>), Error> {
    let file = File::open(path)?;
    let mut bytes = Vec::new();
    file.take(MAX_ARCHIVE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_ARCHIVE {
        return Err(invalid(
            &path.display().to_string(),
            "archive size limit exceeded",
        ));
    }
    let name = filename(path)?;
    let package = name
        .split_once('_')
        .map(|(package, _)| package)
        .ok_or_else(|| {
            invalid(
                name,
                "expected an R package archive, not an outer release bundle",
            )
        })?;
    let matches_format = if name.ends_with(".zip") {
        bytes.starts_with(b"PK\x03\x04")
    } else {
        (name.ends_with(".tar.gz") || name.ends_with(".tgz")) && bytes.starts_with(b"\x1f\x8b")
    };
    if !matches_format {
        return Err(invalid(name, "archive format disagrees with filename"));
    }
    let description =
        r_archive::package_description(&bytes, package).map_err(|error| invalid(name, error))?;
    Ok((bytes, description))
}

/// Uploads a mixed batch under one writer lock and refreshes only affected indexes.
///
/// # Errors
/// Existing destinations require `force`. A failure after publication begins
/// retains the lock and reports that the operation may be partially applied.
pub async fn upload(
    storage_client: &StorageClient,
    inputs: &[Upload],
    force: bool,
    progress: Option<&cliclack::MultiProgress>,
) -> Result<usize, Error> {
    let mut keys = BTreeSet::new();
    for input in inputs {
        let key = input.artifact.archive_key();
        if !keys.insert(key.clone()) {
            return Err(invalid(&key, "duplicate destination in upload batch"));
        }
    }
    let status = progress.map(|group| {
        let bar = group.add(cliclack::spinner());
        bar.start("Waiting for writer lock");
        bar
    });
    let lock = WriteLock::acquire(storage_client).await?;
    if let Some(bar) = &status {
        bar.set_message("Checking upload destinations");
    }
    if let Err(error) = check_destinations(storage_client, &keys, force).await {
        lock.release(storage_client).await?;
        return Err(error);
    }
    if let Some(bar) = &status {
        bar.clear();
    }
    let result = upload_locked(storage_client, inputs, progress).await;
    match result {
        Ok(count) => {
            lock.release(storage_client).await?;
            Ok(count)
        }
        Err(error) => Err(Error::Incomplete(Box::new(error))),
    }
}

async fn check_destinations(
    storage_client: &StorageClient,
    keys: &BTreeSet<String>,
    force: bool,
) -> Result<(), Error> {
    if force {
        return Ok(());
    }
    for key in keys {
        match storage_client.properties(key).await {
            Ok(_) => return Err(Error::Exists(key.clone())),
            Err(error) if error.is_not_found() => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

async fn upload_locked(
    storage_client: &StorageClient,
    inputs: &[Upload],
    progress: Option<&cliclack::MultiProgress>,
) -> Result<usize, Error> {
    let mut pending = inputs.iter();
    let mut jobs = FuturesUnordered::new();
    for input in pending.by_ref().take(storage_client.concurrency()) {
        jobs.push(upload_one(storage_client, input, progress));
    }
    let mut failure = None;
    while let Some(result) = jobs.next().await {
        if let Err(error) = result {
            failure.get_or_insert(error);
        }
        // Stop scheduling on failure, but finish active jobs before returning.
        // Their storage writes and blocking extraction must stay inside the batch lock.
        if failure.is_none()
            && let Some(input) = pending.next()
        {
            jobs.push(upload_one(storage_client, input, progress));
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    let targets = inputs
        .iter()
        .map(|input| input.artifact.target.clone())
        .collect();
    rebuild::refresh(storage_client, &targets, progress).await?;
    Ok(inputs.len())
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "Repository object keys and archive extensions are case-sensitive"
)]
async fn upload_one(
    storage_client: &StorageClient,
    input: &Upload,
    progress: Option<&cliclack::MultiProgress>,
) -> Result<(), Error> {
    let label = input.artifact.repository_path();
    let progress = progress.map(|group| {
        let bar = group.add(cliclack::spinner());
        bar.start(format!("Extracting DESCRIPTION · {label}"));
        bar
    });
    let result = async {
        let path = input.path.clone();
        let (archive, description) =
            tokio::task::spawn_blocking(move || read_archive(&path)).await??;
        if let Some(bar) = &progress {
            bar.set_message(format!("Validating · {label}"));
        }
        // Recheck identity in case a local file changed since interactive preparation.
        let key = input.artifact.archive_key();
        let record = metadata::parse(&description, &key)?;
        metadata::validate_artifact(&input.artifact, &record)?;
        let content_type = if key.ends_with(".zip") {
            "application/zip"
        } else {
            "application/gzip"
        };
        if let Some(bar) = &progress {
            bar.set_message(format!("Uploading archive · {label}"));
        }
        storage_client
            .write(&key, archive, content_type)
            .await
            .map_err(Error::Publish)?;
        if let Some(bar) = &progress {
            bar.set_message(format!("Saving DESCRIPTION · {label}"));
        }
        storage_client
            .write(
                &input.artifact.description_key(),
                description,
                "text/plain; charset=utf-8",
            )
            .await
            .map_err(Error::Publish)?;
        Ok::<_, Error>(())
    }
    .await;
    match (&progress, &result) {
        (Some(bar), Ok(())) => bar.stop(format!("Uploaded · {label}")),
        (Some(bar), Err(_)) => bar.error(format!("Failed · {label}")),
        (None, Ok(())) => tracing::info!(artifact = %label, "uploaded package"),
        (None, Err(_)) => {}
    }
    result
}

#[cfg(test)]
mod tests;
