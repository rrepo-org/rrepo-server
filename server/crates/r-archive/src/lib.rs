//! Archive handling vendored from r-package-installer.
//!
//! The initial import preserves the installer's file-based extraction behavior.
//! Source-package DESCRIPTION extraction also supports bounded in-memory reads.
#![deny(unsafe_code, missing_docs)]

mod archive;
mod error;
mod model;

pub use archive::description::{package_description, source_description};
pub use archive::extract_binary;
pub use error::{Error, Result};
pub use model::{ArchiveLimits, BinaryArtifact, ExpectedPackage};
