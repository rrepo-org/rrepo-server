mod cli;
mod connections;
mod delete;
mod upload;

use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use rrepo_server::storage;
use rrepo_server::storage::Storage;
use tokio::net::TcpListener;

use cli::{Args, Command};

#[derive(Debug, thiserror::Error, miette::Diagnostic)]
enum Error {
    #[error("{0}")]
    #[diagnostic(help(
        "Pass the required command arguments, or use an interactive terminal. With Docker, use -it and mount the package directory."
    ))]
    InputRequired(String),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error(transparent)]
    Read(#[from] storage::ReadError),
    #[error("operation cancelled; inspect the writer lock before restarting")]
    Cancelled,
    #[error(transparent)]
    #[diagnostic(transparent)]
    Repository(#[from] rrepo_server::repository::Error),
    #[error(transparent)]
    Configuration(#[from] cli::ConfigError),
    #[error("cannot access configured bucket: {0}")]
    Storage(#[from] storage::Error),
    #[error("I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("connection history: {0}")]
    History(String),
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    if args.command.is_none() {
        return match Args::command().print_help() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    let is_maintenance = !matches!(args.command, Some(Command::Serve));
    let interactive = cli::interactive() && is_maintenance;
    let show_progress = interactive
        && matches!(
            args.command,
            Some(Command::Upload(_) | Command::Delete { .. })
        );
    let mut progress = None;
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                if show_progress {
                    "warn"
                } else {
                    "rrepo_server=info"
                }
                .into()
            }),
        )
        .init();
    let operation = async {
        if interactive {
            cliclack::intro(match &args.command {
                Some(Command::Upload(_)) => "Upload packages",
                Some(Command::Delete { .. }) => "Delete package versions",
                _ => "Repository maintenance",
            })?;
        }
        let args = tokio::task::spawn_blocking(move || connections::resolve(args)).await??;
        match &args.command {
            None => unreachable!("missing command handled above"),
            Some(Command::Serve) => serve(&args).await,
            Some(Command::Rebuild { full }) => rebuild(&args, *full).await,
            Some(Command::Lock) => show_lock(&args).await,
            Some(Command::Unlock) => unlock(&args).await,
            Some(Command::Upload(options)) => {
                upload::upload(&args, options.clone(), &mut progress).await
            }
            Some(Command::Delete { package, version }) => {
                delete::delete(&args, package.clone(), version.clone(), &mut progress).await
            }
        }
    };
    let result = if is_maintenance {
        tokio::select! {
            result = operation => result,
            signal = tokio::signal::ctrl_c() => match signal {
                Ok(()) => Err(Error::Cancelled),
                Err(error) => Err(Error::Io(error)),
            },
        }
    } else {
        operation.await
    };
    match result {
        Ok(()) => {
            if interactive {
                let _ = cliclack::outro("Done.");
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if let Some(progress) = &progress {
                progress.clear();
            }
            let prompt_cancelled = matches!(
                &error, Error::Io(error) if error.kind() == std::io::ErrorKind::Interrupted
            );
            // Cliclack already closes the form when a prompt is cancelled.
            if interactive && !prompt_cancelled {
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Cancelled."
                } else {
                    "Operation failed."
                });
            }
            if !prompt_cancelled {
                eprintln!("{:?}", miette::Report::new(error));
            }
            ExitCode::FAILURE
        }
    }
}

async fn connect(args: &Args) -> Result<Storage, Error> {
    args.connection.validate()?;
    let container = args.connection.connect().await?;
    container.check_access().await?;
    if cli::interactive() && !matches!(args.command, Some(Command::Serve)) {
        let connection = args.connection.clone();
        if let Err(error) =
            tokio::task::spawn_blocking(move || connections::remember(&connection)).await?
        {
            tracing::warn!(%error, "could not save recent connection");
        }
    }
    Ok(container)
}

async fn rebuild(args: &Args, full: bool) -> Result<(), Error> {
    let container = connect(args).await?;
    let count = rrepo_server::repository::rebuild(&container, full).await?;
    tracing::info!(packages = count, "rebuilt repository indexes");
    Ok(())
}

async fn show_lock(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    match rrepo_server::repository::lock::owner(&container).await? {
        Some(owner) => println!("Writer lock owner: {owner}"),
        None => println!("No writer lock"),
    }
    Ok(())
}

async fn unlock(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    rrepo_server::repository::lock::unlock(&container).await?;
    tracing::info!("writer lock cleared");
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
    tracing::info!(address = %listener.local_addr()?, bucket = args.connection.bucket.as_deref(), "serving read-only blobs");
    axum::serve(listener, rrepo_server::router(container))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
