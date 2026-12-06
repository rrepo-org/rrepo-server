//! Repository layout, source index rebuilding, and writer coordination.

mod index;
mod layout;
pub mod lock;
mod rebuild;

pub(crate) use layout::{IndexFormat, Platform, RSeries, Target};
use rebuild::invalid;
pub use rebuild::{RebuildError, rebuild};
