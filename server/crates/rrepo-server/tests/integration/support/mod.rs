mod azure;
mod s3;

use std::{collections::BTreeMap, path::PathBuf, process::Stdio, time::Duration};

use reqwest::Client;
use rrepo_server::storage::Storage;
use sha2::{Digest, Sha256};
use testcontainers::{ContainerAsync, GenericImage};
use tokio::process::{Child, Command};

pub type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub enum Backend {
    Azure,
    S3,
}

pub struct Fixture {
    pub storage: Storage,
    environment: BTreeMap<String, String>,
    _emulator: ContainerAsync<GenericImage>,
    _identity: Option<Identity>,
}

pub(super) struct Identity {
    task: tokio::task::JoinHandle<std::io::Result<()>>,
    certificates: tempfile::TempDir,
}

impl Drop for Identity {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fixture {
    pub async fn start(backend: Backend) -> TestResult<Self> {
        match backend {
            Backend::Azure => azure::start().await,
            Backend::S3 => s3::start().await,
        }
    }

    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rrepo-server"));
        // All environment changes are scoped to child processes, never the test runner.
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if name.starts_with("RREPO_")
                || name.starts_with("AWS_")
                || name.starts_with("AZURE_")
                || matches!(
                    name.as_ref(),
                    "IDENTITY_ENDPOINT"
                        | "IDENTITY_HEADER"
                        | "IDENTITY_SERVER_THUMBPRINT"
                        | "IMDS_ENDPOINT"
                        | "MSI_ENDPOINT"
                        | "MSI_SECRET"
                )
            {
                command.env_remove(key);
            }
        }
        command
            .envs(&self.environment)
            .env("RUST_LOG", "rrepo_server=info")
            .kill_on_drop(true);
        command
    }

    pub async fn serve(&self) -> TestResult<Server> {
        let socket = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = socket.local_addr()?;
        drop(socket);
        let mut child = self
            .command()
            .env("RREPO_LISTEN", address.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let http = Client::builder().timeout(Duration::from_secs(30)).build()?;
        let base = format!("http://{address}");
        for _ in 0..200 {
            if child.try_wait()?.is_some() {
                let output = child.wait_with_output().await?;
                return Err(format!(
                    "server exited before readiness: {} {}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .into());
            }
            if http
                .get(format!("{base}/healthz"))
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                return Ok(Server { child, http, base });
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err("server failed to start".into())
    }

    pub async fn rebuild(&self, full: bool, success: bool) -> TestResult {
        let mut command = self.command();
        command.arg("rebuild");
        if full {
            command.arg("--full");
        }
        let output = tokio::time::timeout(Duration::from_secs(60), command.output()).await??;
        assert_eq!(
            output.status.success(),
            success,
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !success {
            assert!(String::from_utf8_lossy(&output.stderr).contains("rebuild --full"));
        }
        Ok(())
    }

    pub async fn snapshot(&self) -> TestResult<BTreeMap<String, String>> {
        let mut snapshot = BTreeMap::new();
        for key in self.storage.list_keys("").await? {
            let properties = self.storage.properties(&key).await?;
            snapshot.insert(key, properties.etag);
        }
        Ok(snapshot)
    }

    pub async fn read(&self, key: &str) -> TestResult<Vec<u8>> {
        Ok(self.storage.read_bounded(key, 256 * 1024 * 1024).await?)
    }

    pub async fn delete(&self, key: &str) -> TestResult {
        match &self.storage {
            Storage::Azure(client) => {
                client.blob_client(key).delete(None).await?;
            }
            Storage::S3 { client, bucket } => {
                client
                    .delete_object()
                    .bucket(bucket)
                    .key(key)
                    .send()
                    .await?;
            }
        }
        Ok(())
    }
}

pub struct Server {
    child: Child,
    pub http: Client,
    pub base: String,
}

impl Server {
    pub async fn stop(mut self) -> TestResult {
        self.child.kill().await?;
        self.child.wait().await?;
        Ok(())
    }
}

pub fn fixture_bytes(path: &str, digest: &str) -> TestResult<Vec<u8>> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(path);
    let bytes = std::fs::read(path)?;
    assert_eq!(format!("{:x}", Sha256::digest(&bytes)), digest);
    Ok(bytes)
}
