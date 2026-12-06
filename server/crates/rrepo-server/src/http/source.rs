use axum::{
    Router,
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::get,
};
use azure_storage_blobs::prelude::ContainerClient;

use super::download::{self, ReadError};
use crate::repository::Target;

pub(super) fn routes() -> Router<ContainerClient> {
    Router::new().route("/src/contrib/{archive}", get(archive))
}

async fn archive(
    State(container): State<ContainerClient>,
    Path(filename): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    let key = Target::Source
        .archive_key(&filename)
        .ok_or(ReadError::NotFound)?;
    download::response(&container, &key, method).await
}
