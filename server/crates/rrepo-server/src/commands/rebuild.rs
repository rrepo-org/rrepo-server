use std::io::ErrorKind;

use rrepo_server::repository::rebuild;

use super::{
    interruptible,
    progress::{Operation, Progress},
};
use crate::{
    Error,
    cli::{RebuildArgs, interactive},
    connection::{connect, resolve},
};
use rrepo_server::repository::progress::Observer;

pub(crate) async fn run(args: RebuildArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · rebuild")?;
    }
    let mut progress = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        if interactive() {
            progress = Some(Progress::new(Operation::Rebuild { full: args.full }));
        }
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;
        let reporter = progress.as_ref().map(|progress| progress as &dyn Observer);
        Ok(rebuild(&storage_client, args.full, reporter).await?)
    })
    .await;
    if let Some(progress) = &progress {
        match &result {
            Ok(_) => progress.group.stop(),
            Err(Error::Cancelled) => progress.group.cancel(),
            Err(_) => progress.group.error("Rebuild stopped"),
        }
    }
    match result {
        Ok(count) => {
            if interactive() {
                cliclack::outro(format!("Indexes rebuilt for {count} archives."))?;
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
