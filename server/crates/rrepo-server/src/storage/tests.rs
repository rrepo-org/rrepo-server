use std::{io, time::Duration};

use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use axum::{Router, body::Body, http::header, routing::get};
use futures_util::{poll, stream};
use tokio::{net::TcpListener, sync::Notify, time::timeout};

use super::*;

#[tokio::test]
async fn cloned_clients_hold_download_permits_until_eof_or_drop() -> Result<(), BoxError> {
    let release = Arc::new(Notify::new());
    let body_release = release.clone();
    let app = Router::new().route(
        "/bucket/{key}",
        get(move || {
            let release = body_release.clone();
            async move {
                (
                    [(header::CONTENT_LENGTH, "1"), (header::ETAG, "\"fixture\"")],
                    Body::from_stream(stream::once(async move {
                        release.notified().await;
                        Ok::<_, io::Error>(Bytes::from_static(b"x"))
                    })),
                )
            }
        })
        .head(|| async {
            [
                (header::CONTENT_LENGTH, "1"),
                (header::CONTENT_TYPE, "application/octet-stream"),
                (header::ETAG, "\"fixture\""),
            ]
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let endpoint = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(async move { axum::serve(listener, app).await });
    let config = aws_sdk_s3::config::Builder::new()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("us-east-1"))
        .credentials_provider(Credentials::new("test", "test", None, None, "fixture"))
        .endpoint_url(endpoint)
        .force_path_style(true)
        .build();
    let client = StorageClient::new(
        Backend::S3 {
            client: aws_sdk_s3::Client::from_conf(config),
            bucket: "bucket".into(),
        },
        NonZeroUsize::new(2).unwrap(),
    );
    let clone = client.clone();
    let first = client.download("first", "\"fixture\"".into()).await?;
    let second = clone.download("second", "\"fixture\"".into()).await?;
    assert_eq!(client.permits.available_permits(), 0);
    let mut waiting = Box::pin(clone.properties("waiting"));
    assert!(poll!(waiting.as_mut()).is_pending());
    // Dropping a queued request must not consume capacity.
    drop(waiting);
    let mut waiting = Box::pin(clone.properties("waiting"));
    assert!(poll!(waiting.as_mut()).is_pending());
    drop(first);
    timeout(Duration::from_secs(5), waiting).await??;
    assert_eq!(client.permits.available_permits(), 1);
    // EOF releases the remaining permit, even while the stream handle is retained.
    release.notify_waiters();
    let mut second = second;
    assert_eq!(
        timeout(Duration::from_secs(5), second.try_next()).await??,
        Some(Bytes::from_static(b"x"))
    );
    assert!(second.try_next().await?.is_none());
    assert_eq!(client.permits.available_permits(), 2);
    server.abort();
    Ok(())
}
