mod cli;
mod commands;
mod connection;
mod error;

use std::process::ExitCode;

use clap::Parser;
use rrepo_server::storage;

use cli::{Args, Command, interactive};
use error::Error;

#[tokio::main]
async fn main() -> miette::Result<ExitCode> {
    let Args { command } = Args::parse();
    let default_filter = match &command {
        Command::Upload(_) | Command::Delete(_) | Command::Rebuild(_) if interactive() => "warn",
        _ => "rrepo_server=info",
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_filter.into()),
        )
        .init();
    let result = match command {
        Command::Serve(args) => commands::serve::run(args).await,
        Command::Rebuild(args) => commands::rebuild::run(args).await,
        Command::Lock(args) => commands::lock::run(args).await,
        Command::Unlock(args) => commands::unlock::run(args).await,
        Command::Upload(args) => commands::upload::run(args).await,
        Command::Delete(args) => commands::delete::run(args).await,
    };
    match result {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error.into()),
    }
}
