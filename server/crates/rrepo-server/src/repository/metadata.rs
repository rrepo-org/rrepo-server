use std::path::Path;

use r_description::{Description, Severity};
use target_lexicon::{Aarch64Architecture, Architecture, OperatingSystem, Triple};

use super::{
    Error, invalid,
    layout::{Artifact, Platform, RSeries, Target},
    upload::{ArtifactKind, RequestedTarget},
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

pub(super) fn resolve(
    path: &Path,
    record: &Description,
    requested: &RequestedTarget,
) -> Result<Target, Error> {
    let label = path.display().to_string();
    let built = built(record)?;
    let triplet = built.as_ref().and_then(|(_, value)| value.as_ref());
    let detected = match triplet.map(|triplet| triplet.operating_system) {
        Some(OperatingSystem::Windows) => Some(ArtifactKind::Windows),
        Some(OperatingSystem::Darwin(_) | OperatingSystem::MacOSX(_)) => Some(ArtifactKind::Macos),
        Some(OperatingSystem::Linux) => Some(ArtifactKind::Linux),
        _ => match path.extension().and_then(|value| value.to_str()) {
            Some("zip") => Some(ArtifactKind::Windows),
            Some("tgz") => Some(ArtifactKind::Macos),
            _ if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().contains("_R_")) =>
            {
                Some(ArtifactKind::Linux)
            }
            _ if built.is_none() => Some(ArtifactKind::Source),
            _ => None,
        },
    };
    let kind = requested
        .kind
        .or(detected)
        .ok_or_else(|| Error::MissingTargetField {
            path: label.clone(),
            field: "kind",
        })?;
    if detected.is_some_and(|detected| detected != kind) {
        return Err(invalid(&label, "--kind disagrees with archive metadata"));
    }
    if requested.linux_distro.is_some() && kind != ArtifactKind::Linux {
        return Err(invalid(&label, "--linux-distro requires a Linux binary"));
    }
    if requested.platform.is_some() && kind != ArtifactKind::Macos {
        return Err(invalid(&label, "--platform requires a macOS binary"));
    }
    if let (Some((detected, _)), Some(requested)) = (&built, &requested.r_series)
        && detected != requested
    {
        return Err(invalid(
            &label,
            "--r-series disagrees with archive metadata",
        ));
    }
    let r_series = || {
        built
            .as_ref()
            .map(|(series, _)| series.clone())
            .or_else(|| requested.r_series.clone())
            .ok_or_else(|| Error::MissingTargetField {
                path: label.clone(),
                field: "r-series",
            })
    };
    match kind {
        ArtifactKind::Source => Ok(Target::Source),
        ArtifactKind::Windows => match triplet.map(|triplet| triplet.architecture) {
            None | Some(Architecture::X86_64) => Ok(Target::Windows {
                r_series: r_series()?,
            }),
            _ => Err(invalid(
                &label,
                "only Windows x86_64 binaries are supported",
            )),
        },
        ArtifactKind::Macos => Ok(Target::Macos {
            platform: resolve_platform(triplet.and_then(macos_platform), requested, &label)?,
            r_series: r_series()?,
        }),
        ArtifactKind::Linux => Ok(Target::Linux {
            platform: linux_platform(triplet, requested.linux_distro.as_deref(), &label)?,
            r_series: r_series()?,
        }),
    }
}

fn resolve_platform(
    inferred: Option<String>,
    requested: &RequestedTarget,
    label: &str,
) -> Result<Platform, Error> {
    if let (Some(detected), Some(requested)) = (&inferred, &requested.platform)
        && detected != requested
    {
        return Err(invalid(label, "--platform disagrees with archive metadata"));
    }
    let platform = inferred
        .or_else(|| requested.platform.clone())
        .ok_or_else(|| Error::MissingTargetField {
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

fn linux_platform(
    triplet: Option<&Triple>,
    distro: Option<&str>,
    label: &str,
) -> Result<Platform, Error> {
    let architecture = match triplet.map(|triplet| triplet.architecture) {
        None | Some(Architecture::Unknown) => {
            return Err(invalid(
                label,
                "Linux binary is missing its Built architecture",
            ));
        }
        Some(architecture) => architecture,
    };
    let distro = distro.ok_or_else(|| Error::MissingTargetField {
        path: label.into(),
        field: "linux-distro",
    })?;
    if !matches!(distro, "resolute" | "noble" | "jammy") {
        return Err(invalid(
            label,
            "Linux uploads require resolute, noble, or jammy",
        ));
    }
    Platform::parse(&format!("{distro}-{architecture}"))
        .ok_or_else(|| invalid(label, "invalid Linux platform"))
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
