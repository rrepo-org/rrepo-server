use crate::{Error, cli::Connection, connections::connect};

pub(crate) async fn run(connection: Connection, full: bool) -> Result<(), Error> {
    let interactive = crate::cli::interactive();
    if interactive {
        cliclack::intro("Rebuild indexes")?;
    }
    let result = super::interruptible(async {
        let connection =
            tokio::task::spawn_blocking(move || crate::connections::resolve(connection)).await??;
        let container = connect(&connection).await?;
        if interactive
            && let Err(error) =
                tokio::task::spawn_blocking(move || crate::connections::remember(connection))
                    .await?
        {
            tracing::warn!(%error, "could not save recent connection");
        }
        let count = rrepo_server::repository::rebuild(&container, full).await?;
        tracing::info!(packages = count, "rebuilt repository indexes");
        Ok(())
    })
    .await;
    if interactive {
        match &result {
            Ok(()) => cliclack::outro("Indexes rebuilt.")?,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Rebuild cancelled."
                } else {
                    "Rebuild failed."
                });
            }
        }
    }
    result
}
