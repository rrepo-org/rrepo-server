use std::path::Path;

use r_description::{Description, Severity};

use super::{
    Error, invalid,
    layout::{Artifact, Platform, RSeries, Target},
    upload::Hints,
};

pub(super) fn parse(bytes: &[u8], key: &str) -> Result<Description, Error> {
    let description = Description::parse_utf8(bytes).map_err(|error| invalid(key, error))?;
    if let Some(issue) = description
        .validate()
        .issues()
        .iter()
        .find(|issue| issue.severity() == Severity::Error)
    {
        return Err(invalid(key, issue.message()));
    }
    Ok(description)
}

pub(super) fn built(record: &Description) -> Result<Option<(RSeries, String)>, Error> {
    let Some(value) = record.built() else {
        return Ok(None);
    };
    let mut fields = value.as_str().split(';').map(str::trim);
    let version = fields
        .next()
        .unwrap_or_default()
        .strip_prefix("R ")
        .ok_or_else(|| invalid("Built", "expected R version"))?;
    let series = version.split('.').take(2).collect::<Vec<_>>().join(".");
    let series = RSeries::parse(&series).ok_or_else(|| invalid("Built", "invalid R version"))?;
    Ok(Some((series, fields.next().unwrap_or_default().into())))
}

pub(super) fn infer(path: &Path, record: &Description, hints: &Hints) -> Result<Target, Error> {
    let label = path.display().to_string();
    let built = built(record)?;
    let triplet = built.as_ref().map_or("", |(_, value)| value.as_str());
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let detected = if triplet.contains("mingw") || extension == "zip" {
        Some("windows")
    } else if triplet.contains("apple") || extension == "tgz" {
        Some("macos")
    } else if triplet.contains("linux") || label.contains("_R_") {
        Some("linux")
    } else if built.is_none() {
        Some("source")
    } else {
        None
    };
    let kind = hints
        .kind
        .as_deref()
        .or(detected)
        .ok_or_else(|| Error::MissingHint {
            path: label.clone(),
            field: "kind",
        })?;
    if built.is_some() && detected.is_some_and(|detected| detected != kind) {
        return Err(invalid(&label, "--kind disagrees with archive metadata"));
    }
    if kind == "source" {
        return Ok(Target::Source);
    }
    let r_series = built
        .as_ref()
        .map(|(series, _)| series.clone())
        .or_else(|| hints.r_series.as_deref().and_then(RSeries::parse))
        .ok_or_else(|| Error::MissingHint {
            path: label.clone(),
            field: "r-series",
        })?;
    if kind == "windows" {
        if !triplet.is_empty() && !triplet.starts_with("x86_64-") {
            return Err(invalid(
                &label,
                "only Windows x86_64 binaries are supported",
            ));
        }
        return Ok(Target::Windows { r_series });
    }
    let inferred = match kind {
        "macos" => macos_platform(triplet),
        "linux" => linux_directory_hint(path),
        _ => {
            return Err(invalid(
                &label,
                "kind must be source, windows, macos, or linux",
            ));
        }
    };
    let platform =
        inferred
            .or_else(|| hints.platform.clone())
            .ok_or_else(|| Error::MissingHint {
                path: label.clone(),
                field: "platform",
            })?;
    let platform = Platform::parse(&platform).ok_or_else(|| invalid(&label, "invalid platform"))?;
    Ok(if kind == "macos" {
        Target::Macos { platform, r_series }
    } else {
        Target::Linux { platform, r_series }
    })
}

fn macos_platform(triplet: &str) -> Option<String> {
    let (arch, darwin) = triplet.split_once("-apple-darwin")?;
    let arch = match arch {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return None,
    };
    let release = match darwin.split('.').next()? {
        "20" => "big-sur",
        "23" => "sonoma",
        _ => return None,
    };
    Some(format!("{release}-{arch}"))
}

fn linux_directory_hint(path: &Path) -> Option<String> {
    for parent in path.ancestors().skip(1) {
        let name = parent.file_name()?.to_str()?;
        if let Some(platform) = name.strip_prefix("linux-") {
            return Some(platform.into());
        }
    }
    None
}

pub(super) fn validate_target(
    record: &Description,
    target: &Target,
    key: &str,
) -> Result<(), Error> {
    let Some((series, triplet)) = built(record)? else {
        return Ok(());
    };
    let Some(expected) = target.series() else {
        return Err(invalid(key, "binary package found in source repository"));
    };
    if &series != expected {
        return Err(invalid(
            key,
            "Built R series disagrees with repository path",
        ));
    }
    let compatible = match target {
        Target::Source => false,
        Target::Windows { .. } => triplet.is_empty() || triplet.starts_with("x86_64-w64-mingw"),
        Target::Macos { .. } => triplet.is_empty() || triplet.contains("apple"),
        Target::Linux { .. } => triplet.is_empty() || triplet.contains("linux"),
    };
    if !compatible {
        return Err(invalid(
            key,
            "Built platform disagrees with repository path",
        ));
    }
    Ok(())
}

pub(super) fn validate_artifact(artifact: &Artifact, record: &Description) -> Result<(), Error> {
    let key = artifact.archive_key();
    let version = record
        .version_parsed()
        .ok_or_else(|| invalid(&key, "Version is missing"))?
        .map_err(|error| invalid(&key, error))?;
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
    validate_target(record, &artifact.target, &key)?;
    Ok(())
}
