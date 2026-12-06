use std::{collections::BTreeMap, sync::Arc};

use axum::{Json, Router, routing::get};
use azure_core::{
    credentials::{AccessToken, TokenCredential, TokenRequestOptions},
    http::{ClientOptions, Transport},
    time::{Duration, OffsetDateTime},
};
use azure_storage_blob::{BlobContainerClient, BlobContainerClientOptions};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair, KeyUsagePurpose};
use rrepo_server::storage::{Backend as StorageBackend, StorageClient};
use serde_json::json;
use testcontainers::{
    GenericImage, ImageExt,
    core::{IntoContainerPort, WaitFor},
    runners::AsyncRunner,
};

use super::{Fixture, Identity, TestResult};

#[derive(Debug)]
struct FixtureToken(AccessToken);

#[async_trait::async_trait]
impl TokenCredential for FixtureToken {
    async fn get_token(
        &self,
        _: &[&str],
        _: Option<TokenRequestOptions<'_>>,
    ) -> azure_core::Result<AccessToken> {
        Ok(self.0.clone())
    }
}

fn certificates() -> TestResult<(tempfile::TempDir, String)> {
    let directory = tempfile::tempdir()?;
    let mut ca_params = CertificateParams::default();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = CertifiedIssuer::self_signed(ca_params, KeyPair::generate()?)?;
    let key = KeyPair::generate()?;
    let leaf = CertificateParams::new(vec![
        "localhost".into(),
        "127.0.0.1".into(),
        "host.docker.internal".into(),
    ])?
    .signed_by(&key, &ca)?;
    std::fs::write(directory.path().join("server.pem"), leaf.pem())?;
    std::fs::write(directory.path().join("server.key"), key.serialize_pem())?;
    let pem = ca.pem();
    std::fs::write(directory.path().join("ca.pem"), &pem)?;
    Ok((directory, pem))
}

fn token() -> (String, OffsetDateTime) {
    let expires = OffsetDateTime::now_utc() + Duration::hours(1);
    let token = format!(
        "{}.{}.{}",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(
            json!({
                "iss": "https://sts.windows.net/00000000-0000-0000-0000-000000000001/",
                "aud": "https://storage.azure.com/", "exp": expires.unix_timestamp(),
                "iat": OffsetDateTime::now_utc().unix_timestamp(),
                "nbf": (OffsetDateTime::now_utc() - Duration::minutes(1)).unix_timestamp()
            })
            .to_string()
        ),
        URL_SAFE_NO_PAD.encode("fixture-signature")
    );
    (token, expires)
}

pub(super) async fn start() -> TestResult<Fixture> {
    let (certificates, ca) = certificates()?;
    let emulator = GenericImage::new("mcr.microsoft.com/azure-storage/azurite", "3.34.0")
        .with_exposed_port(10000.tcp())
        .with_wait_for(WaitFor::message_on_stdout(
            "Azurite Blob service successfully listens",
        ))
        .with_copy_to("/test/server.pem", certificates.path().join("server.pem"))
        .with_copy_to("/test/server.key", certificates.path().join("server.key"))
        .with_cmd([
            "azurite-blob",
            "--blobHost",
            "0.0.0.0",
            "--oauth",
            "basic",
            "--cert",
            "/test/server.pem",
            "--key",
            "/test/server.key",
            "--skipApiVersionCheck",
            "--disableTelemetry",
        ])
        .start()
        .await?;
    let endpoint = format!(
        "https://{}:{}/devstoreaccount1",
        emulator.get_host().await?,
        emulator.get_host_port_ipv4(10000).await?
    );
    let (token, expires) = token();
    let response = json!({"access_token": token, "expires_on": expires.unix_timestamp().to_string(), "token_type": "Bearer", "resource": "https://storage.azure.com/"});
    // The containerized server also needs to reach this test-only identity endpoint.
    let listener = tokio::net::TcpListener::bind("0.0.0.0:0").await?;
    let identity_endpoint = format!("http://127.0.0.1:{}/token", listener.local_addr()?.port());
    let identity_app = Router::new().route(
        "/token",
        get(move || {
            let response = response.clone();
            async move { Json(response) }
        }),
    );
    let identity = Identity {
        task: tokio::spawn(async move { axum::serve(listener, identity_app).await }),
        certificates,
    };
    let transport = reqwest::Client::builder()
        .tls_certs_merge([reqwest::Certificate::from_pem(ca.as_bytes())?])
        .no_gzip()
        .no_deflate()
        .no_brotli()
        .no_zstd()
        .build()?;
    // Provisioning uses the same fixture token; the actual CLI obtains it via ManagedIdentityCredential.
    let client = BlobContainerClient::new(
        format!("{endpoint}/repository-test").parse()?,
        Some(Arc::new(FixtureToken(AccessToken::new(token, expires)))),
        Some(BlobContainerClientOptions {
            client_options: ClientOptions {
                transport: Some(Transport::new(Arc::new(transport))),
                ..Default::default()
            },
            ..Default::default()
        }),
    )?;
    client.create(None).await?;
    let environment = BTreeMap::from([
        ("RREPO_STORAGE".into(), "azure".into()),
        ("RREPO_BUCKET".into(), "repository-test".into()),
        ("RREPO_ENDPOINT".into(), endpoint),
        (
            "RREPO_AZURE_STORAGE_ACCOUNT".into(),
            "devstoreaccount1".into(),
        ),
        (
            "RREPO_AZURE_CA_CERT".into(),
            identity
                .certificates
                .path()
                .join("ca.pem")
                .to_string_lossy()
                .into_owned(),
        ),
        ("IDENTITY_ENDPOINT".into(), identity_endpoint),
        ("IDENTITY_HEADER".into(), "fixture-identity".into()),
    ]);
    Ok(Fixture {
        storage_client: StorageClient::new(
            StorageBackend::Azure(Arc::new(client)),
            std::num::NonZeroUsize::new(8).unwrap(),
        ),
        environment,
        _emulator: emulator,
        _identity: Some(identity),
    })
}
