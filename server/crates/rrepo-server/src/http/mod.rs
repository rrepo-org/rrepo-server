//! Explicit repository routes backed by shared read-only downloads.

mod binary;
mod download;
mod index;
mod source;

use axum::{Router, http::StatusCode, routing::get};
use azure_storage_blobs::prelude::ContainerClient;

/// Builds source, binary, and index routes for an existing container.
/// All repository routes support GET and HEAD. No raw blob route is exposed.
pub fn router(container: ContainerClient) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .merge(source::routes())
        .merge(binary::routes())
        .merge(index::routes())
        .with_state(container)
}
