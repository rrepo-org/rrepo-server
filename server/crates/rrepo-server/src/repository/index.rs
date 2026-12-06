use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use r_description::Description;
use r_packages::{PackageRecord, Packages};

use super::{RebuildError, invalid, layout::Artifact};

pub(super) fn record(artifact: &Artifact, bytes: &[u8]) -> Result<PackageRecord, RebuildError> {
    let text = std::str::from_utf8(bytes).map_err(|e| invalid(&artifact.key, e))?;
    let description = Description::parse(text);
    let record = PackageRecord::try_from(description).map_err(|e| invalid(&artifact.key, e))?;
    let validation = Packages::parse(text).validate();
    if let Some(finding) = validation.first() {
        return Err(invalid(&artifact.key, finding));
    }
    if record
        .package()
        .as_ref()
        .map(r_description::ValueText::as_str)
        != Some(artifact.package.as_str())
        || record
            .version()
            .as_ref()
            .map(r_description::ValueText::as_str)
            != Some(artifact.version.as_str())
    {
        return Err(invalid(
            &artifact.key,
            "DESCRIPTION identity disagrees with archive path",
        ));
    }
    if record.built().is_some() {
        return Err(invalid(
            &artifact.key,
            "binary package found in source repository",
        ));
    }
    let mut builder = PackageRecord::builder(&artifact.package, &artifact.version)
        .map_err(|e| invalid(&artifact.key, e))?;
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
    ] {
        if let Some(value) = record.field(field) {
            builder = builder
                .field(field, value.as_str())
                .map_err(|e| invalid(&artifact.key, e))?;
        }
    }
    Ok(builder
        .field("File", &artifact.filename)
        .map_err(|e| invalid(&artifact.key, e))?
        .build())
}

pub(super) fn render(records: Vec<PackageRecord>) -> Result<(String, Vec<u8>), std::io::Error> {
    let mut text = Packages::from_records(records).to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(text.as_bytes())?;
    let compressed = encoder.finish()?;
    Ok((text, compressed))
}
