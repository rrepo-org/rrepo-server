use crate::{
    Error,
    cli::interactive,
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(
    repository_config: Option<RepositoryConfig>,
    full: bool,
) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("Rebuild indexes")?;
    }
    let result = super::interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let storage_client = connect(repository_config).await?;

        let count = rrepo_server::repository::rebuild(&storage_client, full).await?;
        tracing::info!(packages = count, "rebuilt repository indexes");
        Ok(())
    })
    .await;
    if interactive() {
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
