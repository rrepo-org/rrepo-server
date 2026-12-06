mod support;
mod scenarios {
    pub mod binaries;
    pub mod reads;
    pub mod repository;
}

use support::{Backend, Fixture, TestResult};

#[tokio::test]
async fn azure_reads() -> TestResult {
    scenarios::reads::run(&Fixture::start(Backend::Azure).await?).await
}

#[tokio::test]
async fn s3_reads() -> TestResult {
    scenarios::reads::run(&Fixture::start(Backend::S3).await?).await
}

#[tokio::test]
async fn azure_binaries() -> TestResult {
    scenarios::binaries::run(&Fixture::start(Backend::Azure).await?).await
}

#[tokio::test]
async fn s3_binaries() -> TestResult {
    scenarios::binaries::run(&Fixture::start(Backend::S3).await?).await
}

#[tokio::test]
async fn azure_rebuild() -> TestResult {
    scenarios::repository::run(&Fixture::start(Backend::Azure).await?).await
}

#[tokio::test]
async fn s3_rebuild() -> TestResult {
    scenarios::repository::run(&Fixture::start(Backend::S3).await?).await
}
