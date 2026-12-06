use std::path::Path;

use r_description::{Description, Severity};
use target_lexicon::{Aarch64Architecture, Architecture, OperatingSystem, Triple};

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

fn built(record: &Description) -> Result<Option<(RSeries, Option<Triple>)>, Error> {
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
    let triplet = match fields.next().unwrap_or_default() {
        "" => None,
        value => {
            // R uses GNU's MinGW spelling; target-lexicon expects Windows GNU.
            let normalized = value
                .strip_suffix("-w64-mingw32")
                .map(|arch| format!("{arch}-pc-windows-gnu"));
            Some(
                normalized
                    .as_deref()
                    .unwrap_or(value)
                    .parse()
                    .map_err(|error| invalid("Built", error))?,
            )
        }
    };
    Ok(Some((series, triplet)))
}

pub(super) fn infer(path: &Path, record: &Description, hints: &Hints) -> Result<Target, Error> {
    let label = path.display().to_string();
    let built = built(record)?;
    let triplet = built.as_ref().and_then(|(_, value)| value.as_ref());
    let detected = match triplet.map(|triplet| triplet.operating_system) {
        Some(OperatingSystem::Windows) => Some("windows"),
        Some(OperatingSystem::Darwin(_) | OperatingSystem::MacOSX(_)) => Some("macos"),
        Some(OperatingSystem::Linux) => Some("linux"),
        _ => match path.extension().and_then(|value| value.to_str()) {
            Some("zip") => Some("windows"),
            Some("tgz") => Some("macos"),
            _ if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains("_R_")) =>
            {
                Some("linux")
            }
            _ if built.is_none() => Some("source"),
            _ => None,
        },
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
    let r_series = || {
        built
            .as_ref()
            .map(|(series, _)| series.clone())
            .or_else(|| hints.r_series.as_deref().and_then(RSeries::parse))
            .ok_or_else(|| Error::MissingHint {
                path: label.clone(),
                field: "r-series",
            })
    };
    match kind {
        "source" => Ok(Target::Source),
        "windows" => match triplet.map(|triplet| triplet.architecture) {
            None | Some(Architecture::X86_64) => Ok(Target::Windows {
                r_series: r_series()?,
            }),
            _ => Err(invalid(
                &label,
                "only Windows x86_64 binaries are supported",
            )),
        },
        "macos" => Ok(Target::Macos {
            platform: platform_hint(triplet.and_then(macos_platform), hints, &label)?,
            r_series: r_series()?,
        }),
        "linux" => Ok(Target::Linux {
            platform: platform_hint(linux_directory_hint(path), hints, &label)?,
            r_series: r_series()?,
        }),
        _ => Err(invalid(
            &label,
            "kind must be source, windows, macos, or linux",
        )),
    }
}

fn platform_hint(inferred: Option<String>, hints: &Hints, label: &str) -> Result<Platform, Error> {
    let platform =
        inferred
            .or_else(|| hints.platform.clone())
            .ok_or_else(|| Error::MissingHint {
                path: label.into(),
                field: "platform",
            })?;
    Platform::parse(&platform).ok_or_else(|| invalid(label, "invalid platform"))
}

fn macos_platform(triplet: &Triple) -> Option<String> {
    let arch = match triplet.architecture {
        Architecture::Aarch64(Aarch64Architecture::Aarch64) => "arm64",
        Architecture::X86_64 => "x86_64",
        _ => return None,
    };
    let release = match triplet.operating_system {
        OperatingSystem::Darwin(Some(version)) => match version.major {
            20 => "big-sur",
            23 => "sonoma",
            _ => return None,
        },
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
    let Some(triplet) = triplet else {
        return Ok(());
    };
    let compatible = match (target, triplet.operating_system) {
        (Target::Windows { .. }, OperatingSystem::Windows) => {
            triplet.architecture == Architecture::X86_64
        }
        (Target::Macos { .. }, OperatingSystem::Darwin(_) | OperatingSystem::MacOSX(_))
        | (Target::Linux { .. }, OperatingSystem::Linux) => true,
        _ => false,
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
