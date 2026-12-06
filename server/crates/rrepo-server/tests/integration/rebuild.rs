use crate::support::{Backend, Fixture as Repository, TestResult, fixture_bytes};
use r_packages::Packages;
use reqwest::StatusCode;
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    file: String,
    sha256: String,
}

impl Fixture {
    fn bytes(&self) -> TestResult<Vec<u8>> {
        fixture_bytes(&self.file, &self.sha256)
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

impl Repository {
    async fn assert_serves(&self, expected: &[&str], fixture: &Fixture) -> TestResult {
        let before = self.snapshot().await?;
        let server = self.serve().await?;
        let http = &server.http;
        let base = &server.base;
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
        server.stop().await?;
        assert_eq!(
            before,
            self.snapshot().await?,
            "serving must not mutate storage"
        );
        Ok(())
    }
}

#[tokio::test]
async fn azure() -> TestResult {
    let fixture = Repository::start(Backend::Azure).await?;
    check_rebuild(&fixture).await
}

#[tokio::test]
async fn s3() -> TestResult {
    let fixture = Repository::start(Backend::S3).await?;
    check_rebuild(&fixture).await
}

async fn check_rebuild(repo: &Repository) -> TestResult {
    let fixtures: Vec<Fixture> = serde_json::from_str(include_str!("../fixtures/manifest.json"))?;
    for fixture in &fixtures {
        repo.storage
            .write(&fixture.key(), fixture.bytes()?, "application/gzip")
            .await?;
    }
    repo.assert_serves(&[], &fixtures[0]).await?;
    repo.rebuild(false, false).await?;
    repo.rebuild(true, true).await?;
    let expected = [
        "azidentity 1.1.0",
        "azidentity 1.2.0",
        "isocurrencies 0.1.0",
        "sentry.sdk 0.1.1",
    ];
    repo.assert_serves(&expected, &fixtures[0]).await?;
    repo.assert_serves(&expected, &fixtures[0]).await?;
    check_repair(repo, &fixtures).await?;
    check_bucket_changes(repo, &fixtures).await?;
    Ok(())
}

async fn check_repair(repo: &Repository, fixtures: &[Fixture]) -> TestResult {
    let before = repo.snapshot().await?;
    repo.delete("indexes/source/PACKAGES").await?;
    repo.delete("indexes/source/PACKAGES.gz").await?;
    repo.rebuild(false, true).await?;
    let after = repo.snapshot().await?;
    for fixture in fixtures {
        assert_eq!(
            before[&fixture.description_key()],
            after[&fixture.description_key()]
        );
    }
    let key = fixtures[0].description_key();
    let original = repo.read(&key).await?;
    repo.delete(&key).await?;
    let index = repo.read("indexes/source/PACKAGES").await?;
    repo.rebuild(false, false).await?;
    assert_eq!(index, repo.read("indexes/source/PACKAGES").await?);
    repo.rebuild(true, true).await?;
    assert_eq!(original, repo.read(&key).await?);
    repo.storage
        .write(&key, b"invalid DESCRIPTION".to_vec(), "text/plain")
        .await?;
    repo.rebuild(true, true).await?;
    assert_eq!(original, repo.read(&key).await?);
    Ok(())
}

async fn check_bucket_changes(repo: &Repository, fixtures: &[Fixture]) -> TestResult {
    let fixture = &fixtures[2];
    repo.delete(&fixture.key()).await?;
    // Its orphaned description must not remain in the index.
    repo.rebuild(false, true).await?;
    repo.assert_serves(
        &[
            "azidentity 1.2.0",
            "isocurrencies 0.1.0",
            "sentry.sdk 0.1.1",
        ],
        &fixtures[0],
    )
    .await?;
    repo.delete(&fixture.description_key()).await?;
    repo.storage
        .write(&fixture.key(), fixture.bytes()?, "application/gzip")
        .await?;
    repo.rebuild(false, false).await?;
    repo.rebuild(true, true).await?;
    repo.assert_serves(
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
