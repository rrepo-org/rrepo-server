use axum::{
    extract::{Path, State},
    http::Method,
    response::Response,
    routing::{MethodRouter, get},
};
use azure_storage_blobs::prelude::ContainerClient;

use super::download::{self, ReadError};
use crate::repository::{BinaryKind, IndexFormat, Target};

pub(super) fn source(format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>, method: Method| async move {
            serve(&container, Target::Source, format, method).await
        },
    )
}

pub(super) fn windows(format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>,
              Path(series): Path<String>,
              method: Method| async move {
            let target =
                Target::binary(BinaryKind::Windows, None, &series).ok_or(ReadError::NotFound)?;
            serve(&container, target, format, method).await
        },
    )
}

pub(super) fn platform(kind: BinaryKind, format: IndexFormat) -> MethodRouter<ContainerClient> {
    get(
        move |State(container): State<ContainerClient>,
              Path((platform, series)): Path<(String, String)>,
              method: Method| async move {
            let target =
                Target::binary(kind, Some(&platform), &series).ok_or(ReadError::NotFound)?;
            serve(&container, target, format, method).await
        },
    )
}

async fn serve(
    container: &ContainerClient,
    target: Target,
    format: IndexFormat,
    method: Method,
) -> Result<Response, ReadError> {
    download::serve(container, &target.index_key(format), method).await
}
