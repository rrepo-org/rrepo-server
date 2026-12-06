use crate::{Error, cli::Args, connections::connect};

pub(crate) async fn run(args: &Args) -> Result<(), Error> {
    let container = connect(args).await?;
    match rrepo_server::repository::lock::owner(&container).await? {
        Some(owner) => println!("Writer lock owner: {owner}"),
        None => println!("No writer lock"),
    }
    Ok(())
}
