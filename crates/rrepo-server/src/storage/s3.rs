use std::num::NonZeroUsize;

use aws_sdk_s3::{Client, error::SdkError, primitives::ByteStream};
use futures_util::stream;

use super::{Backend, Download, Error, Properties, StorageClient};

/// Connects using the AWS SDK's credential and region provider chains.
pub async fn s3_client(
    bucket: String,
    endpoint: Option<&str>,
    force_path_style: bool,
    concurrency: NonZeroUsize,
) -> StorageClient {
    let config = aws_config::defaults(aws_config::BehaviorVersion::latest())
        .load()
        .await;
    let mut config = aws_sdk_s3::config::Builder::from(&config).force_path_style(force_path_style);
    if let Some(endpoint) = endpoint {
        config = config.endpoint_url(endpoint);
    }
    StorageClient::new(
        Backend::S3 {
            client: Client::from_conf(config.build()),
            bucket,
        },
        concurrency,
    )
}

fn error<E: std::error::Error + Send + Sync + 'static>(source: SdkError<E>) -> Error {
    Error {
        status: source
            .raw_response()
            .map(|response| response.status().as_u16()),
        source: Box::new(source),
    }
}

pub(super) async fn check_access(client: &Client, bucket: &str) -> Result<(), Error> {
    client
        .head_bucket()
        .bucket(bucket)
        .send()
        .await
        .map_err(error)?;
    Ok(())
}

pub(super) async fn list_keys(
    client: &Client,
    bucket: &str,
    prefix: &str,
) -> Result<Vec<String>, Error> {
    let mut pages = client
        .list_objects_v2()
        .bucket(bucket)
        .prefix(prefix)
        .into_paginator()
        .send();
    let mut keys = Vec::new();
    while let Some(page) = pages.next().await {
        for object in page.map_err(error)?.contents.unwrap_or_default() {
            keys.push(
                object
                    .key
                    .ok_or_else(|| Error::new("S3 returned an object without a key"))?,
            );
        }
    }
    Ok(keys)
}

pub(super) async fn properties(
    client: &Client,
    bucket: &str,
    key: &str,
) -> Result<Properties, Error> {
    let response = client
        .head_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .map_err(error)?;
    Ok(Properties {
        content_length: response
            .content_length
            .and_then(|length| u64::try_from(length).ok())
            .ok_or_else(|| Error::new("S3 omitted a valid content length"))?,
        content_type: response
            .content_type
            .unwrap_or_else(|| "application/octet-stream".into()),
        etag: response
            .e_tag
            .ok_or_else(|| Error::new("S3 omitted ETag"))?,
    })
}

pub(super) async fn download(
    client: &Client,
    bucket: &str,
    key: &str,
    etag: String,
) -> Result<Download, Error> {
    let response = client
        .get_object()
        .bucket(bucket)
        .key(key)
        .if_match(etag)
        .send()
        .await
        .map_err(error)?;
    Ok(Box::pin(stream::try_unfold(
        response.body,
        |mut body| async move {
            body.next()
                .await
                .transpose()
                .map(|part| part.map(|part| (part, body)))
                .map_err(Error::new)
        },
    )))
}

pub(super) async fn write(
    client: &Client,
    bucket: &str,
    key: &str,
    bytes: Vec<u8>,
    content_type: &str,
) -> Result<(), Error> {
    client
        .put_object()
        .bucket(bucket)
        .key(key)
        .body(ByteStream::from(bytes))
        .content_type(content_type)
        .send()
        .await
        .map_err(error)?;
    Ok(())
}

pub(super) async fn create_if_absent(
    client: &Client,
    bucket: &str,
    key: &str,
    bytes: Vec<u8>,
) -> Result<String, Error> {
    client
        .put_object()
        .bucket(bucket)
        .key(key)
        .body(ByteStream::from(bytes))
        .content_type("text/plain")
        .if_none_match("*")
        .send()
        .await
        .map_err(error)?
        .e_tag
        .ok_or_else(|| Error::new("S3 omitted ETag after creating object"))
}

pub(super) async fn delete_if_matches(
    client: &Client,
    bucket: &str,
    key: &str,
    etag: &str,
) -> Result<(), Error> {
    client
        .delete_object()
        .bucket(bucket)
        .key(key)
        .if_match(etag)
        .send()
        .await
        .map_err(error)?;
    Ok(())
}

pub(super) async fn delete(client: &Client, bucket: &str, key: &str) -> Result<(), Error> {
    client
        .delete_object()
        .bucket(bucket)
        .key(key)
        .send()
        .await
        .map_err(error)?;
    Ok(())
}
