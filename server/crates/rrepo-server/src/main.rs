mod cli;
mod commands;
mod connection;
mod error;

use std::process::ExitCode;

use clap::Parser;
use rrepo_server::storage;

use cli::{Args, Command, interactive};
use connection::RepositoryConfig;
use error::Error;

#[tokio::main]
async fn main() -> miette::Result<ExitCode> {
    let Args {
        command,
        repository,
        listen,
    } = Args::parse();
    let repository_config = repository.map(RepositoryConfig::try_from).transpose()?;
    let default_filter = match &command {
        Command::Upload(_) | Command::Delete { .. } if interactive() => "warn",
        _ => "rrepo_server=info",
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_filter.into()),
        )
        .init();
    let result = match command {
        Command::Serve => commands::serve::run(repository_config, listen).await,
        Command::Rebuild { full } => commands::rebuild::run(repository_config, full).await,
        Command::Lock => commands::lock::run(repository_config).await,
        Command::Unlock => commands::unlock::run(repository_config).await,
        Command::Upload(options) => commands::upload::run(repository_config, options).await,
        Command::Delete { package, version } => {
            commands::delete::run(repository_config, package, version).await
        }
    };
    match result {
        Ok(()) => Ok(ExitCode::SUCCESS),
        Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {
            Ok(ExitCode::FAILURE)
        }
        Err(error) => Err(error.into()),
    }
}
