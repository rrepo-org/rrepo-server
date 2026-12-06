use crate::storage::StorageClient;
use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::{MethodRouter, get},
};

use super::{ReadError, blob_response};
use crate::repository::{IndexFormat, Platform, RSeries, Target};

pub(super) fn routes() -> Router<StorageClient> {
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
            platform(
                |platform, r_series| Target::Macos { platform, r_series },
                IndexFormat::Plain,
            ),
        )
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/PACKAGES.gz",
            platform(
                |platform, r_series| Target::Macos { platform, r_series },
                IndexFormat::Gzip,
            ),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES",
            platform(
                |platform, r_series| Target::Linux { platform, r_series },
                IndexFormat::Plain,
            ),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/PACKAGES.gz",
            platform(
                |platform, r_series| Target::Linux { platform, r_series },
                IndexFormat::Gzip,
            ),
        )
}

fn source(format: IndexFormat) -> MethodRouter<StorageClient> {
    get(
        move |State(storage_client): State<StorageClient>, method: Method| async move {
            response(&storage_client, Target::Source, format, method).await
        },
    )
}

fn windows(format: IndexFormat) -> MethodRouter<StorageClient> {
    get(
        move |State(storage_client): State<StorageClient>,
              Path(series): Path<String>,
              method: Method| async move {
            let target = Target::Windows {
                r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
            };
            response(&storage_client, target, format, method).await
        },
    )
}

fn platform(
    target: fn(Platform, RSeries) -> Target,
    format: IndexFormat,
) -> MethodRouter<StorageClient> {
    get(
        move |State(storage_client): State<StorageClient>,
              Path((platform, series)): Path<(String, String)>,
              method: Method| async move {
            let target = target(
                Platform::parse(&platform).ok_or(ReadError::NotFound)?,
                RSeries::parse(&series).ok_or(ReadError::NotFound)?,
            );
            response(&storage_client, target, format, method).await
        },
    )
}

async fn response(
    storage_client: &StorageClient,
    target: Target,
    format: IndexFormat,
    method: Method,
) -> Result<Response, ReadError> {
    blob_response(storage_client, &target.index_key(format), method).await
}
