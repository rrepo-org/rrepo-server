//! Bucket operations shared by HTTP serving and repository reconstruction.

mod azure;
mod credential;
mod s3;

use std::{num::NonZeroUsize, pin::Pin, sync::Arc};

use tokio::sync::Semaphore;

use bytes::Bytes;
use futures_util::{Stream, TryStreamExt};

pub use azure::azure_client;
pub use s3::s3_client;

/// A configured storage client, bound to one bucket or blob container.
#[derive(Clone)]
pub struct StorageClient {
    backend: Backend,
    concurrency: NonZeroUsize,
    permits: Arc<Semaphore>,
}

/// Provider-specific SDK client and bucket.
#[derive(Clone)]
pub enum Backend {
    /// Azure Blob Storage.
    Azure(Arc<azure_storage_blob::BlobContainerClient>),
    /// Amazon S3 or an S3-compatible endpoint.
    S3 {
        client: aws_sdk_s3::Client,
        bucket: String,
    },
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Download = Pin<Box<dyn Stream<Item = Result<Bytes, Error>> + Send>>;

/// Provider-independent object properties.
pub struct Properties {
    pub content_length: u64,
    pub content_type: String,
    pub etag: String,
}

/// A storage failure with its original SDK error preserved.
#[derive(Debug, thiserror::Error)]
#[error("storage request failed: {source}")]
pub struct Error {
    status: Option<u16>,
    #[source]
    source: BoxError,
}

impl Error {
    fn new(source: impl Into<BoxError>) -> Self {
        Self {
            status: None,
            source: source.into(),
        }
    }

    /// Whether the service reported a missing object or bucket.
    #[must_use]
    pub fn is_not_found(&self) -> bool {
        self.status == Some(404)
    }

    pub(crate) fn is_conflict(&self) -> bool {
        matches!(self.status, Some(409 | 412))
    }
}

impl StorageClient {
    /// Binds a backend to a concurrency budget shared by every clone.
    ///
    /// # Panics
    /// Panics if concurrency exceeds Tokio's semaphore capacity.
    #[must_use]
    pub fn new(backend: Backend, concurrency: NonZeroUsize) -> Self {
        Self {
            backend,
            concurrency,
            permits: Arc::new(Semaphore::new(concurrency.get())),
        }
    }

    /// Maximum simultaneous storage operations and rebuild archive jobs.
    #[must_use]
    pub fn concurrency(&self) -> usize {
        self.concurrency.get()
    }

    /// Deletes an object; an already absent object is a successful no-op.
    ///
    /// # Errors
    /// Returns storage errors other than a missing object.
    pub async fn delete(&self, key: &str) -> Result<(), Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        let result = match &self.backend {
            Backend::Azure(client) => azure::delete(client, key).await,
            Backend::S3 { client, bucket } => s3::delete(client, bucket, key).await,
        };
        match result {
            Err(error) if error.is_not_found() => Ok(()),
            result => result,
        }
    }

    /// Creates an object only if no object exists at the key, returning its `ETag`.
    ///
    /// # Errors
    /// Returns a conflict if occupied, or the backend's write failure.
    pub async fn create_if_absent(&self, key: &str, bytes: Vec<u8>) -> Result<String, Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::create_if_absent(client, key, bytes).await,
            Backend::S3 { client, bucket } => {
                s3::create_if_absent(client, bucket, key, bytes).await
            }
        }
    }

    /// Deletes only the object version identified by the supplied `ETag`.
    ///
    /// # Errors
    /// Returns a conflict if the object changed, or the backend's delete failure.
    pub async fn delete_if_matches(&self, key: &str, etag: &str) -> Result<(), Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::delete_if_matches(client, key, etag).await,
            Backend::S3 { client, bucket } => {
                s3::delete_if_matches(client, bucket, key, etag).await
            }
        }
    }

    /// Checks access without creating or changing the bucket.
    ///
    /// # Errors
    /// Returns the backend's connection or authorization error.
    pub async fn check_access(&self) -> Result<(), Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::check_access(client).await,
            Backend::S3 { client, bucket } => s3::check_access(client, bucket).await,
        }
    }

    /// Lists all object keys under a prefix, following pagination.
    ///
    /// # Errors
    /// Returns storage or response decoding failures.
    pub async fn list_keys(&self, prefix: &str) -> Result<Vec<String>, Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::list_keys(client, prefix).await,
            Backend::S3 { client, bucket } => s3::list_keys(client, bucket, prefix).await,
        }
    }

    /// Reads an object's metadata without downloading its contents.
    ///
    /// # Errors
    /// Returns storage failures or missing required response headers.
    pub async fn properties(&self, key: &str) -> Result<Properties, Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::properties(client, key).await,
            Backend::S3 { client, bucket } => s3::properties(client, bucket, key).await,
        }
    }

    pub(crate) async fn download(&self, key: &str, etag: String) -> Result<Download, Error> {
        // Keep the permit until the body reaches EOF or is dropped.
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(Error::new)?;
        let stream = match &self.backend {
            Backend::Azure(client) => azure::download(client, key, etag).await?,
            Backend::S3 { client, bucket } => s3::download(client, bucket, key, etag).await?,
        };
        Ok(Box::pin(futures_util::stream::try_unfold(
            (stream, permit),
            |(mut stream, permit)| async move {
                stream
                    .try_next()
                    .await
                    .map(|item| item.map(|bytes| (bytes, (stream, permit))))
            },
        )))
    }

    /// Reads an object into memory with a size bound.
    ///
    /// # Errors
    /// Returns storage errors or rejects objects exceeding the limit.
    pub async fn read_bounded(&self, key: &str, limit: u64) -> Result<Vec<u8>, ReadError> {
        self.read_bounded_with_progress(key, limit, None).await
    }

    /// Reads a bounded object, reporting bytes received and the total size.
    ///
    /// # Errors
    /// Returns storage errors or rejects objects exceeding the limit.
    pub async fn read_bounded_with_progress(
        &self,
        key: &str,
        limit: u64,
        progress: Option<&dyn Fn(u64, u64)>,
    ) -> Result<Vec<u8>, ReadError> {
        let properties = self.properties(key).await?;
        if properties.content_length > limit {
            return Err(ReadError::TooLarge {
                key: key.to_owned(),
            });
        }
        if let Some(progress) = progress {
            progress(0, properties.content_length);
        }
        let mut bytes = Vec::new();
        if properties.content_length == 0 {
            return Ok(bytes);
        }
        let mut stream = self.download(key, properties.etag).await?;
        while let Some(part) = stream.try_next().await? {
            if bytes.len() as u64 + part.len() as u64 > limit {
                return Err(ReadError::TooLarge {
                    key: key.to_owned(),
                });
            }
            bytes.extend_from_slice(&part);
            if let Some(progress) = progress {
                progress(bytes.len() as u64, properties.content_length);
            }
        }
        Ok(bytes)
    }

    /// Writes a complete object and its content type.
    ///
    /// # Errors
    /// Returns the backend's write failure.
    pub async fn write(&self, key: &str, bytes: Vec<u8>, content_type: &str) -> Result<(), Error> {
        let _permit = self.permits.acquire().await.map_err(Error::new)?;
        match &self.backend {
            Backend::Azure(client) => azure::write(client, key, bytes, content_type).await,
            Backend::S3 { client, bucket } => {
                s3::write(client, bucket, key, bytes, content_type).await
            }
        }
    }
}

/// Failure to read an object within a size bound.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error(transparent)]
    Storage(#[from] Error),
    #[error("{key}: object size limit exceeded")]
    TooLarge { key: String },
}
