//! Package-version selection across source and binary targets.

use super::{Error, layout::Artifact, rebuild};
use crate::storage::StorageClient;
use r_metadata::Version;
use std::collections::BTreeSet;

/// Lists package/version pairs for interactive selection without acquiring a lock.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn choices(storage_client: &StorageClient) -> Result<Vec<(String, Version)>, Error> {
    Ok(rebuild::inventory_all(storage_client)
        .await?
        .into_values()
        .flatten()
        .map(|artifact| (artifact.package().to_owned(), artifact.version().clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

/// Selects all archives matching the requested package versions.
/// Call under the writer lock when preparing a deletion.
///
/// # Errors
/// Returns storage failures and invalid repository paths.
pub async fn select(
    storage_client: &StorageClient,
    packages: &[(String, Version)],
) -> Result<Vec<Artifact>, Error> {
    Ok(rebuild::inventory_all(storage_client)
        .await?
        .into_values()
        .flatten()
        .filter(|artifact| {
            packages.iter().any(|(package, version)| {
                artifact.package() == package && artifact.version() == version
            })
        })
        .collect())
}
