mod cli;
mod commands;
mod connections;
mod error;
mod ui;

use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use miette::IntoDiagnostic;
use rrepo_server::storage;

use cli::{Args, Command};
use error::Error;

#[tokio::main]
async fn main() -> miette::Result<ExitCode> {
    let args = Args::parse();
    if args.command.is_none() {
        Args::command().print_help().into_diagnostic()?;
        return Ok(ExitCode::SUCCESS);
    }
    let is_maintenance = !matches!(args.command, Some(Command::Serve));
    let interactive = cli::interactive() && is_maintenance;
    ui::init_tracing(
        interactive
            && matches!(
                args.command,
                Some(Command::Upload(_) | Command::Delete { .. })
            ),
    );
    if interactive {
        ui::intro(args.command.as_ref()).into_diagnostic()?;
    }
    let mut progress = None;
    let operation = commands::run(args, &mut progress);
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
    ui::finish(result, interactive, progress.as_ref())
}
