//! Repository layout, indexing, and writer operations.

pub mod delete;
mod error;
mod index;
mod layout;
pub mod lock;
mod metadata;
pub mod progress;
mod rebuild;
pub mod upload;

pub use error::Error;
use error::invalid;
pub use layout::RSeries;
pub(crate) use layout::{IndexFormat, Platform, Target};
pub use rebuild::rebuild;
