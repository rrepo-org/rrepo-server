//! Explicit repository routes backed by shared read-only downloads.

mod binary;
mod download;
mod index;
mod source;

use axum::{Router, http::StatusCode, routing::get};
use azure_storage_blobs::prelude::ContainerClient;

use crate::repository::{BinaryKind, IndexFormat};

/// Builds source, binary, and index routes for an existing container.
/// All repository routes support GET and HEAD. No raw blob route is exposed.
pub fn router(container: ContainerClient) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::OK }))
        .route("/src/contrib/PACKAGES", index::source(IndexFormat::Plain))
        .route("/src/contrib/PACKAGES.gz", index::source(IndexFormat::Gzip))
        .route("/src/contrib/{archive}", get(source::archive))
        .route(
            "/bin/windows/contrib/{r_series}/PACKAGES",
            index::windows(IndexFormat::Plain),
        )
        .route(
            "/bin/windows/contrib/{r_series}/PACKAGES.gz",
            index::windows(IndexFormat::Gzip),
        )
        .route(
            "/bin/windows/contrib/{r_series}/{archive}",
            get(binary::windows),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/PACKAGES",
            index::platform(BinaryKind::Macos, IndexFormat::Plain),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/PACKAGES.gz",
            index::platform(BinaryKind::Macos, IndexFormat::Gzip),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/{archive}",
            get(binary::macos),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES",
            index::platform(BinaryKind::Linux, IndexFormat::Plain),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES.gz",
            index::platform(BinaryKind::Linux, IndexFormat::Gzip),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/{archive}",
            get(binary::linux),
        )
        .with_state(container)
}
