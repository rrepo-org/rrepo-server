use std::{collections::BTreeMap, error::Error, io::Write, path::PathBuf};

use azure_storage::{CloudLocation, StorageCredentials};
use azure_storage_blobs::prelude::{ClientBuilder, ContainerClient};
use flate2::{Compression, write::GzEncoder};
use r_packages::{PackageRecord, Packages};
use reqwest::{Client, Method, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use testcontainers_modules::{
    azurite::{Azurite, BLOB_PORT},
    testcontainers::runners::AsyncRunner,
};

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;
type Indexes = BTreeMap<(String, String), Vec<PackageRecord>>;

#[derive(Deserialize)]
struct Fixture {
    file: String,
    description_file: String,
    sha256: String,
    description_sha256: String,
    key: String,
    contrib: String,
    index_prefix: String,
    #[serde(rename = "bundle_entry")]
    filename: String,
}

impl Fixture {
    fn read(path: &str, digest: &str) -> TestResult<Vec<u8>> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(path);
        let bytes = std::fs::read(path)?;
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), digest);
        Ok(bytes)
    }

    fn archive(&self) -> TestResult<Vec<u8>> {
        Self::read(&self.file, &self.sha256)
    }

    fn record(&self) -> TestResult<PackageRecord> {
        let bytes = Self::read(&self.description_file, &self.description_sha256)?;
        let document = Packages::parse(std::str::from_utf8(&bytes)?);
        assert!(document.validate().is_empty());
        assert_eq!(document.len(), 1);
        let description = document.record(0).unwrap();
        Ok(PackageRecord::builder(
            description.package().unwrap().as_str(),
            description.version().unwrap().as_str(),
        )?
        .field("Built", description.built().unwrap().as_str())?
        .field("File", &self.filename)?
        .build())
    }

    fn content_type(&self) -> &'static str {
        if std::path::Path::new(&self.filename)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("zip"))
        {
            "application/zip"
        } else {
            "application/gzip"
        }
    }
}

#[tokio::test]
async fn serves_real_binary_archives_and_explicit_target_indexes() -> TestResult {
    // The Rust SDK's CRC64 range header is unsupported by Azurite strict mode.
    let emulator = Azurite::default().with_loose().start().await?;
    let endpoint = format!(
        "http://{}:{}/devstoreaccount1",
        emulator.get_host().await?,
        emulator.get_host_port_ipv4(BLOB_PORT).await?
    );
    let container = ClientBuilder::with_location(
        CloudLocation::Custom {
            account: "devstoreaccount1".into(),
            uri: endpoint,
        },
        StorageCredentials::emulator(),
    )
    .container_client("binary-routes");
    container.create().await?;
    let fixtures: Vec<Fixture> =
        serde_json::from_str(include_str!("fixtures/binary-manifest.json"))?;
    assert_eq!(fixtures.len(), 17);
    let indexes = seed_archives(&container, &fixtures).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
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
    for (contrib, _) in indexes.keys() {
        assert_eq!(
            http.get(format!("{base}{contrib}/PACKAGES"))
                .send()
                .await?
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    check_indexes(&container, &http, &base, indexes).await?;
    for fixture in &fixtures {
        let bytes = fixture.archive()?;
        let url = format!("{base}{}/{}", fixture.contrib, fixture.filename);
        assert_download(&http, &url, &bytes, fixture.content_type()).await?;
        assert_eq!(
            http.get(format!("{base}/blobs/{}", fixture.key))
                .send()
                .await?
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    check_rejected_paths(&http, &base).await?;
    let _ = stop.send(());
    server.await??;
    Ok(())
}

async fn seed_archives(container: &ContainerClient, fixtures: &[Fixture]) -> TestResult<Indexes> {
    let mut indexes: Indexes = BTreeMap::new();
    for fixture in fixtures {
        container
            .blob_client(&fixture.key)
            .put_block_blob(fixture.archive()?)
            .content_type(fixture.content_type())
            .await?;
        indexes
            .entry((fixture.contrib.clone(), fixture.index_prefix.clone()))
            .or_default()
            .push(fixture.record()?);
    }
    Ok(indexes)
}

async fn check_indexes(
    container: &ContainerClient,
    http: &Client,
    base: &str,
    indexes: Indexes,
) -> TestResult {
    for ((contrib, prefix), records) in indexes {
        // Binary indexes are explicitly seeded by the fixture, not generated by startup.
        let text = Packages::from_records(records).to_string();
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(text.as_bytes())?;
        for (filename, bytes, content_type) in [
            ("PACKAGES", text.into_bytes(), "text/plain; charset=utf-8"),
            ("PACKAGES.gz", encoder.finish()?, "application/gzip"),
        ] {
            container
                .blob_client(format!("{prefix}/{filename}"))
                .put_block_blob(bytes.clone())
                .content_type(content_type)
                .await?;
            assert_download(
                http,
                &format!("{base}{contrib}/{filename}"),
                &bytes,
                content_type,
            )
            .await?;
        }
    }
    Ok(())
}

async fn assert_download(
    http: &Client,
    url: &str,
    expected: &[u8],
    content_type: &str,
) -> TestResult {
    let response = http.get(url).send().await?.error_for_status()?;
    assert_eq!(response.headers()["content-type"], content_type);
    assert_eq!(response.content_length(), Some(expected.len() as u64));
    let etag = response.headers()["etag"].clone();
    assert_eq!(response.bytes().await?.as_ref(), expected);
    let head = http.head(url).send().await?.error_for_status()?;
    assert_eq!(head.headers()["etag"], etag);
    assert_eq!(head.headers()["content-length"], expected.len().to_string());
    assert!(head.bytes().await?.is_empty());
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        assert_eq!(
            http.request(method, url)
                .body("changed")
                .send()
                .await?
                .status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
    }
    Ok(())
}

async fn check_rejected_paths(http: &Client, base: &str) -> TestResult {
    for path in [
        "/blobs",
        "/blobs/indexes/source/PACKAGES",
        "/src/contrib/DESCRIPTION",
        "/src/contrib/sentry.sdk_0.1.1.zip",
        "/bin/windows/contrib/4.5/sentry.sdk_0.1.1.tgz",
        "/bin/windows/contrib/4.5.2/PACKAGES",
        "/bin/windows/contrib/04.5/PACKAGES",
        "/bin/windows/contrib/4%2F5/PACKAGES",
        "/bin/windows/contrib/4.5/missing_1.0.zip",
        "/bin/macosx/big-sur-arm64/contrib/4.5/sentry.sdk_0.1.1.zip",
        "/bin/macosx/big-sur%2Farm64/contrib/4.5/PACKAGES",
        "/bin/linux/ubuntu-24.04-x86_64/contrib/4.5/sentry.sdk_0.1.1.zip",
        "/bin/linux/ubuntu-24.04-x86_64/contrib/4.5/sentry.sdk_0.1.1_R_x86%2Fy.tar.gz",
        "/bin/linux/ubuntu-24.04-x86_64/contrib/4.5/PACKAGES.rds",
    ] {
        assert_eq!(
            http.get(format!("{base}{path}")).send().await?.status(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    Ok(())
}
