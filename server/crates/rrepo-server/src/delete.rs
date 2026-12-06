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
    let (package, version) = match (package, version) {
        (Some(package), Some(version)) => (package, version),
        _ => {
            let choices = repository::delete::choices(&storage).await?;
            if choices.is_empty() {
                tracing::info!("repository has no packages to delete");
                return Ok(());
            }
            tokio::task::spawn_blocking(move || -> Result<_, std::io::Error> {
                cliclack::intro("Delete a package version")?;
                let mut select =
                    cliclack::select("Package version to delete (source and all binaries)")
                        .filter_mode();
                for (package, version) in choices {
                    let label = format!("{package} {version}");
                    select = select.item((package, version), label, "");
                }
                select.interact()
            })
            .await??
        }
    };
    let count = repository::delete::delete(&storage, &package, &version).await?;
    tracing::info!(
        artifacts = count,
        "delete complete; affected indexes rebuilt"
    );
    Ok(())
}
