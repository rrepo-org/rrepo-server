use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::{MethodRouter, get},
};
use azure_storage_blobs::prelude::ContainerClient;

use super::download::{self, ReadError};
use crate::repository::{BinaryKind, IndexFormat, Target};

pub(super) fn routes() -> Router<ContainerClient> {
    Router::new()
        .route("/src/contrib/PACKAGES", source(IndexFormat::Plain))
        .route("/src/contrib/PACKAGES.gz", source(IndexFormat::Gzip))
        .route(
            "/bin/windows/contrib/{r_series}/PACKAGES",
            windows(IndexFormat::Plain),
        )
        .route(
            "/bin/windows/contrib/{r_series}/PACKAGES.gz",
            windows(IndexFormat::Gzip),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/PACKAGES",
            platform(BinaryKind::Macos, IndexFormat::Plain),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/PACKAGES.gz",
            platform(BinaryKind::Macos, IndexFormat::Gzip),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES",
            platform(BinaryKind::Linux, IndexFormat::Plain),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES.gz",
            platform(BinaryKind::Linux, IndexFormat::Gzip),
        )
}

fn source(format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>, method: Method| async move {
            response(&container, Target::Source, format, method).await
        },
    )
}

fn windows(format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>,
              Path(series): Path<String>,
              method: Method| async move {
            let target =
                Target::binary(BinaryKind::Windows, None, &series).ok_or(ReadError::NotFound)?;
            response(&container, target, format, method).await
        },
    )
}

fn platform(kind: BinaryKind, format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>,
              Path((platform, series)): Path<(String, String)>,
              method: Method| async move {
            let target =
                Target::binary(kind, Some(&platform), &series).ok_or(ReadError::NotFound)?;
            response(&container, target, format, method).await
        },
    )
}

async fn response(
    container: &ContainerClient,
    target: Target,
    format: IndexFormat,
    method: Method,
) -> Result<Response, ReadError> {
    download::response(container, &target.index_key(format), method).await
}
