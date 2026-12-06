use std::io::{self, Read};

use flate2::read::MultiGzDecoder;

use super::tar_compat::LinkSizeFix;
use crate::{Error, Result};

const MAX_EXPANDED: u64 = 512 * 1024 * 1024;
const MAX_DESCRIPTION: u64 = 1024 * 1024;

/// Extracts one source package's DESCRIPTION without writing archive entries to disk.
///
/// Reads at most 512 MiB of expanded tar data and accepts a DESCRIPTION up to 1 MiB.
/// The gzip stream is consumed to verify its checksum even after finding metadata.
///
/// # Errors
/// Returns an error for malformed gzip/tar, duplicate or missing descriptions,
/// non-regular DESCRIPTION entries, or exceeded resource limits.
pub fn source_description(bytes: &[u8], package: &str) -> Result<Vec<u8>> {
    extract(bytes, package).map_err(|error| Error::InvalidArchive(error.to_string()))
}

/// Reads DESCRIPTION from a gzip tar or ZIP package without extracting files to disk.
///
/// Uses the same tar limits as [`source_description`]. ZIP descriptions are limited
/// to 1 MiB, with at most 100,000 entries and 512 MiB of declared expanded data.
///
/// # Errors
/// Rejects unsupported formats, missing or duplicate descriptions, non-regular
/// descriptions, invalid checksums when reading DESCRIPTION, and exceeded limits.
pub fn package_description(bytes: &[u8], package: &str) -> Result<Vec<u8>> {
    if bytes.starts_with(b"\x1f\x8b") {
        return source_description(bytes, package);
    }
    extract_zip(bytes, package).map_err(|error| Error::InvalidArchive(error.to_string()))
}

fn extract_zip(bytes: &[u8], package: &str) -> io::Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(io::Cursor::new(bytes))?;
    if archive.len() > 100_000 {
        return Err(io::Error::other("archive entry limit exceeded"));
    }
    let mut description = None;
    let mut expanded = 0_u64;
    let path = format!("{package}/DESCRIPTION");
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        expanded = expanded.saturating_add(entry.size());
        if expanded > MAX_EXPANDED {
            return Err(io::Error::other("archive expansion limit exceeded"));
        }
        if entry.name() != path {
            continue;
        }
        if description.is_some()
            || !entry.is_file()
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170_000 == 0o120_000)
        {
            return Err(io::Error::other("DESCRIPTION must be one regular file"));
        }
        if entry.size() > MAX_DESCRIPTION {
            return Err(io::Error::other("DESCRIPTION size limit exceeded"));
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_DESCRIPTION + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_DESCRIPTION {
            return Err(io::Error::other("DESCRIPTION size limit exceeded"));
        }
        description = Some(bytes);
    }
    description.ok_or_else(|| io::Error::other("package DESCRIPTION is missing"))
}

fn extract(bytes: &[u8], package: &str) -> io::Result<Vec<u8>> {
    let mut input = LinkSizeFix::new(MultiGzDecoder::new(bytes)).take(MAX_EXPANDED + 1);
    let mut description = None;
    {
        let mut archive = tar::Archive::new(&mut input);
        for (index, entry) in archive.entries()?.enumerate() {
            if index >= 100_000 {
                return Err(io::Error::other("archive entry limit exceeded"));
            }
            let mut entry = entry?;
            if entry.path()?.as_ref() != std::path::Path::new(&format!("{package}/DESCRIPTION")) {
                continue;
            }
            if description.is_some() || !entry.header().entry_type().is_file() {
                return Err(io::Error::other("DESCRIPTION must be one regular file"));
            }
            if entry.size() > MAX_DESCRIPTION {
                return Err(io::Error::other("DESCRIPTION size limit exceeded"));
            }
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            description = Some(bytes);
        }
    }
    io::copy(&mut input, &mut io::sink())?;
    if input.limit() == 0 {
        return Err(io::Error::other("archive expansion limit exceeded"));
    }
    description.ok_or_else(|| io::Error::other("package DESCRIPTION is missing"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};

    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        for (path, bytes) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_data(&mut header, path, *bytes).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn extracts_only_the_package_description() {
        let bytes = archive(&[
            ("example/inst/DESCRIPTION", b"nested"),
            ("example/DESCRIPTION", b"Package: example\nVersion: 1.0\n"),
        ]);
        assert_eq!(
            source_description(&bytes, "example").unwrap(),
            b"Package: example\nVersion: 1.0\n"
        );
        assert!(source_description(&bytes, "other").is_err());
    }

    #[test]
    fn rejects_duplicate_and_oversized_descriptions() {
        let duplicate = archive(&[
            ("example/DESCRIPTION", b"one"),
            ("example/DESCRIPTION", b"two"),
        ]);
        assert!(source_description(&duplicate, "example").is_err());
        let oversized = vec![b'a'; 1024 * 1024 + 1];
        assert!(
            source_description(&archive(&[("example/DESCRIPTION", &oversized)]), "example")
                .is_err()
        );
    }

    #[test]
    fn checks_gzip_integrity_after_finding_description() {
        let mut bytes = archive(&[("example/DESCRIPTION", b"Package: example\nVersion: 1.0\n")]);
        let checksum = bytes.len() - 8;
        bytes[checksum] ^= 1;
        assert!(source_description(&bytes, "example").is_err());
    }
}
