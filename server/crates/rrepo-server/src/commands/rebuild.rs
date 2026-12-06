use std::io::ErrorKind;

use rrepo_server::repository::rebuild;

use super::interruptible;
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
        cliclack::intro("rrepo-server · rebuild")?;
    }
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let storage_client = connect(repository_config).await?;

        Ok(rebuild(&storage_client, full).await?)
    })
    .await;
    match result {
        Ok(count) => {
            if interactive() {
                cliclack::outro(format!("Indexes rebuilt for {count} packages."))?;
            } else {
                tracing::info!(packages = count, "rebuilt repository indexes");
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Rebuild cancelled."
                } else {
                    "Rebuild failed."
                });
            }
            Err(error)
        }
    }
}
