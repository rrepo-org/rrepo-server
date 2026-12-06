use std::{io::ErrorKind, num::NonZeroUsize};

use rrepo_server::repository::lock::owner;

use super::interruptible;
use crate::{
    Error,
    cli::interactive,
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(
    repository_config: Option<RepositoryConfig>,
    storage_concurrency: NonZeroUsize,
) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · lock")?;
    }
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let storage_client = connect(repository_config, storage_concurrency).await?;

        Ok(owner(&storage_client).await?)
    })
    .await;
    match result {
        Ok(owner) => {
            let message = match owner {
                Some(owner) => format!("Writer lock owner: {owner}"),
                None => "No writer lock".into(),
            };
            if interactive() {
                cliclack::outro(message)?;
            } else {
                println!("{message}");
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Lock inspection cancelled."
                } else {
                    "Lock inspection failed."
                });
            }
            Err(error)
        }
    }
}
