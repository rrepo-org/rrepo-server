use r_metadata::Version;
use rrepo_server::repository;

use crate::{
    Error,
    cli::interactive,
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(
    repository_config: Option<RepositoryConfig>,
    package: Option<String>,
    version: Option<Version>,
) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("Delete package versions")?;
    }
    let mut progress = None;
    let result = super::interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        if (package.is_none() || version.is_none()) && !interactive() {
            return Err(Error::InputRequired(
                "delete requires a package name and version".into(),
            ));
        }
        let storage_client = connect(repository_config).await?;

        let packages = if let (Some(package), Some(version)) = (package, version) {
            vec![(package, version)]
        } else {
            let choices = repository::delete::choices(&storage_client).await?;
            if choices.is_empty() {
                cliclack::log::info("Repository has no packages to delete.")?;
                return Ok(());
            }
            tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
                cliclack::log::info(
                    "Type to filter, Space to select, Enter to delete the selected versions.",
                )?;
                let mut select =
                    cliclack::multiselect("Package versions to delete (source and all binaries)")
                        .filter_mode()
                        .max_rows(10);
                for (package, version) in choices {
                    let label = format!("{package} {version}");
                    select = select.item((package, version), label, "");
                }
                select.interact()
            })
            .await??
        };
        if interactive() {
            progress = Some(cliclack::progress_bar(1));
        }
        let progress = progress.as_ref();
        if let Some(progress) = progress {
            progress.start("Waiting for repository writer lock");
        }
        let count = repository::delete::delete(&storage_client, &packages, progress).await?;
        if let Some(progress) = progress {
            progress.stop(format!(
                "Archives deleted: {count}; affected indexes rebuilt."
            ));
        } else {
            tracing::info!(
                artifacts = count,
                "delete complete; affected indexes rebuilt"
            );
        }
        Ok(())
    })
    .await;
    if let Some(progress) = &progress {
        progress.clear();
    }
    if interactive() {
        match &result {
            Ok(()) => cliclack::outro("Deletion complete.")?,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Deletion cancelled."
                } else {
                    "Deletion failed."
                });
            }
        }
    }
    result
}
