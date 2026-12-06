use crate::{
    Error,
    cli::interactive,
    connection::Connection,
    connections::{connect, resolve},
};

pub(crate) async fn run(connection: Option<Connection>) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("Clear writer lock")?;
    }
    let result = super::interruptible(async {
        let connection = tokio::task::spawn_blocking(move || resolve(connection)).await??;
        let container = connect(connection).await?;

        rrepo_server::repository::lock::unlock(&container).await?;
        tracing::info!("writer lock cleared");
        Ok(())
    })
    .await;
    if interactive() {
        match &result {
            Ok(()) => cliclack::outro("Writer lock cleared.")?,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Unlock cancelled."
                } else {
                    "Unlock failed."
                });
            }
        }
    }
    result
}
