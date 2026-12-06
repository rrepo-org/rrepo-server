use std::{num::NonZeroUsize, sync::Arc, time::Duration};

use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use axum::{Router, extract::Path, http::StatusCode, response::IntoResponse, routing::put};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, mpsc},
    time::timeout,
};

use super::{Error, RequestedTarget, prepare, upload};
use crate::storage::{Backend, StorageClient};

#[tokio::test]
async fn upload_bounds_jobs_and_drains_active_writes_after_failure()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tokio::task::LocalSet::new().run_until(async {
    let fail = Arc::new(Semaphore::new(0));
    let finish = Arc::new(Semaphore::new(0));
    let (events, mut received) = mpsc::unbounded_channel();
    let handler_fail = fail.clone();
    let handler_finish = finish.clone();
    let deletes = events.clone();
    let app = Router::new().route("/bucket/{*key}", put(move |Path(key): Path<String>| {
        let fail = handler_fail.clone();
        let finish = handler_finish.clone();
        let events = events.clone();
        async move {
            events.send(format!("PUT {key}")).unwrap();
            if key.ends_with("sentry.sdk_0.1.1.tar.gz") {
                fail.acquire().await.unwrap().forget();
                return (StatusCode::FORBIDDEN, "<Error><Code>AccessDenied</Code><Message>injected upload failure</Message></Error>").into_response();
            }
            if key.ends_with("isocurrencies_0.1.0.tar.gz") {
                finish.acquire().await.unwrap().forget();
            }
            [("etag", "\"fixture\"")].into_response()
        }
    }).delete(move |Path(key): Path<String>| {
        let events = deletes.clone();
        async move {
            events.send(format!("DELETE {key}")).unwrap();
            StatusCode::NO_CONTENT
        }
    }));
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
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let inputs = [
        "sentry.sdk_0.1.1.tar.gz",
        "isocurrencies_0.1.0.tar.gz",
        "azidentity_1.1.0.tar.gz",
    ]
    .into_iter()
    .map(|file| prepare(fixtures.join(file), &RequestedTarget::default()))
    .collect::<Result<Vec<_>, _>>()?;
    let mut batch = tokio::task::spawn_local(async move { upload(&client, &inputs, true, None).await });
    assert_eq!(
        timeout(Duration::from_secs(5), received.recv())
            .await?
            .unwrap(),
        "PUT .rrepo/write-lock"
    );
    let first = timeout(Duration::from_secs(5), received.recv())
        .await?
        .unwrap();
    let second = timeout(Duration::from_secs(5), received.recv())
        .await?
        .unwrap();
    assert!(first.ends_with(".tar.gz") && second.ends_with(".tar.gz"));
    assert!(first.contains("sentry.sdk") || second.contains("sentry.sdk"));
    assert!(first.contains("isocurrencies") || second.contains("isocurrencies"));
    // Both slots are busy; a third archive must not start.
    assert!(
        timeout(Duration::from_millis(100), received.recv())
            .await
            .is_err()
    );
    fail.add_permits(1);
    // A failed job must not drop the other active write or return early.
    assert!(
        timeout(Duration::from_millis(200), &mut batch)
            .await
            .is_err()
    );
    finish.add_permits(1);
    let result = timeout(Duration::from_secs(5), batch).await??;
    assert!(matches!(result, Err(Error::Incomplete(_))), "{result:?}");
    assert_eq!(
        received.recv().await.unwrap(),
        "PUT packages/source/isocurrencies/0.1.0/DESCRIPTION"
    );
    // No pending archive, index publication, or lock release follows the failure.
    assert!(received.try_recv().is_err());
    server.abort();
    Ok(())
    }).await
}
