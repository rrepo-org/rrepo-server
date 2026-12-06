//! Cooperative writer lock with explicit manual recovery and no expiry.

use std::time::Duration;

use uuid::Uuid;

use crate::storage::{self, StorageClient};

const KEY: &str = ".rrepo/write-lock";

/// Ownership of one successfully acquired lock version. Dropping it does not unlock.
pub struct WriteLock {
    etag: String,
}

impl WriteLock {
    /// Waits until the writer lock can be created, using exponential backoff and jitter.
    /// Cancelling this future stops waiting; an in-flight create may have succeeded.
    ///
    /// # Errors
    /// Returns storage errors other than acquisition conflicts.
    pub async fn acquire(storage_client: &StorageClient) -> Result<Self, storage::Error> {
        let owner = Uuid::new_v4().to_string();
        let mut ceiling_ms = 100;
        let mut waiting = false;
        loop {
            match storage_client
                .create_if_absent(KEY, owner.as_bytes().to_vec())
                .await
            {
                Ok(etag) => {
                    tracing::info!(%owner, "acquired repository writer lock");
                    return Ok(Self { etag });
                }
                Err(error) if error.is_conflict() => {
                    if !waiting {
                        tracing::info!(
                            "waiting for repository writer lock; cancel to stop waiting"
                        );
                        waiting = true;
                    }
                }
                Err(error) => return Err(error),
            }
            let delay = rand::random_range(0..=ceiling_ms);
            tokio::time::sleep(Duration::from_millis(delay)).await;
            ceiling_ms = (ceiling_ms * 2).min(5_000);
        }
    }

    /// Releases the acquired version without deleting a replacement writer's lock.
    ///
    /// # Errors
    /// Returns a storage failure if deletion fails or ownership has changed.
    pub async fn release(self, storage_client: &StorageClient) -> Result<(), storage::Error> {
        storage_client.delete_if_matches(KEY, &self.etag).await
    }
}

/// Reads the current owner's text without acquiring any lock.
///
/// # Errors
/// Returns storage failures or an oversized lock body.
pub async fn owner(storage_client: &StorageClient) -> Result<Option<String>, storage::ReadError> {
    match storage_client.read_bounded(KEY, 1024).await {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(storage::ReadError::Storage(error)) if error.is_not_found() => Ok(None),
        Err(error) => Err(error),
    }
}

/// Clears whichever lock is present, after the operator has stopped its writer.
/// A replacement created after inspection is not removed.
///
/// # Errors
/// Returns storage failures or a conflict if the inspected lock changed.
pub async fn unlock(storage_client: &StorageClient) -> Result<(), storage::Error> {
    match storage_client.properties(KEY).await {
        Ok(properties) => {
            storage_client
                .delete_if_matches(KEY, &properties.etag)
                .await
        }
        Err(error) if error.is_not_found() => Ok(()),
        Err(error) => Err(error),
    }
}
