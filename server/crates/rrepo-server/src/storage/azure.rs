use std::{num::NonZeroUsize, path::Path, sync::Arc};

use azure_core::http::{ClientOptions, Transport};
use azure_storage_blob::{
    BlobContainerClient, BlobContainerClientOptions,
    models::{
        BlobClientDeleteOptions, BlobClientDownloadOptions, BlobClientGetPropertiesResultHeaders,
        BlobClientUploadOptions, BlobContainerClientListBlobsOptions,
    },
};
use futures_util::TryStreamExt;
use url::Url;

use super::{Backend, Download, Error, Properties, StorageClient};

/// Connects using process-wide managed identity / Azure CLI authentication.
/// The endpoint is the storage service URL, including Azurite's account path.
///
/// # Errors
/// Returns invalid endpoint, certificate, or credential configuration errors.
pub fn azure_client(
    mut endpoint: Url,
    bucket: &str,
    ca_cert: Option<&Path>,
    concurrency: NonZeroUsize,
) -> Result<StorageClient, Error> {
    endpoint
        .path_segments_mut()
        .map_err(|()| Error::new("invalid Azure endpoint"))?
        .pop_if_empty()
        .push(bucket);
    let credential = super::credential::credential()?;
    let options = if let Some(path) = ca_cert {
        let pem = std::fs::read(path).map_err(Error::new)?;
        let certificate = reqwest::Certificate::from_pem(&pem).map_err(Error::new)?;
        let transport = reqwest::Client::builder()
            .tls_certs_merge([certificate])
            .no_gzip()
            .no_deflate()
            .no_brotli()
            .no_zstd()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(Error::new)?;
        Some(BlobContainerClientOptions {
            client_options: ClientOptions {
                transport: Some(Transport::new(Arc::new(transport))),
                ..Default::default()
            },
            ..Default::default()
        })
    } else {
        None
    };
    Ok(StorageClient::new(
        Backend::Azure(Arc::new(BlobContainerClient::new(
            endpoint,
            Some(credential),
            options,
        )?)),
        concurrency,
    ))
}

impl From<azure_core::Error> for Error {
    fn from(source: azure_core::Error) -> Self {
        Self {
            status: source.http_status().map(u16::from),
            source: Box::new(source),
        }
    }
}

pub(super) async fn check_access(client: &BlobContainerClient) -> Result<(), Error> {
    client.get_properties(None).await?;
    Ok(())
}

pub(super) async fn list_keys(
    client: &BlobContainerClient,
    prefix: &str,
) -> Result<Vec<String>, Error> {
    let mut pages = client
        .list_blobs(Some(BlobContainerClientListBlobsOptions {
            prefix: Some(prefix.to_owned()),
            ..Default::default()
        }))?
        .into_pages();
    let mut keys = Vec::new();
    while let Some(page) = pages.try_next().await? {
        for item in page.into_model()?.blob_items {
            keys.push(
                item.name
                    .ok_or_else(|| Error::new("Azure returned an object without a name"))?,
            );
        }
    }
    Ok(keys)
}

pub(super) async fn properties(
    client: &BlobContainerClient,
    key: &str,
) -> Result<Properties, Error> {
    let response = client.blob_client(key).get_properties(None).await?;
    Ok(Properties {
        content_length: response
            .content_length()?
            .ok_or_else(|| Error::new("Azure omitted content length"))?,
        content_type: response
            .content_type()?
            .unwrap_or_else(|| "application/octet-stream".into()),
        etag: response
            .etag()?
            .ok_or_else(|| Error::new("Azure omitted ETag"))?
            .to_string(),
    })
}

pub(super) async fn download(
    client: &BlobContainerClient,
    key: &str,
    etag: String,
) -> Result<Download, Error> {
    let response = client
        .blob_client(key)
        .download(Some(BlobClientDownloadOptions {
            if_match: Some(etag.into()),
            ..Default::default()
        }))
        .await?;
    Ok(Box::pin(response.body.map_err(Error::from)))
}

pub(super) async fn write(
    client: &BlobContainerClient,
    key: &str,
    bytes: Vec<u8>,
    content_type: &str,
) -> Result<(), Error> {
    client
        .blob_client(key)
        .upload(
            bytes::Bytes::from(bytes).into(),
            Some(BlobClientUploadOptions {
                blob_content_type: Some(content_type.to_owned()),
                ..Default::default()
            }),
        )
        .await?;
    Ok(())
}

pub(super) async fn create_if_absent(
    client: &BlobContainerClient,
    key: &str,
    bytes: Vec<u8>,
) -> Result<String, Error> {
    let response = client
        .blob_client(key)
        .upload(
            bytes::Bytes::from(bytes).into(),
            Some(BlobClientUploadOptions {
                if_none_match: Some("*".into()),
                blob_content_type: Some("text/plain".into()),
                ..Default::default()
            }),
        )
        .await?;
    response
        .etag
        .map(|etag| etag.to_string())
        .ok_or_else(|| Error::new("Azure omitted ETag after creating object"))
}

pub(super) async fn delete_if_matches(
    client: &BlobContainerClient,
    key: &str,
    etag: &str,
) -> Result<(), Error> {
    client
        .blob_client(key)
        .delete(Some(BlobClientDeleteOptions {
            if_match: Some(etag.into()),
            ..Default::default()
        }))
        .await?;
    Ok(())
}

pub(super) async fn delete(client: &BlobContainerClient, key: &str) -> Result<(), Error> {
    client.blob_client(key).delete(None).await?;
    Ok(())
}
