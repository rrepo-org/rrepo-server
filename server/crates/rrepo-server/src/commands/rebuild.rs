use std::io::ErrorKind;

use rrepo_server::repository::rebuild;

use super::interruptible;
use crate::{
    Error,
    cli::{RebuildArgs, interactive},
    connection::{connect, resolve},
};

pub(crate) async fn run(args: RebuildArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · rebuild")?;
    }
    let mut progress = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        if interactive() {
            progress = Some(cliclack::multi_progress(if args.full {
                "Full rebuild"
            } else {
                "Rebuild"
            }));
        }
        let connecting = progress.as_ref().map(|group| {
            let bar = group.add(cliclack::spinner());
            bar.start("Connecting to repository");
            bar
        });
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;
        if let Some(bar) = connecting {
            bar.clear();
        }
        Ok(rebuild(&storage_client, args.full, progress.as_ref()).await?)
    })
    .await;
    if let Some(progress) = &progress {
        match &result {
            Ok(_) => progress.stop(),
            Err(Error::Cancelled) => progress.cancel(),
            Err(_) => progress.error("Rebuild stopped"),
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
