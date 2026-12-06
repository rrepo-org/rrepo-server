use std::fmt;

use r_metadata::Version;
use r_packages::PackageRecord;

use super::{RebuildError, invalid};

#[derive(Clone, Copy)]
pub(crate) enum IndexFormat {
    Plain,
    Gzip,
}

pub(crate) enum Target {
    Source,
    Windows {
        r_series: RSeries,
    },
    Macos {
        platform: Platform,
        r_series: RSeries,
    },
    Linux {
        platform: Platform,
        r_series: RSeries,
    },
}

#[derive(Debug)]
pub(crate) struct RSeries {
    major: u32,
    minor: u32,
}

impl RSeries {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let (major, minor) = value.split_once('.')?;
        let series = Self {
            major: major.parse().ok()?,
            minor: minor.parse().ok()?,
        };
        (series.to_string() == value).then_some(series)
    }
}

impl fmt::Display for RSeries {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug)]
pub(crate) struct Platform(String);

impl Platform {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        valid_platform(value).then(|| Self(value.into()))
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Target {
    fn directory(&self) -> String {
        match self {
            Self::Source => "source".into(),
            Self::Windows { r_series } => format!("binary/windows-x86_64/{r_series}"),
            Self::Macos { platform, r_series } => format!("binary/macos-{platform}/{r_series}"),
            Self::Linux { platform, r_series } => format!("binary/linux-{platform}/{r_series}"),
        }
    }

    pub(crate) fn index_key(&self, format: IndexFormat) -> String {
        let filename = match format {
            IndexFormat::Plain => "PACKAGES",
            IndexFormat::Gzip => "PACKAGES.gz",
        };
        format!("indexes/{}/{filename}", self.directory())
    }

    pub(crate) fn archive_key(&self, filename: &str) -> Option<String> {
        let extension = match self {
            Self::Source | Self::Linux { .. } => ".tar.gz",
            Self::Windows { .. } => ".zip",
            Self::Macos { .. } => ".tgz",
        };
        let mut stem = filename.strip_suffix(extension)?;
        if matches!(self, Self::Linux { .. }) {
            // R CMD INSTALL --build includes the platform in Linux archive names.
            if let Some((identity, platform)) = stem.split_once("_R_") {
                if !valid_platform(platform) {
                    return None;
                }
                stem = identity;
            }
        }
        let (package, version) = stem.split_once('_')?;
        PackageRecord::builder(package, version).ok()?;
        Some(format!(
            "packages/{}/{package}/{version}/{filename}",
            self.directory()
        ))
    }
}

fn valid_platform(platform: &str) -> bool {
    !platform.is_empty()
        && platform.len() <= 128
        && platform.as_bytes()[0].is_ascii_alphanumeric()
        && platform
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

#[derive(Debug)]
pub(super) struct SourceArtifact {
    package: String,
    version: Version,
}

impl SourceArtifact {
    pub(super) fn parse(key: &str) -> Result<Self, RebuildError> {
        let parts: Vec<_> = key.split('/').collect();
        if parts.len() != 5 || parts[0] != "packages" || parts[1] != "source" {
            return Err(invalid(
                key,
                "expected packages/source/<package>/<version>/<package>_<version>.tar.gz",
            ));
        }
        PackageRecord::builder(parts[2], parts[3]).map_err(|e| invalid(key, e))?;
        let artifact = Self {
            package: parts[2].into(),
            version: parts[3].parse::<Version>().map_err(|e| invalid(key, e))?,
        };
        if artifact.filename() != parts[4] {
            return Err(invalid(
                key,
                "archive filename disagrees with its directory",
            ));
        }
        Ok(artifact)
    }

    pub(super) fn package(&self) -> &str {
        &self.package
    }

    pub(super) fn version(&self) -> &Version {
        &self.version
    }

    pub(super) fn filename(&self) -> String {
        format!("{}_{}.tar.gz", self.package, self.version)
    }

    pub(super) fn archive_key(&self) -> String {
        format!("{}/{}", self.directory(), self.filename())
    }

    pub(super) fn description_key(&self) -> String {
        format!("{}/DESCRIPTION", self.directory())
    }

    fn directory(&self) -> String {
        format!("packages/source/{}/{}", self.package, self.version)
    }
}
