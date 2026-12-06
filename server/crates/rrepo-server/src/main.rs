mod cli;
mod commands;
mod connections;
mod error;

use std::process::ExitCode;

use clap::Parser;
use rrepo_server::storage;

use cli::{Args, Command};
use error::Error;

#[tokio::main]
async fn main() -> miette::Result<ExitCode> {
    let args = Args::parse();
    let default_filter = match &args.command {
        Command::Upload(_) | Command::Delete { .. } if cli::interactive() => "warn",
        _ => "rrepo_server=info",
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_filter.into()),
        )
        .init();
    match commands::run(args).await {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error.into()),
    }
}
