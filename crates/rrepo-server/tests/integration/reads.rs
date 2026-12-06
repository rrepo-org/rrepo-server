use crate::support::{Backend, Fixture, TestResult};
use reqwest::{Client, Method, StatusCode};

#[tokio::test]
async fn azure() -> TestResult {
    let fixture = Fixture::start(Backend::Azure).await?;
    check_reads(&fixture).await
}

#[tokio::test]
async fn s3() -> TestResult {
    let fixture = Fixture::start(Backend::S3).await?;
    check_reads(&fixture).await
}

async fn check_reads(fixture: &Fixture) -> TestResult {
    let storage_client = &fixture.storage_client;
    let payload = vec![42_u8; 2 * 1024 * 1024 + 17];
    seed(storage_client, &payload).await?;

    let server = fixture.serve().await?;
    let http = &server.http;
    let base = &server.base;
    assert_eq!(
        http.get(format!("{base}/healthz")).send().await?.status(),
        StatusCode::OK
    );
    assert_listing_unavailable(http, base).await?;
    assert_downloads(http, base, &payload).await?;
    assert_read_only(http, base).await?;

    // The failed HTTP writes must leave the fixture unchanged.
    assert_eq!(
        fixture.read("src/contrib/example_1.0.tar.gz").await?,
        payload
    );
    assert_eq!(
        storage_client
            .properties("src/contrib/empty_1.0.tar.gz")
            .await?
            .content_length,
        0
    );
    server.stop().await?;
    Ok(())
}

async fn seed(storage_client: &rrepo_server::storage::StorageClient, payload: &[u8]) -> TestResult {
    for (name, body) in [
        (
            "src/contrib/PACKAGES",
            b"Package: example\nVersion: 1.0\n".to_vec(),
        ),
        ("src/contrib/example_1.0.tar.gz", payload.to_vec()),
        ("src/contrib/empty_1.0.tar.gz", Vec::new()),
        (
            "src/contrib/example_1.0.DESCRIPTION",
            b"Package: example".to_vec(),
        ),
        ("names/space and % sign.txt", b"special key".to_vec()),
    ] {
        storage_client
            .write(name, body, "application/octet-stream")
            .await?;
    }
    Ok(())
}

async fn assert_listing_unavailable(http: &Client, base: &str) -> TestResult {
    for path in [
        "blobs",
        "src/contrib/example_1.0.DESCRIPTION",
        "blobs?prefix=packages/&limit=2&marker=test",
        "blobs/src/contrib/example_1.0.tar.gz",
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
