use std::error::Error;

use azure_storage::{CloudLocation, StorageCredentials};
use azure_storage_blobs::prelude::{ClientBuilder, ContainerClient};
use reqwest::{Client, Method, StatusCode};
use testcontainers_modules::{
    azurite::{Azurite, BLOB_PORT},
    testcontainers::runners::AsyncRunner,
};
use tokio::net::TcpListener;

type TestResult = Result<(), Box<dyn Error + Send + Sync>>;

#[tokio::test]
async fn reads_azurite_without_exposing_mutations() -> TestResult {
    // The SDK requests CRC64 on small ranged reads; Azurite does not implement it.
    let emulator = Azurite::default().with_loose().start().await?;
    let host = emulator.get_host().await?;
    let port = emulator.get_host_port_ipv4(BLOB_PORT).await?;
    let container = ClientBuilder::with_location(
        CloudLocation::Custom {
            account: "devstoreaccount1".into(),
            uri: format!("http://{host}:{port}/devstoreaccount1"),
        },
        StorageCredentials::emulator(),
    )
    .container_client("read-only-test");
    container.create().await?;
    let payload = vec![42_u8; 2 * 1024 * 1024 + 17];
    seed(&container, &payload).await?;

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let app = rrepo_server::router(container.clone());
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
    });
    let http = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;
    assert_eq!(
        http.get(format!("{base}/healthz")).send().await?.status(),
        StatusCode::OK
    );
    assert_listing_unavailable(&http, &base).await?;
    assert_downloads(&http, &base, &payload).await?;
    assert_read_only(&http, &base).await?;

    // The failed HTTP writes must leave the fixture unchanged.
    assert_eq!(
        container
            .blob_client("packages/source/example/1.0/example_1.0.tar.gz")
            .get_content()
            .await?,
        payload
    );
    assert_eq!(
        container
            .blob_client("packages/source/empty/1.0/empty_1.0.tar.gz")
            .get_properties()
            .await?
            .blob
            .properties
            .content_length,
        0
    );
    let _ = stop.send(());
    server.await??;
    Ok(())
}

async fn seed(container: &ContainerClient, payload: &[u8]) -> TestResult {
    for (name, body) in [
        (
            "indexes/source/PACKAGES",
            b"Package: example\nVersion: 1.0\n".to_vec(),
        ),
        (
            "packages/source/example/1.0/example_1.0.tar.gz",
            payload.to_vec(),
        ),
        ("packages/source/empty/1.0/empty_1.0.tar.gz", Vec::new()),
        ("names/space and % sign.txt", b"special key".to_vec()),
    ] {
        container
            .blob_client(name)
            .put_block_blob(body)
            .content_type("application/octet-stream")
            .await?;
    }
    Ok(())
}

async fn assert_listing_unavailable(http: &Client, base: &str) -> TestResult {
    for path in [
        "blobs",
        "blobs?prefix=packages/&limit=2&marker=test",
        "blobs/packages/source/example/1.0/example_1.0.tar.gz",
    ] {
        for method in [Method::GET, Method::HEAD] {
            assert_eq!(
                http.request(method, format!("{base}/{path}"))
                    .send()
                    .await?
                    .status(),
                StatusCode::NOT_FOUND
            );
        }
    }
    Ok(())
}

async fn assert_downloads(http: &Client, base: &str, payload: &[u8]) -> TestResult {
    let url = format!("{base}/src/contrib/example_1.0.tar.gz");
    let response = http.get(&url).send().await?.error_for_status()?;
    assert_eq!(response.content_length(), Some(payload.len() as u64));
    assert_eq!(
        response.headers()["content-type"],
        "application/octet-stream"
    );
    assert!(response.headers().contains_key("etag"));
    assert_eq!(response.bytes().await?.as_ref(), payload);
    let head = http.head(&url).send().await?.error_for_status()?;
    assert_eq!(head.headers()["content-length"], payload.len().to_string());
    assert!(head.bytes().await?.is_empty());
    assert!(
        http.get(format!("{base}/src/contrib/empty_1.0.tar.gz"))
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?
            .is_empty()
    );
    assert_eq!(
        http.get(format!("{base}/src/contrib/missing_1.0.tar.gz"))
            .send()
            .await?
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        http.get(format!("{base}/blobs/names/space%20and%20%25%20sign.txt"))
            .send()
            .await?
            .status(),
        StatusCode::NOT_FOUND
    );
    Ok(())
}

async fn assert_read_only(http: &Client, base: &str) -> TestResult {
    for path in [
        "src/contrib/empty_1.0.tar.gz",
        "src/contrib/example_1.0.tar.gz",
    ] {
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert_eq!(
                http.request(method, format!("{base}/{path}"))
                    .body("changed")
                    .send()
                    .await?
                    .status(),
                StatusCode::METHOD_NOT_ALLOWED
            );
        }
    }
    Ok(())
}
