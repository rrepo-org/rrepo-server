use axum::{
    body::Body,
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use azure_core::error::ErrorKind;
use azure_storage_blobs::prelude::ContainerClient;

use crate::storage;

#[derive(Debug, thiserror::Error)]
pub(super) enum ReadError {
    #[error("repository file not found")]
    NotFound,
    #[error("blob storage request failed")]
    Storage(#[from] azure_core::Error),
    #[error("invalid blob response headers")]
    Response(#[from] axum::http::Error),
}

impl IntoResponse for ReadError {
    fn into_response(self) -> Response {
        match self {
            Self::NotFound => (StatusCode::NOT_FOUND, self.to_string()).into_response(),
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

pub(super) async fn response(
    container: &ContainerClient,
    key: &str,
    method: Method,
) -> Result<Response, ReadError> {
    let properties = storage::properties(container, key).await?;
    let etag = properties.etag.to_string();
    let body = if method == Method::HEAD || properties.content_length == 0 {
        Body::empty()
    } else {
        Body::from_stream(storage::download(container, key, etag.clone()))
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, properties.content_type)
        .header(header::CONTENT_LENGTH, properties.content_length)
        .header(header::ETAG, etag)
        .body(body)?)
}
