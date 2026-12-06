use std::fmt;

use r_metadata::Version;
use r_packages::PackageRecord;

use super::{Error, invalid};

#[derive(Clone, Copy)]
pub enum IndexFormat {
    Plain,
    Gzip,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RSeries {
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

impl std::str::FromStr for RSeries {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::parse(value).ok_or("expected R major.minor series")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Platform(String);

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
    pub(super) fn parse_directory(directory: &str) -> Option<Self> {
        let parts: Vec<_> = directory.split('/').collect();
        match parts.as_slice() {
            ["src", "contrib"] => Some(Self::Source),
            ["bin", "windows", "contrib", series] => Some(Self::Windows {
                r_series: RSeries::parse(series)?,
            }),
            ["bin", "macosx", platform, "contrib", series] => Some(Self::Macos {
                platform: Platform::parse(platform)?,
                r_series: RSeries::parse(series)?,
            }),
            ["bin", "linux", platform, "contrib", series] => Some(Self::Linux {
                platform: Platform::parse(platform)?,
                r_series: RSeries::parse(series)?,
            }),
            _ => None,
        }
    }

    #[must_use]
    pub fn directory(&self) -> String {
        match self {
            Self::Source => "src/contrib".into(),
            Self::Windows { r_series } => format!("bin/windows/contrib/{r_series}"),
            Self::Macos { platform, r_series } => {
                format!("bin/macosx/{platform}/contrib/{r_series}")
            }
            Self::Linux { platform, r_series } => {
                format!("bin/linux/{platform}/contrib/{r_series}")
            }
        }
    }

    pub(super) fn series(&self) -> Option<&RSeries> {
        match self {
            Self::Source => None,
            Self::Windows { r_series }
            | Self::Macos { r_series, .. }
            | Self::Linux { r_series, .. } => Some(r_series),
        }
    }

    #[must_use]
    pub fn index_key(&self, format: IndexFormat) -> String {
        let filename = match format {
            IndexFormat::Plain => "PACKAGES",
            IndexFormat::Gzip => "PACKAGES.gz",
        };
        format!("{}/{filename}", self.directory())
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
        Some(format!("{}/{filename}", self.directory()))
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

#[derive(Debug, Clone)]
pub struct Artifact {
    pub target: Target,
    package: String,
    version: Version,
    r_triplet: Option<String>,
}

impl Artifact {
    pub(super) fn parse(key: &str) -> Result<Self, Error> {
        let (directory, filename) = key
            .rsplit_once('/')
            .ok_or_else(|| invalid(key, "invalid package object path"))?;
        let target = Target::parse_directory(directory)
            .ok_or_else(|| invalid(key, "invalid repository target"))?;
        Self::from_filename(target, filename)
    }

    pub(super) fn from_filename(target: Target, filename: &str) -> Result<Self, Error> {
        let extension = match target {
            Target::Source | Target::Linux { .. } => ".tar.gz",
            Target::Windows { .. } => ".zip",
            Target::Macos { .. } => ".tgz",
        };
        let mut stem = filename
            .strip_suffix(extension)
            .ok_or_else(|| invalid(filename, "archive extension disagrees with target"))?;
        let mut r_triplet = None;
        if matches!(target, Target::Linux { .. })
            && let Some((identity, triplet)) = stem.split_once("_R_")
        {
            if !valid_platform(triplet) {
                return Err(invalid(filename, "invalid platform triplet"));
            }
            stem = identity;
            r_triplet = Some(triplet.into());
        }
        let (package, version) = stem
            .split_once('_')
            .ok_or_else(|| invalid(filename, "expected <package>_<version> archive filename"))?;
        Ok(Self {
            target,
            package: package.into(),
            version: version.parse().map_err(|e| invalid(filename, e))?,
            r_triplet,
        })
    }

    pub(super) fn package(&self) -> &str {
        &self.package
    }

    pub(super) fn version(&self) -> &Version {
        &self.version
    }

    pub(super) fn filename(&self) -> String {
        let extension = match self.target {
            Target::Source | Target::Linux { .. } => ".tar.gz",
            Target::Windows { .. } => ".zip",
            Target::Macos { .. } => ".tgz",
        };
        format!("{}{extension}", self.stem())
    }

    #[must_use]
    pub fn archive_key(&self) -> String {
        format!("{}/{}", self.target.directory(), self.filename())
    }

    #[must_use]
    pub fn description_key(&self) -> String {
        format!("{}/{}.DESCRIPTION", self.target.directory(), self.stem())
    }

    fn stem(&self) -> String {
        let triplet = self
            .r_triplet
            .as_ref()
            .map_or_else(String::new, |value| format!("_R_{value}"));
        format!("{}_{}{triplet}", self.package, self.version)
    }
}
