use rrepo_server::repository;

use crate::{
    Error,
    cli::{self, Args},
    connect,
};

pub(crate) async fn delete(args: &Args, mut paths: Vec<String>) -> Result<(), Error> {
    if paths.is_empty() && !cli::interactive() {
        return Err(Error::InputRequired(
            "delete requires at least one repository archive path".into(),
        ));
    }
    let storage = connect(args).await?;
    if paths.is_empty() {
        let choices = repository::delete::choices(&storage).await?;
        if choices.is_empty() {
            tracing::info!("repository has no archives to delete");
            return Ok(());
        }
        paths = tokio::task::spawn_blocking(move || -> Result<Vec<String>, std::io::Error> {
            cliclack::intro("Delete packages")?;
            let mut select = cliclack::multiselect("Archives to delete").filter_mode();
            for path in choices {
                select = select.item(path.clone(), path, "");
            }
            select.interact()
        })
        .await??;
    }
    let count = repository::delete::delete(&storage, &paths).await?;
    tracing::info!(
        packages = count,
        "delete complete; affected indexes rebuilt"
    );
    Ok(())
}
