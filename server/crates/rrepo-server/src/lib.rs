//! Minimal read-only HTTP access to an Azure blob container.

pub mod repository;

use std::num::NonZeroU32;

use axum::{
    Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use azure_core::{error::ErrorKind, prelude::IfMatchCondition};
use azure_storage_blobs::prelude::ContainerClient;
use futures_util::TryStreamExt;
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
    let mut request = container.list_blobs();
    if let Some(limit) = query.limit {
        if limit.get() > 5000 {
            return Err(ReadError::InvalidLimit);
        }
        request = request.max_results(limit);
    }
    if let Some(prefix) = query.prefix {
        request = request.prefix(prefix);
    }
    if let Some(marker) = query.marker {
        request = request.marker(marker);
    }
    let page = request
        .into_stream()
        .try_next()
        .await?
        .ok_or(ReadError::MissingPage)?;
    Ok(Json(BlobListing {
        blobs: page
            .blobs
            .blobs()
            .map(|blob| BlobEntry {
                name: blob.name.clone(),
                size: blob.properties.content_length,
            })
            .collect(),
        next_marker: page.next_marker.map(|marker| marker.as_str().to_owned()),
    }))
}

async fn read_blob(
    State(container): State<ContainerClient>,
    Path(key): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    let blob = container.blob_client(key);
    let properties = blob.get_properties().await?.blob.properties;
    let etag = properties.etag.to_string();
    let body = if method == Method::HEAD || properties.content_length == 0 {
        Body::empty()
    } else {
        // Pin every chunk to the version observed by HEAD, avoiding mixed reads.
        let chunks = blob
            .get()
            .chunk_size(1024_u64 * 1024)
            .if_match(IfMatchCondition::Match(etag.clone()))
            .into_stream()
            .map_ok(|page| page.data)
            .try_flatten();
        Body::from_stream(chunks)
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, properties.content_type)
        .header(header::CONTENT_LENGTH, properties.content_length)
        .header(header::ETAG, etag)
        .body(body)?)
}
