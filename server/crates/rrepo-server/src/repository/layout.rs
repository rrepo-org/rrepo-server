use std::fmt;

use r_metadata::Version;
use r_packages::PackageRecord;

use super::{Error, invalid};

#[derive(Clone, Copy)]
pub(crate) enum IndexFormat {
    Plain,
    Gzip,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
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
    pub(super) fn directory(&self) -> String {
        match self {
            Self::Source => "source".into(),
            Self::Windows { r_series } => format!("binary/windows-x86_64/{r_series}"),
            Self::Macos { platform, r_series } => format!("binary/macos-{platform}/{r_series}"),
            Self::Linux { platform, r_series } => format!("binary/linux-{platform}/{r_series}"),
        }
    }

    pub(super) fn parse_directory(directory: &str) -> Option<Self> {
        if directory == "source" {
            return Some(Self::Source);
        }
        let parts: Vec<_> = directory.split('/').collect();
        let ["binary", platform, series] = parts.as_slice() else {
            return None;
        };
        let r_series = RSeries::parse(series)?;
        if *platform == "windows-x86_64" {
            Some(Self::Windows { r_series })
        } else if let Some(platform) = platform.strip_prefix("macos-") {
            Some(Self::Macos {
                platform: Platform::parse(platform)?,
                r_series,
            })
        } else {
            Some(Self::Linux {
                platform: Platform::parse(platform.strip_prefix("linux-")?)?,
                r_series,
            })
        }
    }

    pub(super) fn contrib(&self) -> String {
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

#[derive(Debug, Clone)]
pub(super) struct Artifact {
    pub(super) target: Target,
    package: String,
    version: Version,
    r_triplet: Option<String>,
}

impl Artifact {
    pub(super) fn parse(key: &str) -> Result<Self, Error> {
        let parts: Vec<_> = key.split('/').collect();
        if parts.first() != Some(&"packages") || !matches!(parts.len(), 5 | 7) {
            return Err(invalid(key, "invalid package object path"));
        }
        let n = parts.len();
        let target = Target::parse_directory(&parts[1..n - 3].join("/"))
            .ok_or_else(|| invalid(key, "invalid repository target"))?;
        let artifact = Self::from_filename(target, parts[n - 1])?;
        if artifact.archive_key() != key {
            return Err(invalid(
                key,
                "archive filename disagrees with its directory",
            ));
        }
        Ok(artifact)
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
        if matches!(target, Target::Linux { .. }) {
            if let Some((identity, triplet)) = stem.split_once("_R_") {
                if !valid_platform(triplet) {
                    return Err(invalid(filename, "invalid platform triplet"));
                }
                stem = identity;
                r_triplet = Some(triplet.into());
            }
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

    pub(super) fn from_repository_path(path: &str) -> Result<Self, Error> {
        let parts: Vec<_> = path.trim_start_matches('/').split('/').collect();
        let (target, filename) = match parts.as_slice() {
            ["src", "contrib", filename] => (Target::Source, *filename),
            ["bin", "windows", "contrib", series, filename] => (
                Target::Windows {
                    r_series: RSeries::parse(series)
                        .ok_or_else(|| invalid(path, "invalid R series"))?,
                },
                *filename,
            ),
            [
                "bin",
                os @ ("macosx" | "linux"),
                platform,
                "contrib",
                series,
                filename,
            ] => {
                let platform =
                    Platform::parse(platform).ok_or_else(|| invalid(path, "invalid platform"))?;
                let r_series =
                    RSeries::parse(series).ok_or_else(|| invalid(path, "invalid R series"))?;
                (
                    if *os == "macosx" {
                        Target::Macos { platform, r_series }
                    } else {
                        Target::Linux { platform, r_series }
                    },
                    *filename,
                )
            }
            _ => {
                return Err(invalid(
                    path,
                    "expected a source or binary repository archive path",
                ));
            }
        };
        // Use the same filename acceptance rules as HTTP routing.
        target
            .archive_key(filename)
            .ok_or_else(|| invalid(path, "invalid archive filename"))?;
        Self::from_filename(target, filename)
    }

    pub(super) fn repository_path(&self) -> String {
        format!("{}/{}", self.target.contrib(), self.filename())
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
        let triplet = self
            .r_triplet
            .as_ref()
            .map_or_else(String::new, |value| format!("_R_{value}"));
        format!("{}_{}{triplet}{extension}", self.package, self.version)
    }

    pub(super) fn archive_key(&self) -> String {
        format!("{}/{}", self.directory(), self.filename())
    }

    pub(super) fn description_key(&self) -> String {
        format!("{}/DESCRIPTION", self.directory())
    }

    fn directory(&self) -> String {
        format!(
            "packages/{}/{}/{}",
            self.target.directory(),
            self.package,
            self.version
        )
    }
}
