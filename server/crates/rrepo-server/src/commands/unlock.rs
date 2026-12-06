use std::{io::ErrorKind, num::NonZeroUsize};

use rrepo_server::repository::lock::unlock;

use super::interruptible;
use crate::{
    Error,
    cli::{LockArgs, interactive},
    connection::{connect, resolve},
};

pub(crate) async fn run(args: LockArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · unlock")?;
    }
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.repository)).await??;
        let storage_client = connect(repository_config, NonZeroUsize::new(8).unwrap()).await?;

        unlock(&storage_client).await?;
        Ok(())
    })
    .await;
    match result {
        Ok(()) => {
            if interactive() {
                cliclack::outro("Writer lock cleared.")?;
            } else {
                tracing::info!("writer lock cleared");
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Unlock cancelled."
                } else {
                    "Unlock failed."
                });
            }
            Err(error)
        }
    }
}
