use r_metadata::Version;
use rrepo_server::repository;

use crate::{
    Error,
    cli::{self, Args},
    connect,
};

pub(crate) async fn delete(
    args: &Args,
    package: Option<String>,
    version: Option<Version>,
) -> Result<(), Error> {
    if (package.is_none() || version.is_none()) && !cli::interactive() {
        return Err(Error::InputRequired(
            "delete requires a package name and version".into(),
        ));
    }
    let storage = connect(args).await?;
    let packages = if let (Some(package), Some(version)) = (package, version) {
        vec![(package, version)]
    } else {
        let choices = repository::delete::choices(&storage).await?;
        if choices.is_empty() {
            tracing::info!("repository has no packages to delete");
            return Ok(());
        }
        tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
            cliclack::intro("Delete package versions")?;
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
    let count = repository::delete::delete(&storage, &packages).await?;
    tracing::info!(
        artifacts = count,
        "delete complete; affected indexes rebuilt"
    );
    Ok(())
}
