use crate::storage::StorageClient;
use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::get,
};

use super::{ReadError, blob_response};
use crate::repository::{Platform, RSeries, Target};

pub(super) fn routes() -> Router<StorageClient> {
    Router::new()
        .route("/src/contrib/{archive}", get(source))
        .route("/bin/windows/contrib/{r_series}/{archive}", get(windows))
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/{archive}",
            get(macos),
        )
        .route(
            "/bin/linux/{platform}/contrib/{r_series}/{archive}",
            get(linux),
        )
}

async fn source(
    State(storage_client): State<StorageClient>,
    Path(filename): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    archive(&storage_client, Target::Source, &filename, method).await
}

async fn windows(
    State(storage_client): State<StorageClient>,
    Path((series, filename)): Path<(String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Windows {
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&storage_client, target, &filename, method).await
}

async fn macos(
    State(storage_client): State<StorageClient>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Macos {
        platform: Platform::parse(&platform).ok_or(ReadError::NotFound)?,
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&storage_client, target, &filename, method).await
}

async fn linux(
    State(storage_client): State<StorageClient>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Linux {
        platform: Platform::parse(&platform).ok_or(ReadError::NotFound)?,
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&storage_client, target, &filename, method).await
}

async fn archive(
    storage_client: &StorageClient,
    target: Target,
    filename: &str,
    method: Method,
) -> Result<Response, ReadError> {
    let key = target.archive_key(filename).ok_or(ReadError::NotFound)?;
    blob_response(storage_client, &key, method).await
}
