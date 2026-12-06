use axum::{
    extract::{Path, State},
    http::Method,
    response::Response,
};
use azure_storage_blobs::prelude::ContainerClient;

use super::download::{self, ReadError};
use crate::repository::{BinaryKind, Target};

pub(super) async fn windows(
    State(container): State<ContainerClient>,
    Path((series, filename)): Path<(String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target = Target::binary(BinaryKind::Windows, None, &series).ok_or(ReadError::NotFound)?;
    archive(&container, target, &filename, method).await
}

pub(super) async fn macos(
    State(container): State<ContainerClient>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target =
        Target::binary(BinaryKind::Macos, Some(&platform), &series).ok_or(ReadError::NotFound)?;
    archive(&container, target, &filename, method).await
}

pub(super) async fn linux(
    State(container): State<ContainerClient>,
    Path((platform, series, filename)): Path<(String, String, String)>,
    method: Method,
) -> Result<Response, ReadError> {
    let target =
        Target::binary(BinaryKind::Linux, Some(&platform), &series).ok_or(ReadError::NotFound)?;
    archive(&container, target, &filename, method).await
}

async fn archive(
    container: &ContainerClient,
    target: Target,
    filename: &str,
    method: Method,
) -> Result<Response, ReadError> {
    let key = target.archive_key(filename).ok_or(ReadError::NotFound)?;
    download::serve(container, &key, method).await
}
