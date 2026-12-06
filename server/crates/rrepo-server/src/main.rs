mod cli;

use std::process::ExitCode;

use azure_storage_blobs::prelude::ContainerClient;
use clap::Parser;
use rrepo_server::storage;
use tokio::net::TcpListener;

use cli::{Args, Command};

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Rebuild(#[from] rrepo_server::repository::RebuildError),
    #[error(transparent)]
    Configuration(#[from] cli::ConfigError),
    #[error("cannot read configured blob container: {0}")]
    Storage(#[from] azure_core::Error),
    #[error("server I/O failed: {0}")]
    Io(#[from] std::io::Error),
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
    let result = match &args.command {
        None => serve(&args).await,
        Some(Command::Rebuild { full }) => rebuild(&args, *full).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "startup or server failure");
            ExitCode::FAILURE
        }
    }
}

async fn connect(args: &Args) -> Result<ContainerClient, Error> {
    args.validate()?;
    let container = storage::container_client(
        &args.endpoint,
        &args.account,
        &args.access_key,
        &args.container,
    );
    // Validate access without creating the container or writing any blobs.
    storage::check_access(&container).await?;
    Ok(container)
}

async fn rebuild(args: &Args, full: bool) -> Result<(), Error> {
    let container = connect(args).await?;
    let count = rrepo_server::repository::rebuild(&container, full).await?;
    tracing::info!(packages = count, "rebuilt source repository index");
    Ok(())
}

async fn serve(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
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
