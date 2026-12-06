use std::time::Duration;

use rrepo_server::repository::lock::{self, WriteLock};
use tokio::time::timeout;

use crate::support::{Backend, Fixture, TestResult};

#[tokio::test]
async fn azure() -> TestResult {
    let fixture = Fixture::start(Backend::Azure).await?;
    Box::pin(check_locking(&fixture)).await
}

#[tokio::test]
async fn s3() -> TestResult {
    let fixture = Fixture::start(Backend::S3).await?;
    Box::pin(check_locking(&fixture)).await
}

#[tokio::test]
async fn azure_stale_release() -> TestResult {
    let fixture = Fixture::start(Backend::Azure).await?;
    check_stale_release(&fixture).await
}

#[tokio::test]
#[ignore = "LocalStack 4.5.0 ignores If-Match on DeleteObject; conditional deletion is unverified on S3"]
async fn s3_stale_release() -> TestResult {
    let fixture = Fixture::start(Backend::S3).await?;
    check_stale_release(&fixture).await
}

async fn check_locking(fixture: &Fixture) -> TestResult {
    let storage_client = &fixture.storage_client;
    let first = WriteLock::acquire(storage_client).await?;
    let owner = lock::owner(storage_client).await?.unwrap();
    let pending = WriteLock::acquire(storage_client);
    tokio::pin!(pending);
    assert!(
        timeout(Duration::from_millis(300), &mut pending)
            .await
            .is_err()
    );
    assert_eq!(
        lock::owner(storage_client).await?.as_deref(),
        Some(owner.as_str())
    );
    first.release(storage_client).await?;
    let second = timeout(Duration::from_secs(10), &mut pending).await??;
    assert_ne!(
        lock::owner(storage_client).await?.as_deref(),
        Some(owner.as_str())
    );
    second.release(storage_client).await?;
    assert!(lock::owner(storage_client).await?.is_none());
    check_rebuild_waiting(fixture).await
}

async fn check_stale_release(fixture: &Fixture) -> TestResult {
    let storage_client = &fixture.storage_client;
    let original = WriteLock::acquire(storage_client).await?;
    // Force-unlock requires no owner argument. An old release must not delete its successor.
    let output = fixture.command().arg("unlock").output().await?;
    assert!(output.status.success());
    let replacement = WriteLock::acquire(storage_client).await?;
    let owner = lock::owner(storage_client).await?;
    assert!(original.release(storage_client).await.is_err());
    assert_eq!(lock::owner(storage_client).await?, owner);
    replacement.release(storage_client).await?;
    assert!(lock::owner(storage_client).await?.is_none());
    Ok(())
}

async fn check_rebuild_waiting(fixture: &Fixture) -> TestResult {
    let storage_client = &fixture.storage_client;
    let held = WriteLock::acquire(storage_client).await?;
    let owner = lock::owner(storage_client).await?.unwrap();
    let output = fixture.command().arg("lock").output().await?;
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(&owner));

    // HTTP serves normally even with an abandoned writer lock.
    storage_client
        .write(
            "indexes/source/PACKAGES",
            b"existing index".to_vec(),
            "text/plain",
        )
        .await?;
    let server = fixture.serve().await?;
    assert_eq!(
        server
            .http
            .get(format!("{}/src/contrib/PACKAGES", server.base))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?,
        "existing index"
    );
    server.stop().await?;

    let mut command = fixture.command();
    command.arg("rebuild");
    let mut child = command.spawn()?;
    assert!(timeout(Duration::from_secs(1), child.wait()).await.is_err());
    assert_eq!(
        fixture.read("indexes/source/PACKAGES").await?,
        b"existing index"
    );
    assert_eq!(
        lock::owner(storage_client).await?.as_deref(),
        Some(owner.as_str())
    );
    // Cancelling a waiting process leaves the current owner's lock alone.
    child.kill().await?;
    child.wait().await?;
    assert_eq!(
        lock::owner(storage_client).await?.as_deref(),
        Some(owner.as_str())
    );

    // Simulate an abandoned lock, then recover without supplying its identity.
    drop(held);
    let output = fixture.command().arg("unlock").output().await?;
    assert!(output.status.success());
    fixture.rebuild(false, true).await?;
    assert!(fixture.read("indexes/source/PACKAGES").await?.is_empty());
    assert!(lock::owner(storage_client).await?.is_none());
    lock::unlock(storage_client).await?;
    Ok(())
}
