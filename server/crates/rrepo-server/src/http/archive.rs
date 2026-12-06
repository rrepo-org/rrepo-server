use crate::storage::Storage;
use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::get,
};

use super::{ReadError, blob_response};
use crate::repository::{Platform, RSeries, Target};

pub(super) fn routes() -> Router<Storage> {
    Router::new()
        .route("/src/contrib/{archive}", get(source))
        .route("/bin/windows/contrib/{r_series}/{archive}", get(windows))
        .route(
            "/bin/macosx/{platform}/contrib/{r_series}/{archive}",
            get(macos),
        )
        .route(
            "/bin/linux/{platform}/{r_series}/src/contrib/{archive}",
            get(linux),
        )
}

async fn source(
    State(container): State<Storage>,
    Path(filename): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    archive(&container, Target::Source, &filename, method).await
}

async fn windows(
    State(container): State<Storage>,
    Path((series, filename)): Path<(String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Windows {
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&container, target, &filename, method).await
}

async fn macos(
    State(container): State<Storage>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Macos {
        platform: Platform::parse(&platform).ok_or(ReadError::NotFound)?,
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&container, target, &filename, method).await
}

async fn linux(
    State(container): State<Storage>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::Linux {
        platform: Platform::parse(&platform).ok_or(ReadError::NotFound)?,
        r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
    };
    archive(&container, target, &filename, method).await
}

async fn archive(
    container: &Storage,
    target: Target,
    filename: &str,
    method: Method,
) -> Result<Response, ReadError> {
    let key = target.archive_key(filename).ok_or(ReadError::NotFound)?;
    blob_response(container, &key, method).await
}
