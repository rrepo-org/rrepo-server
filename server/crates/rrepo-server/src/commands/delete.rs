use std::io::ErrorKind;

use rrepo_server::repository;

use super::interruptible;
use crate::{
    Error,
    cli::{DeleteArgs, interactive},
    connection::{connect, resolve},
};

pub(crate) async fn run(args: DeleteArgs) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("rrepo-server · delete")?;
    }
    let mut progress = None;
    let result = interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(args.client.repository)).await??;
        let storage_client = connect(repository_config, args.client.storage_concurrency).await?;

        let packages = match (args.package, args.version) {
            (Some(package), Some(version)) => vec![(package, version)],
            (None, None) if interactive() => {
                let choices = repository::delete::choices(&storage_client).await?;
                if choices.is_empty() {
                    return Ok(0);
                }
                tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
                    cliclack::log::info("Type to filter · Space to select")?;
                    let mut select = cliclack::multiselect("Delete versions (source + binaries)")
                        .filter_mode()
                        .max_rows(10);
                    for (package, version) in choices {
                        let label = format!("{package} {version}");
                        select = select.item((package, version), label, "");
                    }
                    select.interact()
                })
                .await??
            }
            _ => {
                return Err(Error::InputRequired(
                    "delete requires a package name and version".into(),
                ));
            }
        };
        if interactive() {
            progress = Some(cliclack::progress_bar(1));
        }
        let progress = progress.as_ref();
        if let Some(progress) = progress {
            progress.start("Waiting for repository writer lock");
        }
        Ok(repository::delete::delete(&storage_client, &packages, progress).await?)
    })
    .await;
    if let Some(progress) = &progress {
        progress.clear();
    }
    match result {
        Ok(count) => {
            if interactive() {
                let message = match count {
                    0 => "No packages to delete.".into(),
                    _ => format!("Deleted {count} archives; indexes updated."),
                };
                cliclack::outro(message)?;
            } else {
                tracing::info!(
                    artifacts = count,
                    "delete complete; affected indexes rebuilt"
                );
            }
            Ok(())
        }
        Err(error) => {
            if interactive()
                && !matches!(&error, Error::Io(source) if source.kind() == ErrorKind::Interrupted)
            {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Deletion cancelled."
                } else {
                    "Deletion failed."
                });
            }
            Err(error)
        }
    }
}
