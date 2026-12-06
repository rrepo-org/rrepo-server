//! Azure client construction and blob I/O, independent of HTTP and repository rules.

use std::num::NonZeroU32;

use azure_core::{Url, prelude::IfMatchCondition};
use azure_storage::{CloudLocation, StorageCredentials};
use azure_storage_blobs::{
    blob::BlobProperties,
    prelude::{ClientBuilder, ContainerClient},
};
use futures_util::{Stream, TryStreamExt};

/// Constructs a client from already validated connection settings.
#[must_use]
pub fn container_client(
    endpoint: &Url,
    account: &str,
    key: &str,
    container: &str,
) -> ContainerClient {
    ClientBuilder::with_location(
        CloudLocation::Custom {
            account: account.to_owned(),
            uri: endpoint.to_string(),
        },
        StorageCredentials::access_key(account.to_owned(), key.to_owned()),
    )
    .container_client(container)
}

/// Checks access to an existing container without mutating it.
///
/// # Errors
/// Returns the storage error if the container cannot be read.
pub async fn check_access(container: &ContainerClient) -> azure_core::Result<()> {
    container.get_properties().await?;
    Ok(())
}

pub(crate) struct BlobItem {
    pub name: String,
    pub size: u64,
}

pub(crate) struct BlobPage {
    pub blobs: Vec<BlobItem>,
    pub next_marker: Option<String>,
}

pub(crate) async fn list_page(
    container: &ContainerClient,
    prefix: Option<String>,
    marker: Option<String>,
    limit: Option<NonZeroU32>,
) -> azure_core::Result<Option<BlobPage>> {
    let mut request = container.list_blobs();
    if let Some(limit) = limit {
        request = request.max_results(limit);
    }
    if let Some(prefix) = prefix {
        request = request.prefix(prefix);
    }
    if let Some(marker) = marker {
        request = request.marker(marker);
    }
    Ok(request
        .into_stream()
        .try_next()
        .await?
        .map(|page| BlobPage {
            blobs: page
                .blobs
                .blobs()
                .map(|blob| BlobItem {
                    name: blob.name.clone(),
                    size: blob.properties.content_length,
                })
                .collect(),
            next_marker: page.next_marker.map(|marker| marker.as_str().to_owned()),
        }))
}

pub(crate) async fn list_keys(
    container: &ContainerClient,
    prefix: &str,
) -> azure_core::Result<Vec<String>> {
    let mut pages = container
        .list_blobs()
        .prefix(prefix.to_owned())
        .into_stream();
    let mut keys = Vec::new();
    while let Some(page) = pages.try_next().await? {
        keys.extend(page.blobs.blobs().map(|blob| blob.name.clone()));
    }
    Ok(keys)
}

pub(crate) async fn properties(
    container: &ContainerClient,
    key: &str,
) -> azure_core::Result<BlobProperties> {
    Ok(container
        .blob_client(key)
        .get_properties()
        .await?
        .blob
        .properties)
}

pub(crate) fn download(
    container: &ContainerClient,
    key: &str,
    etag: String,
) -> impl Stream<Item = azure_core::Result<bytes::Bytes>> + Send + 'static {
    // Pin every chunk to the version observed by HEAD, avoiding mixed reads.
    container
        .blob_client(key)
        .get()
        .chunk_size(1024_u64 * 1024)
        .if_match(IfMatchCondition::Match(etag))
        .into_stream()
        .map_ok(|page| page.data)
        .try_flatten()
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    #[error(transparent)]
    Storage(#[from] azure_core::Error),
    #[error("{key}: object size limit exceeded")]
    TooLarge { key: String },
}

pub(crate) async fn read_bounded(
    container: &ContainerClient,
    key: &str,
    limit: u64,
) -> Result<Vec<u8>, ReadError> {
    let blob = container.blob_client(key);
    let properties = blob.get_properties().await?.blob.properties;
    if properties.content_length > limit {
        return Err(ReadError::TooLarge {
            key: key.to_owned(),
        });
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
                return Err(ReadError::TooLarge {
                    key: key.to_owned(),
                });
            }
            bytes.extend_from_slice(&part);
        }
    }
    Ok(bytes)
}

pub(crate) async fn write(
    container: &ContainerClient,
    key: &str,
    bytes: Vec<u8>,
    content_type: &str,
) -> azure_core::Result<()> {
    container
        .blob_client(key)
        .put_block_blob(bytes)
        .content_type(content_type.to_owned())
        .await?;
    Ok(())
}
