//! Source repository reconstruction from authoritative archive objects.

use std::{collections::BTreeMap, io::Write};

use azure_core::{error::ErrorKind, prelude::IfMatchCondition};
use azure_storage_blobs::prelude::ContainerClient;
use flate2::{Compression, write::GzEncoder};
use futures_util::TryStreamExt;
use r_description::Description;
use r_packages::{PackageRecord, Packages};

const MAX_ARCHIVE: u64 = 256 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

/// Repository reconstruction failure. Existing indexes are retained on validation failure.
#[derive(Debug, thiserror::Error)]
pub enum RebuildError {
    /// Storage transport or service failure.
    #[error(transparent)]
    Storage(#[from] azure_core::Error),
    /// A required sidecar is absent.
    #[error("{0} is missing; run rebuild --full")]
    MissingDescription(String),
    /// An artifact or description is inconsistent or invalid.
    #[error("{key}: {reason}")]
    Invalid { key: String, reason: String },
    /// Compression failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// Archive processing task failed.
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
}

#[derive(Debug)]
struct Artifact {
    key: String,
    package: String,
    version: String,
    filename: String,
}

impl Artifact {
    fn parse(key: &str) -> Result<Self, RebuildError> {
        let parts: Vec<_> = key.split('/').collect();
        if parts.len() != 5 || parts[0] != "packages" || parts[1] != "source" {
            return Err(invalid(
                key,
                "expected packages/source/<package>/<version>/<package>_<version>.tar.gz",
            ));
        }
        let filename = format!("{}_{}.tar.gz", parts[2], parts[3]);
        PackageRecord::builder(parts[2], parts[3]).map_err(|e| invalid(key, e))?;
        if filename != parts[4] {
            return Err(invalid(
                key,
                "archive filename disagrees with its directory",
            ));
        }
        Ok(Self {
            key: key.to_owned(),
            package: parts[2].into(),
            version: parts[3].into(),
            filename,
        })
    }

    fn description_key(&self) -> String {
        format!(
            "packages/source/{}/{}/DESCRIPTION",
            self.package, self.version
        )
    }

