mod cli;

use std::process::ExitCode;

use clap::Parser;
use rrepo_server::storage;
use rrepo_server::storage::Storage;
use tokio::net::TcpListener;

use cli::{Args, Command};

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Read(#[from] storage::ReadError),
    #[error("rebuild cancelled; inspect the writer lock before restarting")]
    Cancelled,
    #[error(transparent)]
    Rebuild(#[from] rrepo_server::repository::RebuildError),
    #[error(transparent)]
    Configuration(#[from] cli::ConfigError),
    #[error("cannot access configured bucket: {0}")]
    Storage(#[from] storage::Error),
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
        Some(Command::Lock) => show_lock(&args).await,
        Some(Command::Unlock) => unlock(&args).await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "command failed");
            ExitCode::FAILURE
        }
    }
}

async fn connect(args: &Args) -> Result<Storage, Error> {
    args.validate()?;
    let container = args.connect().await?;
    container.check_access().await?;
    Ok(container)
}

async fn rebuild(args: &Args, full: bool) -> Result<(), Error> {
    let container = connect(args).await?;
    let count = tokio::select! {
        result = rrepo_server::repository::rebuild(&container, full) => result?,
        signal = tokio::signal::ctrl_c() => {
            signal?;
            return Err(Error::Cancelled);
        }
    };
    tracing::info!(packages = count, "rebuilt source repository index");
    Ok(())
}

async fn show_lock(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    match rrepo_server::repository::lock::owner(&container).await? {
        Some(owner) => println!("Rebuild lock owner: {owner}"),
        None => println!("No rebuild lock"),
    }
    Ok(())
}

async fn unlock(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    rrepo_server::repository::lock::unlock(&container).await?;
    tracing::info!("rebuild lock cleared");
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
    tracing::info!(address = %listener.local_addr()?, bucket = %args.bucket, "serving read-only blobs");
    axum::serve(listener, rrepo_server::router(container))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
