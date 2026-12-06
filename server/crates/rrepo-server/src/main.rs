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
    let is_maintenance = !matches!(args.command, Command::Serve);
    let interactive = cli::interactive() && is_maintenance;
    let show_progress =
        interactive && matches!(args.command, Command::Upload(_) | Command::Delete { .. });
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
    match commands::run(args).await {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error.into()),
    }
}
