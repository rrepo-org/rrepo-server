//! Local package inspection and upload destination validation.

use super::{Error, invalid, layout::Artifact, metadata, rebuild::MAX_ARCHIVE};
use crate::storage::StorageClient;
use futures_util::{StreamExt, TryStreamExt, stream};
use std::{
    collections::BTreeSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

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
    pub path: PathBuf,
    pub artifact: Artifact,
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
/// Reads one local archive and extracts its DESCRIPTION within size limits.
///
/// # Errors
/// Returns file, archive, or metadata errors.
pub fn read_archive(path: &Path) -> Result<(Vec<u8>, Vec<u8>), Error> {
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

/// Revalidates a prepared upload after rereading the file.
///
/// # Errors
/// Returns metadata errors if the archive no longer matches the prepared target.
pub fn validate(input: &Upload, description: &[u8]) -> Result<(), Error> {
    let record = metadata::parse(description, &input.artifact.archive_key())?;
    metadata::validate_artifact(&input.artifact, &record)
}

/// Rejects existing archives unless replacement is allowed.
///
/// # Errors
/// Returns existing archive or storage errors.
pub async fn check_destinations(
    storage_client: &StorageClient,
    keys: &BTreeSet<String>,
    force: bool,
) -> Result<(), Error> {
    if force {
        return Ok(());
    }
    stream::iter(keys)
        .map(Ok::<_, Error>)
        .try_for_each(|key| async {
            match storage_client.properties(key).await {
                Ok(_) => Err(Error::Exists(key.clone())),
                Err(error) if error.is_not_found() => Ok(()),
                Err(error) => Err(error.into()),
            }
        })
        .await
}

/// Collects destination keys, rejecting duplicate archives in a batch.
///
/// # Errors
/// Returns an error when two inputs have the same destination.
pub fn destinations(inputs: &[Upload]) -> Result<BTreeSet<String>, Error> {
    inputs.iter().try_fold(BTreeSet::new(), |mut keys, input| {
        let key = input.artifact.archive_key();
        if !keys.insert(key.clone()) {
            return Err(invalid(&key, "duplicate destination in upload batch"));
        }
        Ok(keys)
    })
}
