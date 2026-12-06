use r_packages::PackageRecord;

use super::{RebuildError, invalid};

#[derive(Clone, Copy)]
pub(crate) enum BinaryKind {
    Windows,
    Macos,
    Linux,
}

#[derive(Clone, Copy)]
pub(crate) enum IndexFormat {
    Plain,
    Gzip,
}

pub(crate) enum Target {
    Source,
    Binary(BinaryTarget),
}

pub(crate) struct BinaryTarget {
    kind: BinaryKind,
    platform: String,
    r_series: String,
}

impl Target {
    pub(crate) fn binary(kind: BinaryKind, platform: Option<&str>, r_series: &str) -> Option<Self> {
        let (major, minor) = r_series.split_once('.')?;
        if ![major, minor].iter().all(|part| {
            part.parse::<u32>()
                .is_ok_and(|number| number.to_string() == *part)
        }) {
            return None;
        }
        let platform = match kind {
            BinaryKind::Windows => "windows-x86_64".to_owned(),
            BinaryKind::Macos | BinaryKind::Linux => {
                let platform = platform?;
                if !valid_platform(platform) {
                    return None;
                }
                let os = match kind {
                    BinaryKind::Macos => "macos",
                    _ => "linux",
                };
                format!("{os}-{platform}")
            }
        };
        Some(Self::Binary(BinaryTarget {
            kind,
            platform,
            r_series: r_series.to_owned(),
        }))
    }

    fn directory(&self) -> String {
        match self {
            Self::Source => "source".into(),
            Self::Binary(target) => format!("binary/{}/{}", target.platform, target.r_series),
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
            Self::Source => ".tar.gz",
            Self::Binary(target) => match target.kind {
                BinaryKind::Windows => ".zip",
                BinaryKind::Macos => ".tgz",
                BinaryKind::Linux => ".tar.gz",
            },
        };
        let mut stem = filename.strip_suffix(extension)?;
        if matches!(
            self,
            Self::Binary(BinaryTarget {
                kind: BinaryKind::Linux,
                ..
            })
        ) {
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
pub(super) struct Artifact {
    pub(super) key: String,
    pub(super) package: String,
    pub(super) version: String,
    pub(super) filename: String,
}

impl Artifact {
    pub(super) fn parse(key: &str) -> Result<Self, RebuildError> {
        let parts: Vec<_> = key.split('/').collect();
        if parts.len() != 5 || parts[0] != "packages" || parts[1] != "source" {
            return Err(invalid(
                key,
                "expected packages/source/<package>/<version>/<package>_<version>.tar.gz",
            ));
        }
        let filename = format!("{}_{}.tar.gz", parts[2], parts[3]);
        PackageRecord::builder(parts[2], parts[3]).map_err(|e| invalid(key, e))?;
        if filename != parts[4] {
            return Err(invalid(
                key,
                "archive filename disagrees with its directory",
            ));
        }
        Ok(Self {
            key: key.to_owned(),
            package: parts[2].into(),
            version: parts[3].into(),
            filename,
        })
    }

    pub(super) fn description_key(&self) -> String {
        format!(
            "packages/source/{}/{}/DESCRIPTION",
            self.package, self.version
        )
    }
}
