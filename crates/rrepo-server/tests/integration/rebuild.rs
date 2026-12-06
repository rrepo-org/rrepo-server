use crate::data::SOURCES;
use crate::support::{Backend, Fixture as Repository, TestResult, fixture_bytes};
use r_packages::Packages;
use reqwest::StatusCode;

impl Repository {
    async fn assert_serves(&self, expected: &[&str], file: &str, sha256: &str) -> TestResult {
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
        let url = format!("{base}/src/contrib/{file}");
        let bytes = http
            .get(&url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        assert_eq!(bytes.as_ref(), fixture_bytes(file, sha256)?);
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
    for &(file, sha256, key, _) in SOURCES {
        repo.storage_client
            .write(key, fixture_bytes(file, sha256)?, "application/gzip")
            .await?;
    }
    let (file, sha256, _, _) = SOURCES[0];
    repo.assert_serves(&[], file, sha256).await?;
    repo.rebuild(false, false).await?;
    repo.rebuild(true, true).await?;
    let expected = [
        "azidentity 1.1.0",
        "azidentity 1.2.0",
        "isocurrencies 0.1.0",
        "sentry.sdk 0.1.1",
    ];
    repo.assert_serves(&expected, file, sha256).await?;
    repo.assert_serves(&expected, file, sha256).await?;
    check_repair(repo).await?;
    check_bucket_changes(repo).await?;
    check_partial_full_rebuild(repo).await?;
    Ok(())
}

async fn check_partial_full_rebuild(repo: &Repository) -> TestResult {
    let (_, _, _, description_key) = SOURCES[2];
    let description = repo.read(description_key).await?;
    let index = repo.read("indexes/source/PACKAGES").await?;
    repo.delete(description_key).await?;
    // This sorts after the valid packages: their sidecars must be published before it fails.
    let invalid_key = "packages/source/zzbroken/1.0/zzbroken_1.0.tar.gz";
    repo.storage_client
        .write(invalid_key, b"invalid archive".to_vec(), "application/gzip")
        .await?;
    let output = repo.command().args(["rebuild", "--full"]).output().await?;
    assert!(!output.status.success());
    assert_eq!(repo.read(description_key).await?, description);
    assert_eq!(repo.read("indexes/source/PACKAGES").await?, index);
    assert!(
        rrepo_server::repository::lock::owner(&repo.storage_client)
            .await?
            .is_none()
    );
    repo.delete(invalid_key).await?;
    Ok(())
}

async fn check_repair(repo: &Repository) -> TestResult {
    let before = repo.snapshot().await?;
    repo.delete("indexes/source/PACKAGES").await?;
    repo.delete("indexes/source/PACKAGES.gz").await?;
    repo.rebuild(false, true).await?;
    let after = repo.snapshot().await?;
    for &(_, _, _, key) in SOURCES {
        assert_eq!(before[key], after[key]);
    }
    let (_, _, _, key) = SOURCES[0];
    let original = repo.read(key).await?;
    repo.delete(key).await?;
    let index = repo.read("indexes/source/PACKAGES").await?;
    repo.rebuild(false, false).await?;
    assert_eq!(index, repo.read("indexes/source/PACKAGES").await?);
    repo.rebuild(true, true).await?;
    assert_eq!(original, repo.read(key).await?);
    repo.storage_client
        .write(key, b"invalid DESCRIPTION".to_vec(), "text/plain")
        .await?;
    repo.rebuild(true, true).await?;
    assert_eq!(original, repo.read(key).await?);
    Ok(())
}

async fn check_bucket_changes(repo: &Repository) -> TestResult {
    let (file, sha256, key, description_key) = SOURCES[2];
    let (served_file, served_sha256, _, _) = SOURCES[0];
    repo.delete(key).await?;
    // Its orphaned description must not remain in the index.
    repo.rebuild(false, true).await?;
    repo.assert_serves(
        &[
            "azidentity 1.2.0",
            "isocurrencies 0.1.0",
            "sentry.sdk 0.1.1",
        ],
        served_file,
        served_sha256,
    )
    .await?;
    repo.delete(description_key).await?;
    repo.storage_client
        .write(key, fixture_bytes(file, sha256)?, "application/gzip")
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
        served_file,
        served_sha256,
    )
    .await?;
    Ok(())
}
