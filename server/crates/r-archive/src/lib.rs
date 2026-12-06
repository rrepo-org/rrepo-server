//! Archive handling vendored from r-package-installer.
//!
//! The initial import preserves the installer's file-based extraction behavior.
//! In-memory metadata extraction is not implemented yet.
#![deny(unsafe_code, missing_docs)]

mod archive;
mod error;
mod model;

pub use archive::extract_binary;
pub use error::{Error, Result};
pub use model::{ArchiveLimits, BinaryArtifact, ExpectedPackage};
