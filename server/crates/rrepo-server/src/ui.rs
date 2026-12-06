//! Terminal presentation and completion for CLI operations.

use crate::{Error, cli::Command};
use miette::IntoDiagnostic;
use std::process::ExitCode;

pub(crate) fn init_tracing(show_progress: bool) {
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
}

pub(crate) fn intro(command: Option<&Command>) -> std::io::Result<()> {
    cliclack::intro(match command {
        Some(Command::Upload(_)) => "Upload packages",
        Some(Command::Delete { .. }) => "Delete package versions",
        _ => "Repository maintenance",
    })
}

pub(crate) fn finish(
    result: Result<(), Error>,
    interactive: bool,
    progress: Option<&cliclack::ProgressBar>,
) -> miette::Result<ExitCode> {
    match result {
        Ok(()) => {
            if interactive {
                cliclack::outro("Done.").into_diagnostic()?;
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            if let Some(progress) = progress {
                progress.clear();
            }
            // Cliclack already reports cancellation and closes its prompt.
            if matches!(&error, Error::Io(error) if error.kind() == std::io::ErrorKind::Interrupted)
            {
                return Ok(ExitCode::FAILURE);
            }
            if interactive {
                // Preserve the original operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Cancelled."
                } else {
                    "Operation failed."
                });
            }
            Err(error.into())
        }
    }
}
