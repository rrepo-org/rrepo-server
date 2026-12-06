use std::path::PathBuf;

/// Authoritative identity and compatibility information supplied upstream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedPackage {
    /// Expected `Package` field and top-level directory name.
    pub name: String,
    /// Expected `Version` field.
    pub version: String,
    /// Optional required R major and minor version, such as `4.5`.
    pub r_major_minor: Option<String>,
    /// Optional required platform from the `Built` field.
    pub platform: Option<String>,
    /// Optional architecture that must occur in the package platform.
    pub architecture: Option<String>,
}

/// A prebuilt R package archive.
///
/// ZIP, gzip-compressed tar, and XZ-compressed tar are detected from file contents.
#[derive(Debug, Clone)]
pub struct BinaryArtifact {
    /// Path to the predownloaded archive.
    pub path: PathBuf,
}

/// Resource and path limits for untrusted package archives.
#[derive(Debug, Clone)]
pub struct ArchiveLimits {
    /// Maximum number of archive entries.
    pub max_entries: usize,
    /// Maximum total uncompressed size in bytes.
    pub max_expanded_size: u64,
    /// Maximum size of one regular file in bytes.
    pub max_file_size: u64,
    /// Maximum UTF-8 path length in bytes.
    pub max_path_bytes: usize,
    /// Maximum number of path components.
    pub max_depth: usize,
    /// Maximum ratio of expanded bytes to archive bytes.
    pub max_expansion_ratio: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_expanded_size: 8 * 1024 * 1024 * 1024,
            max_file_size: 2 * 1024 * 1024 * 1024,
            max_path_bytes: 4096,
            max_depth: 64,
            max_expansion_ratio: 1_000,
        }
    }
}
