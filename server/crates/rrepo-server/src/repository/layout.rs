use r_packages::PackageRecord;

use super::{RebuildError, invalid};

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

/// Maps a CRAN source contribution filename to a stable bucket key.
pub(crate) fn source_key(filename: &str) -> Option<String> {
    if matches!(filename, "PACKAGES" | "PACKAGES.gz") {
        return Some(format!("indexes/source/{filename}"));
    }
    let (package, version) = filename.strip_suffix(".tar.gz")?.split_once('_')?;
    PackageRecord::builder(package, version).ok()?;
    Some(format!("packages/source/{package}/{version}/{filename}"))
}
