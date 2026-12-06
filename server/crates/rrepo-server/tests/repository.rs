use std::{collections::BTreeMap, error::Error, path::PathBuf, process::Stdio, time::Duration};

use azure_storage::{
    CloudLocation, StorageCredentials,
    clients::{EMULATOR_ACCOUNT, EMULATOR_ACCOUNT_KEY},
};
use azure_storage_blobs::prelude::{ClientBuilder, ContainerClient};
use futures_util::TryStreamExt;
use r_packages::Packages;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use testcontainers_modules::{
    azurite::{Azurite, BLOB_PORT},
    testcontainers::runners::AsyncRunner,
};
use tokio::process::Command;

type TestResult<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Deserialize)]
struct Fixture {
    file: String,
    sha256: String,
}

impl Fixture {
    fn bytes(&self) -> TestResult<Vec<u8>> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(&self.file);
        let bytes = std::fs::read(path)?;
        assert_eq!(format!("{:x}", Sha256::digest(&bytes)), self.sha256);
        Ok(bytes)
    }

    fn key(&self) -> String {
        let (package, version) = self
            .file
            .strip_suffix(".tar.gz")
            .unwrap()
            .split_once('_')
            .unwrap();
        format!("packages/source/{package}/{version}/{}", self.file)
    }

    fn description_key(&self) -> String {
        let key = self.key();
        format!("{}/DESCRIPTION", key.rsplit_once('/').unwrap().0)
    }
}

struct Repository {
    endpoint: String,
    container: ContainerClient,
}

