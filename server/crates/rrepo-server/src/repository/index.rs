use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use r_description::Description;
use r_packages::{PackageRecord, Packages};

use super::{Error, invalid, layout::Artifact, metadata};

pub(super) fn record(artifact: &Artifact, record: &Description) -> Result<PackageRecord, Error> {
    let key = artifact.archive_key();
    metadata::validate_artifact(artifact, record)?;
    let mut builder = PackageRecord::builder(artifact.package(), artifact.version().as_str())
        .map_err(|e| invalid(&key, e))?;
    for field in [
        "Depends",
        "Imports",
        "LinkingTo",
        "Suggests",
        "Enhances",
        "License",
        "License_is_FOSS",
        "License_restricts_use",
        "OS_type",
        "Archs",
        "NeedsCompilation",
        "Built",
    ] {
        if let Some(value) = record.field(field) {
            builder = builder
                .field(field, value.value().as_str())
                .map_err(|e| invalid(&key, e))?;
        }
    }
    Ok(builder
        .field("File", &artifact.filename())
        .map_err(|e| invalid(&key, e))?
        .build())
}

/// Builds the plain and compressed PACKAGES representations.
///
/// # Errors
/// Returns compression errors.
pub fn render(records: Vec<PackageRecord>) -> Result<(String, Vec<u8>), std::io::Error> {
    let mut text = Packages::from_records(records).to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes())?;
    let compressed = encoder.finish()?;
    Ok((text, compressed))
}
