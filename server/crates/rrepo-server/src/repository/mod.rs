//! Repository layout, indexing, and writer operations.

pub mod delete;
mod error;
pub mod index;
mod layout;
pub mod lock;
mod metadata;
pub mod rebuild;
pub mod upload;

pub use error::Error;
use error::invalid;
pub use layout::RSeries;
pub use layout::{Artifact, IndexFormat, Platform, Target};
