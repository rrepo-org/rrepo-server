//! Bucket-backed R repository serving and explicit index reconstruction.

mod http;
pub mod repository;
pub mod storage;

pub use http::{BlobEntry, BlobListing, router};
