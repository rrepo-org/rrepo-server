use std::io::Write;

use flate2::{Compression, write::GzEncoder};
use r_metadata::Version;
use r_packages::{PackageRecord, Packages};

use super::{RebuildError, invalid, layout::SourceArtifact};

pub(super) fn record(
    artifact: &SourceArtifact,
    bytes: &[u8],
) -> Result<PackageRecord, RebuildError> {
    let key = artifact.archive_key();
    let packages = Packages::parse_utf8(bytes).map_err(|e| invalid(&key, e))?;
    if packages.len() != 1 {
        return Err(invalid(&key, "DESCRIPTION must contain exactly one record"));
    }
    if let Some(finding) = packages.validate().first() {
        return Err(invalid(&key, finding));
    }
    let record = packages
        .record(0)
        .ok_or_else(|| invalid(&key, "DESCRIPTION is empty"))?;
    let version = record
        .version()
        .ok_or_else(|| invalid(&key, "Version is missing"))?
        .as_str()
        .parse::<Version>()
        .map_err(|e| invalid(&key, e))?;
    if record
        .package()
        .as_ref()
        .map(r_description::ValueText::as_str)
        != Some(artifact.package())
        || &version != artifact.version()
    {
        return Err(invalid(
            &key,
            "DESCRIPTION identity disagrees with archive path",
        ));
    }
    if record.built().is_some() {
        return Err(invalid(&key, "binary package found in source repository"));
    }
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
    ] {
        if let Some(value) = record.field(field) {
            builder = builder
                .field(field, value.as_str())
                .map_err(|e| invalid(&key, e))?;
        }
    }
    Ok(builder
        .field("File", &artifact.filename())
        .map_err(|e| invalid(&key, e))?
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
