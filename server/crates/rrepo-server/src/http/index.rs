use crate::storage::Storage;
use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::{MethodRouter, get},
};

use super::{ReadError, blob_response};
use crate::repository::{IndexFormat, Platform, RSeries, Target};

pub(super) fn routes() -> Router<Storage> {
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
            "/bin/linux/{platform}/{r_series}/src/contrib/PACKAGES",
            platform(
                |platform, r_series| Target::Linux { platform, r_series },
                IndexFormat::Plain,
            ),
        )
        .route(
            "/bin/linux/{platform}/{r_series}/src/contrib/PACKAGES.gz",
            platform(
                |platform, r_series| Target::Linux { platform, r_series },
                IndexFormat::Gzip,
            ),
        )
}

fn source(format: IndexFormat) -> MethodRouter<Storage> {
    get(
        move |State(container): State<Storage>, method: Method| async move {
            response(&container, Target::Source, format, method).await
        },
    )
}

fn windows(format: IndexFormat) -> MethodRouter<Storage> {
    get(
        move |State(container): State<Storage>, Path(series): Path<String>, method: Method| async move {
            let target = Target::Windows {
                r_series: RSeries::parse(&series).ok_or(ReadError::NotFound)?,
            };
            response(&container, target, format, method).await
        },
    )
}

fn platform(target: fn(Platform, RSeries) -> Target, format: IndexFormat) -> MethodRouter<Storage> {
    get(
        move |State(container): State<Storage>,
              Path((platform, series)): Path<(String, String)>,
              method: Method| async move {
            let target = target(
                Platform::parse(&platform).ok_or(ReadError::NotFound)?,
                RSeries::parse(&series).ok_or(ReadError::NotFound)?,
            );
            response(&container, target, format, method).await
        },
    )
}

async fn response(
    container: &Storage,
    target: Target,
    format: IndexFormat,
    method: Method,
) -> Result<Response, ReadError> {
    blob_response(container, &target.index_key(format), method).await
}