    fn record(&self, bytes: &[u8]) -> Result<PackageRecord, RebuildError> {
        let text = std::str::from_utf8(bytes).map_err(|e| invalid(&self.key, e))?;
        let description = Description::parse(text);
        let record = PackageRecord::try_from(description).map_err(|e| invalid(&self.key, e))?;
        let validation = Packages::parse(text).validate();
        if let Some(finding) = validation.first() {
            return Err(invalid(&self.key, finding));
        }
        if record
            .package()
            .as_ref()
            .map(r_description::ValueText::as_str)
            != Some(self.package.as_str())
            || record
                .version()
                .as_ref()
                .map(r_description::ValueText::as_str)
                != Some(self.version.as_str())
        {
            return Err(invalid(
                &self.key,
                "DESCRIPTION identity disagrees with archive path",
            ));
        }
        if record.built().is_some() {
            return Err(invalid(
                &self.key,
                "binary package found in source repository",
            ));
        }
        let mut builder = PackageRecord::builder(&self.package, &self.version)
            .map_err(|e| invalid(&self.key, e))?;
        for field in [
            "Depends",
            "Imports",
            "LinkingTo",
            "Suggests",
            "Enhances",
            "License",
            "License_is_FOSS",
            "License_restricts_use",
            "OS_type",
            "Archs",
            "NeedsCompilation",
        ] {
            if let Some(value) = record.field(field) {
                builder = builder
                    .field(field, value.as_str())
                    .map_err(|e| invalid(&self.key, e))?;
            }
        }
        Ok(builder
            .field("File", &self.filename)
            .map_err(|e| invalid(&self.key, e))?
            .build())
    }
}

fn invalid(key: &str, reason: impl std::fmt::Display) -> RebuildError {
    RebuildError::Invalid {
        key: key.into(),
        reason: reason.to_string(),
    }
}

async fn inventory(container: &ContainerClient) -> Result<Vec<Artifact>, RebuildError> {
    let mut pages = container
        .list_blobs()
        .prefix("packages/source/")
        .into_stream();
    let mut artifacts = BTreeMap::new();
    while let Some(page) = pages.try_next().await? {
        for blob in page.blobs.blobs() {
            if blob.name.ends_with(".tar.gz") {
                artifacts.insert(blob.name.clone(), Artifact::parse(&blob.name)?);
            }
        }
    }
    Ok(artifacts.into_values().collect())
}

async fn read_bounded(
    container: &ContainerClient,
    key: &str,
    limit: u64,
) -> Result<Vec<u8>, RebuildError> {
    let blob = container.blob_client(key);
    let properties = blob.get_properties().await?.blob.properties;
    if properties.content_length > limit {
        return Err(invalid(key, "object size limit exceeded"));
    }
    let mut bytes = Vec::new();
    if properties.content_length == 0 {
        return Ok(bytes);
    }
    let mut chunks = blob
        .get()
        .if_match(IfMatchCondition::Match(properties.etag.to_string()))
        .into_stream();
    while let Some(chunk) = chunks.try_next().await? {
        let mut data = chunk.data;
        while let Some(part) = data.try_next().await? {
            if bytes.len() as u64 + part.len() as u64 > limit {
                return Err(invalid(key, "object size limit exceeded"));
            }
            bytes.extend_from_slice(&part);
        }
    }
    Ok(bytes)
}

fn is_missing(error: &RebuildError) -> bool {
    matches!(error, RebuildError::Storage(source) if matches!(source.kind(), ErrorKind::HttpResponse {status, ..} if *status == azure_core::StatusCode::NotFound))
}

/// Rebuilds the source index, optionally recreating descriptions from every archive.
///
/// Validates all descriptions before publishing. Orphaned sidecars are ignored.
/// Full rebuilding processes archives sequentially and only writes changed sidecars.
/// Run one rebuild at a time, with archive mutations paused during the operation.
///
/// # Errors
/// Reports missing descriptions, invalid archives/metadata, and storage failures.
pub async fn rebuild(container: &ContainerClient, full: bool) -> Result<usize, RebuildError> {
    let artifacts = inventory(container).await?;
    let mut records = Vec::new();
    let mut repairs = Vec::new();
    for artifact in &artifacts {
        let key = artifact.description_key();
        let bytes = if full {
            let archive = read_bounded(container, &artifact.key, MAX_ARCHIVE).await?;
            let package = artifact.package.clone();
            let bytes = tokio::task::spawn_blocking(move || {
                r_archive::source_description(&archive, &package)
            })
            .await?
            .map_err(|e| invalid(&artifact.key, e))?;
            let saved = read_bounded(container, &key, MAX_DESCRIPTION).await;
            match saved {
                Ok(saved) if saved == bytes => {}
                Ok(_) => repairs.push((key, bytes.clone())),
                Err(error)
                    if is_missing(&error) || matches!(error, RebuildError::Invalid { .. }) =>
                {
                    repairs.push((key, bytes.clone()));
                }
                Err(error) => return Err(error),
            }
            bytes
        } else {
            read_bounded(container, &key, MAX_DESCRIPTION)
                .await
                .map_err(|error| {
                    if is_missing(&error) {
                        RebuildError::MissingDescription(key)
                    } else {
                        error
                    }
                })?
        };
        records.push(artifact.record(&bytes)?);
    }
    let mut text = Packages::from_records(records).to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes())?;
    let compressed = encoder.finish()?;
    for (key, bytes) in repairs {
        container
            .blob_client(key)
            .put_block_blob(bytes)
            .content_type("text/plain; charset=utf-8")
            .await?;
    }
    container
        .blob_client("indexes/source/PACKAGES.gz")
        .put_block_blob(compressed)
        .content_type("application/gzip")
        .await?;
    container
        .blob_client("indexes/source/PACKAGES")
        .put_block_blob(text)
        .content_type("text/plain; charset=utf-8")
        .await?;
    Ok(artifacts.len())
}

/// Maps a CRAN source contribution filename to a stable bucket key.
pub(crate) fn source_key(filename: &str) -> Option<String> {
    if matches!(filename, "PACKAGES" | "PACKAGES.gz") {
        return Some(format!("indexes/source/{filename}"));
    }
    let (package, version) = filename.strip_suffix(".tar.gz")?.split_once('_')?;
    PackageRecord::builder(package, version).ok()?;
    Some(format!("packages/source/{package}/{version}/{filename}"))
}