impl Repository {
    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rrepo-server"));
        command
            .env("RREPO_BLOB_ENDPOINT", &self.endpoint)
            .env("RREPO_CONTAINER", "repository-test")
            .env("RREPO_STORAGE_ACCOUNT", EMULATOR_ACCOUNT)
            .env("RREPO_STORAGE_KEY", EMULATOR_ACCOUNT_KEY)
            .env("RUST_LOG", "rrepo_server=info")
            .kill_on_drop(true);
        command
    }

    async fn rebuild(&self, full: bool, success: bool) -> TestResult {
        let mut command = self.command();
        command.arg("rebuild");
        if full {
            command.arg("--full");
        }
        let output = tokio::time::timeout(Duration::from_secs(60), command.output()).await??;
        assert_eq!(
            output.status.success(),
            success,
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !success {
            assert!(String::from_utf8_lossy(&output.stdout).contains("rebuild --full"));
        }
        Ok(())
    }

    async fn snapshot(&self) -> TestResult<BTreeMap<String, String>> {
        let mut snapshot = BTreeMap::new();
        let mut pages = self.container.list_blobs().into_stream();
        while let Some(page) = pages.try_next().await? {
            for blob in page.blobs.blobs() {
                snapshot.insert(blob.name.clone(), blob.properties.etag.to_string());
            }
        }
        Ok(snapshot)
    }

    async fn serve(&self, expected: &[&str], fixture: &Fixture) -> TestResult {
        let before = self.snapshot().await?;
        let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = socket.local_addr()?;
        drop(socket);
        let mut child = self
            .command()
            .env("RREPO_LISTEN", address.to_string())
            .stdout(Stdio::null())
            .spawn()?;
        let http = Client::builder().timeout(Duration::from_secs(10)).build()?;
        let base = format!("http://{address}");
        let mut ready = false;
        for _ in 0..100 {
            assert!(
                child.try_wait()?.is_none(),
                "server exited before readiness"
            );
            if http
                .get(format!("{base}/healthz"))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(ready, "server failed to start");
        let response = http
            .get(format!("{base}/src/contrib/PACKAGES"))
            .send()
            .await?;
        if expected.is_empty() {
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
        } else {
            let text = response.error_for_status()?.text().await?;
            let packages = Packages::parse(&text);
            assert!(packages.validate().is_empty());
            let identities: Vec<_> = packages
                .records()
                .map(|r| format!("{} {}", r.package().unwrap(), r.version().unwrap()))
                .collect();
            assert_eq!(identities, expected);
            for record in packages.records() {
                assert!(record.file().is_some());
                if record.package().unwrap().as_str() == "sentry.sdk" {
                    assert!(record.imports().is_some());
                }
            }
            let compressed = http
                .get(format!("{base}/src/contrib/PACKAGES.gz"))
                .send()
                .await?
                .error_for_status()?
                .bytes()
                .await?;
            let mut decoded = String::new();
            std::io::Read::read_to_string(
                &mut flate2::read::GzDecoder::new(compressed.as_ref()),
                &mut decoded,
            )?;
            assert_eq!(decoded, text);
        }
        let url = format!("{base}/src/contrib/{}", fixture.file);
        let bytes = http
            .get(&url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        assert_eq!(bytes.as_ref(), fixture.bytes()?);
        assert_eq!(http.head(&url).send().await?.status(), StatusCode::OK);
        assert_eq!(
            http.put(&url).send().await?.status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
        assert_eq!(
            http.get(format!("{base}/src/contrib/nope.tar.gz"))
                .send()
                .await?
                .status(),
            StatusCode::NOT_FOUND
        );
        child.kill().await?;
        child.wait().await?;
        assert_eq!(
            before,
            self.snapshot().await?,
            "serving must not mutate storage"
        );
        Ok(())
    }
}

#[tokio::test]
async fn reconstructs_real_packages_explicitly_and_serves_without_startup_writes() -> TestResult {
    // CRC64 request headers emitted by the SDK are unsupported in Azurite strict mode.
    let emulator = Azurite::default().with_loose().start().await?;
    let endpoint = format!(
        "http://{}:{}/devstoreaccount1",
        emulator.get_host().await?,
        emulator.get_host_port_ipv4(BLOB_PORT).await?
    );
    let container = ClientBuilder::with_location(
        CloudLocation::Custom {
            account: EMULATOR_ACCOUNT.into(),
            uri: endpoint.clone(),
        },
        StorageCredentials::emulator(),
    )
    .container_client("repository-test");
    container.create().await?;
    let repo = Repository {
        endpoint,
        container,
    };
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("fixtures/manifest.json"))?;
    for fixture in &fixtures {
        repo.container
            .blob_client(fixture.key())
            .put_block_blob(fixture.bytes()?)
            .content_type("application/gzip")
            .await?;
    }
    repo.serve(&[], &fixtures[0]).await?;
    repo.rebuild(false, false).await?;
    repo.rebuild(true, true).await?;
    let expected = [
        "azidentity 1.1.0",
        "azidentity 1.2.0",
        "isocurrencies 0.1.0",
        "sentry.sdk 0.1.1",
    ];
    repo.serve(&expected, &fixtures[0]).await?;
    repo.serve(&expected, &fixtures[0]).await?;
    check_repair(&repo, &fixtures).await?;
    check_bucket_changes(&repo, &fixtures).await?;
    Ok(())
}

async fn check_repair(repo: &Repository, fixtures: &[Fixture]) -> TestResult {
    let before = repo.snapshot().await?;
    repo.container
        .blob_client("indexes/source/PACKAGES")
        .delete()
        .await?;
    repo.container
        .blob_client("indexes/source/PACKAGES.gz")
        .delete()
        .await?;
    repo.rebuild(false, true).await?;
    let after = repo.snapshot().await?;
    for fixture in fixtures {
        assert_eq!(
            before[&fixture.description_key()],
            after[&fixture.description_key()]
        );
    }
    let key = fixtures[0].description_key();
    let original = repo.container.blob_client(&key).get_content().await?;
    repo.container.blob_client(&key).delete().await?;
    let index = repo
        .container
        .blob_client("indexes/source/PACKAGES")
        .get_content()
        .await?;
    repo.rebuild(false, false).await?;
    assert_eq!(
        index,
        repo.container
            .blob_client("indexes/source/PACKAGES")
            .get_content()
            .await?
    );
    repo.rebuild(true, true).await?;
    assert_eq!(
        original,
        repo.container.blob_client(&key).get_content().await?
    );
    repo.container
        .blob_client(&key)
        .put_block_blob("invalid DESCRIPTION")
        .await?;
    repo.rebuild(true, true).await?;
    assert_eq!(
        original,
        repo.container.blob_client(&key).get_content().await?
    );
    Ok(())
}

async fn check_bucket_changes(repo: &Repository, fixtures: &[Fixture]) -> TestResult {
    let fixture = &fixtures[2];
    repo.container.blob_client(fixture.key()).delete().await?;
    // Its orphaned description must not remain in the index.
    repo.rebuild(false, true).await?;
    repo.serve(
        &[
            "azidentity 1.2.0",
            "isocurrencies 0.1.0",
            "sentry.sdk 0.1.1",
        ],
        &fixtures[0],
    )
    .await?;
    repo.container
        .blob_client(fixture.description_key())
        .delete()
        .await?;
    repo.container
        .blob_client(fixture.key())
        .put_block_blob(fixture.bytes()?)
        .await?;
    repo.rebuild(false, false).await?;
    repo.rebuild(true, true).await?;
    repo.serve(
        &[
            "azidentity 1.1.0",
            "azidentity 1.2.0",
            "isocurrencies 0.1.0",
            "sentry.sdk 0.1.1",
        ],
        &fixtures[0],
    )
    .await?;
    Ok(())
}
