use std::{num::NonZeroUsize, sync::Arc, time::Duration};

use aws_sdk_s3::config::{BehaviorVersion, Credentials, Region};
use axum::{Router, extract::Path, http::StatusCode, response::IntoResponse, routing::get};
use tokio::{
    net::TcpListener,
    sync::{Semaphore, mpsc},
    time::timeout,
};

use super::{Artifact, BTreeMap, Error, IndexFormat, Target, refresh_inventory};
use crate::storage::{Backend, StorageClient};

#[tokio::test]
async fn rebuild_overlaps_targets_publishes_ready_indexes_and_drains_on_failure()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    tokio::task::LocalSet::new().run_until(async {
        let source = Artifact::from_filename(Target::Source, "isocurrencies_0.1.0.tar.gz")?;
        let binary = Artifact::from_filename(Target::Windows { r_series: "4.6".parse()? }, "isocurrencies_0.1.0.zip")?;
        let pending = Artifact::from_filename(Target::Windows { r_series: "4.7".parse()? }, "isocurrencies_0.1.0.zip")?;
        let not_started = Artifact::from_filename(Target::Windows { r_series: "4.8".parse()? }, "isocurrencies_0.1.0.zip")?;
        let pending_key = pending.description_key();
        let source_key = source.description_key();
        let binary_key = binary.description_key();
        let index_key = source.target.index_key(IndexFormat::Gzip);
        let inventory = BTreeMap::from([
            (source.target.clone(), vec![source]),
            (binary.target.clone(), vec![binary]),
            (pending.target.clone(), vec![pending]),
            (not_started.target.clone(), vec![not_started]),
        ]);
        let archive = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/isocurrencies_0.1.0.tar.gz"))?;
        let description = r_archive::package_description(&archive, "isocurrencies")?;
        let length = description.len().to_string();
        let source_ready = Arc::new(Semaphore::new(0));
        let binary_ready = Arc::new(Semaphore::new(0));
        let fail_index = Arc::new(Semaphore::new(0));
        let (events, mut received) = mpsc::unbounded_channel();
        let reads = events.clone();
        let source_gate = source_ready.clone();
        let binary_gate = binary_ready.clone();
        let failure_gate = fail_index.clone();
        let app = Router::new().route("/bucket/{*key}", get(move |Path(key): Path<String>| {
            let events = reads.clone();
            let gate = if key.contains("/source/") { source_gate.clone() } else { binary_gate.clone() };
            let description = description.clone();
            async move {
                events.send(format!("GET {key}")).unwrap();
                gate.acquire().await.unwrap().forget();
                ([("etag", "\"fixture\"")], description)
            }
        }).head(move || {
            let length = length.clone();
            async move { [("content-length", length), ("etag", "\"fixture\"".into())] }
        }).put(move |Path(key): Path<String>| {
            let events = events.clone();
            let gate = failure_gate.clone();
            async move {
                events.send(format!("PUT {key}")).unwrap();
                gate.acquire().await.unwrap().forget();
                (StatusCode::FORBIDDEN, "<Error><Code>AccessDenied</Code><Message>injected index failure</Message></Error>").into_response()
            }
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let endpoint = format!("http://{}", listener.local_addr()?);
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let config = aws_sdk_s3::config::Builder::new()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("us-east-1"))
            .credentials_provider(Credentials::new("test", "test", None, None, "fixture"))
            .endpoint_url(endpoint).force_path_style(true).build();
        let client = StorageClient::new(Backend::S3 {
            client: aws_sdk_s3::Client::from_conf(config), bucket: "bucket".into(),
        }, NonZeroUsize::new(2).unwrap());
        let mut batch = tokio::task::spawn_local(async move {
            refresh_inventory(&client, inventory, false, None).await
        });
        let mut reads = vec![
            timeout(Duration::from_secs(5), received.recv()).await?.unwrap(),
            timeout(Duration::from_secs(5), received.recv()).await?.unwrap(),
        ];
        reads.sort();
        let mut expected = vec![format!("GET {source_key}"), format!("GET {binary_key}")];
        expected.sort();
        assert_eq!(reads, expected, "different targets must overlap");
        assert!(timeout(Duration::from_millis(100), received.recv()).await.is_err(), "third job exceeded the limit");
        source_ready.add_permits(1);
        assert_eq!(timeout(Duration::from_secs(5), received.recv()).await?.unwrap(), format!("PUT {index_key}"), "ready source index must not wait for binary metadata");
        fail_index.add_permits(1);
        assert!(timeout(Duration::from_millis(200), &mut batch).await.is_err(), "failure must drain the active binary job");
        // The freed archive slot admits another binary while the source index
        // publishes. Both admitted reads must drain, including one queued for I/O.
        assert_eq!(timeout(Duration::from_secs(5), received.recv()).await?.unwrap(), format!("GET {pending_key}"));
        binary_ready.add_permits(2);
        let result = timeout(Duration::from_secs(5), batch).await??;
        assert!(matches!(result, Err(Error::Incomplete(_))), "{result:?}");
        assert!(received.try_recv().is_err(), "no pending archive or new index should start after failure");
        server.abort();
        Ok(())
    }).await
}
