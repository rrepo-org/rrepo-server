use std::collections::BTreeMap;

use aws_sdk_s3::{
    Client,
    config::{BehaviorVersion, Credentials, Region},
};
use rrepo_server::storage::{Backend as StorageBackend, StorageClient};
use testcontainers::{
    GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};

use super::{Fixture, TestResult};

pub(super) async fn start() -> TestResult<Fixture> {
    // Pinned Community image: this fixture needs only S3 and no LocalStack account.
    let emulator = GenericImage::new("localstack/localstack", "4.5.0")
        .with_exposed_port(4566.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Ready."))
        .with_env_var("SERVICES", "s3")
        .start()
        .await?;
    let endpoint = format!(
        "http://{}:{}",
        emulator.get_host().await?,
        emulator.get_host_port_ipv4(4566).await?
    );
    let bucket = "repository-test";
    let config = aws_sdk_s3::config::Builder::new()
        .behavior_version(BehaviorVersion::latest())
        .region(Region::new("us-east-1"))
        .credentials_provider(Credentials::new("test", "test", None, None, "fixture"))
        .endpoint_url(&endpoint)
        .force_path_style(true)
        .build();
    let client = Client::from_conf(config);
    client.create_bucket().bucket(bucket).send().await?;
    let environment = BTreeMap::from([
        ("RREPO_STORAGE".into(), "s3".into()),
        ("RREPO_BUCKET".into(), bucket.into()),
        ("RREPO_ENDPOINT".into(), endpoint),
        ("RREPO_S3_FORCE_PATH_STYLE".into(), "true".into()),
        ("AWS_ACCESS_KEY_ID".into(), "test".into()),
        ("AWS_SECRET_ACCESS_KEY".into(), "test".into()),
        ("AWS_REGION".into(), "us-east-1".into()),
        ("AWS_EC2_METADATA_DISABLED".into(), "true".into()),
    ]);
    Ok(Fixture {
        storage_client: StorageClient::new(
            StorageBackend::S3 {
                client,
                bucket: bucket.into(),
            },
            std::num::NonZeroUsize::new(8).unwrap(),
        ),
        environment,
        _emulator: emulator,
        _identity: None,
    })
}
