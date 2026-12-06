use std::{net::SocketAddr, process::ExitCode};

use azure_core::Url;
use azure_storage::{CloudLocation, StorageCredentials};
use azure_storage_blobs::prelude::{ClientBuilder, ContainerClient};
use clap::{Parser, Subcommand};
use tokio::net::TcpListener;

#[derive(Parser)]
#[command(version, about = "Bucket-backed R source repository")]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,
    /// Address on which to serve HTTP.
    #[arg(long, env = "RREPO_LISTEN", default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
    /// Blob service URL, including the account path when using Azurite.
    #[arg(long, env = "RREPO_BLOB_ENDPOINT")]
    endpoint: Url,
    /// Existing blob container to expose.
    #[arg(long, env = "RREPO_CONTAINER")]
    container: String,
    /// Storage account name.
    #[arg(long, env = "RREPO_STORAGE_ACCOUNT")]
    account: String,
    /// Storage account key.
    #[arg(long, env = "RREPO_STORAGE_KEY", hide_env_values = true)]
    access_key: String,
}

#[derive(Subcommand)]
enum Command {
    /// Regenerate indexes from saved descriptions.
    Rebuild {
        /// Re-extract all descriptions from archives before rebuilding indexes.
        #[arg(long)]
        full: bool,
    },
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Rebuild(#[from] rrepo_server::repository::RebuildError),
    #[error("invalid configuration: {0}")]
    Configuration(&'static str),
    #[error("cannot read configured blob container: {0}")]
    Storage(#[from] azure_core::Error),
    #[error("server I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

impl Args {
    fn container_client(&self) -> Result<ContainerClient, Error> {
        if !matches!(self.endpoint.scheme(), "http" | "https")
            || self.endpoint.host_str().is_none()
            || !self.endpoint.username().is_empty()
            || self.endpoint.password().is_some()
            || self.endpoint.query().is_some()
            || self.endpoint.fragment().is_some()
        {
            return Err(Error::Configuration(
                "endpoint must be an HTTP(S) URL without credentials, query, or fragment",
            ));
        }
        if self.account.trim().is_empty()
            || self.container.trim().is_empty()
            || self.access_key.trim().is_empty()
        {
            return Err(Error::Configuration(
                "account, container, and key must not be empty",
            ));
        }
        Ok(ClientBuilder::with_location(
            CloudLocation::Custom {
                account: self.account.clone(),
                uri: self.endpoint.to_string(),
            },
            StorageCredentials::access_key(self.account.clone(), self.access_key.clone()),
        )
        .container_client(&self.container))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "rrepo_server=info".into()),
        )
        .init();
    match run(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "startup or server failure");
            ExitCode::FAILURE
        }
    }
}

async fn run(args: Args) -> Result<(), Error> {
    let container = args.container_client()?;
    // Validate access without creating the container or writing any blobs.
    container.get_properties().await?;
    if let Some(Command::Rebuild { full }) = args.command {
        let count = rrepo_server::repository::rebuild(&container, full).await?;
        tracing::info!(packages = count, "rebuilt source repository index");
        return Ok(());
    }
    let listener = TcpListener::bind(args.listen).await?;
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let shutdown = async move {
        #[cfg(unix)]
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    };
    tracing::info!(address = %listener.local_addr()?, container = %args.container, "serving read-only blobs");
    axum::serve(listener, rrepo_server::router(container))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
