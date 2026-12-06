use crate::{Error, cli::Args, connections::connect};

pub(crate) async fn run(args: &Args, full: bool) -> Result<(), Error> {
    let container = connect(args).await?;
    let count = rrepo_server::repository::rebuild(&container, full).await?;
    tracing::info!(packages = count, "rebuilt repository indexes");
    Ok(())
}
