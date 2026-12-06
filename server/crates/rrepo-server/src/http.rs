//! Minimal read-only HTTP access to an Azure blob container.

use crate::{repository, storage};

use std::num::NonZeroU32;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use azure_core::error::ErrorKind;
use azure_storage_blobs::prelude::ContainerClient;
use serde::{Deserialize, Serialize};

/// A blob returned by the listing endpoint.
#[derive(Debug, Deserialize, Serialize)]
pub struct BlobEntry {
    /// Full object key within the configured container.
    pub name: String,
    /// Blob length in bytes.
    pub size: u64,
}

/// One page of blob names and an opaque continuation marker.
#[derive(Debug, Deserialize, Serialize)]
pub struct BlobListing {
    /// Objects in this page.
    pub blobs: Vec<BlobEntry>,
    /// Pass this value as `marker` to retrieve the following page.
    pub next_marker: Option<String>,
}

#[derive(Default, Deserialize)]
struct ListQuery {
    prefix: Option<String>,
    marker: Option<String>,
    limit: Option<NonZeroU32>,
}

#[derive(Debug, thiserror::Error)]
enum ReadError {
    #[error("repository file not found")]
    NotFound,
    #[error("blob storage request failed")]
    Storage(#[from] azure_core::Error),
    #[error("list limit must be between 1 and 5000")]
    InvalidLimit,
    #[error("blob storage returned no listing page")]
    MissingPage,
    #[error("invalid blob response headers")]
    Response(#[from] axum::http::Error),
}

impl IntoResponse for ReadError {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound => (StatusCode::NOT_FOUND, self.to_string()).into_response(),
            Self::InvalidLimit => (StatusCode::BAD_REQUEST, self.to_string()).into_response(),
            Self::Storage(ref source)
                if matches!(source.kind(), ErrorKind::HttpResponse { status, .. }
                    if *status == azure_core::StatusCode::NotFound) =>
            {
                (StatusCode::NOT_FOUND, "blob or container not found").into_response()
            }
            _ => {
                // Never return storage diagnostics or credentials to HTTP callers.
                tracing::warn!(error = %self, "read request failed");
                (StatusCode::BAD_GATEWAY, "blob storage request failed").into_response()
            }
        }
    }
}

/// Builds the read-only router for an existing container.
///
/// `GET /blobs` lists objects; `GET` and `HEAD /blobs/{key}` read them.
/// No route creates, updates, or deletes storage objects.
pub fn router(container: ContainerClient) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route("/blobs", get(list_blobs))
        .route("/blobs/{*key}", get(read_blob))
        .route("/src/contrib/{filename}", get(read_source))
        .with_state(container)
}

async fn read_source(
    State(container): State<ContainerClient>,
    Path(filename): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    let key = repository::source_key(&filename).ok_or(ReadError::NotFound)?;
    read_blob(State(container), Path(key), method).await
}

async fn list_blobs(
    State(container): State<ContainerClient>,
    Query(query): Query<ListQuery>,
) -> Result<Json<BlobListing>, ReadError> {
    if query.limit.is_some_and(|limit| limit.get() > 5000) {
        return Err(ReadError::InvalidLimit);
    }
    let page = storage::list_page(&container, query.prefix, query.marker, query.limit)
        .await?
        .ok_or(ReadError::MissingPage)?;
    Ok(Json(BlobListing {
        blobs: page
            .blobs
            .into_iter()
            .map(|blob| BlobEntry {
                name: blob.name,
                size: blob.size,
            })
            .collect(),
        next_marker: page.next_marker,
    }))
}

async fn read_blob(
    State(container): State<ContainerClient>,
    Path(key): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    let properties = storage::properties(&container, &key).await?;
    let etag = properties.etag.to_string();
    let body = if method == Method::HEAD || properties.content_length == 0 {
        Body::empty()
    } else {
        Body::from_stream(storage::download(&container, &key, etag.clone()))
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, properties.content_type)
        .header(header::CONTENT_LENGTH, properties.content_length)
        .header(header::ETAG, etag)
        .body(body)?)
}
