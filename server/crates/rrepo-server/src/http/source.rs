use axum::{
    extract::{Path, State},
    http::Method,
    response::Response,
};
use azure_storage_blobs::prelude::ContainerClient;

use super::download::{self, ReadError};
use crate::repository::Target;

pub(super) async fn archive(
    State(container): State<ContainerClient>,
    Path(filename): Path<String>,
    method: Method,
) -> Result<Response, ReadError> {
    let key = Target::Source
        .archive_key(&filename)
        .ok_or(ReadError::NotFound)?;
    download::serve(&container, &key, method).await
}
