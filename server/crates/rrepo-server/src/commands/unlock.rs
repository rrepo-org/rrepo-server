use crate::{Error, cli::Args, connections::connect};

pub(crate) async fn run(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    rrepo_server::repository::lock::unlock(&container).await?;
    tracing::info!("writer lock cleared");
    Ok(())
}
