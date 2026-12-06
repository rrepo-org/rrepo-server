use crate::{
    Error,
    cli::interactive,
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(repository_config: Option<RepositoryConfig>) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("Clear writer lock")?;
    }
    let result = super::interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let storage_client = connect(repository_config).await?;

        rrepo_server::repository::lock::unlock(&storage_client).await?;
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
