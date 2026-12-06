//! Repository layout, indexing, and writer operations.

pub mod delete;
mod error;
mod index;
mod layout;
pub mod lock;
mod metadata;
mod rebuild;
pub mod upload;

pub use error::Error;
use error::invalid;
pub(crate) use layout::{IndexFormat, Platform, RSeries, Target};
pub use rebuild::rebuild;
