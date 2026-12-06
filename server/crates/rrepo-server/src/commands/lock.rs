use crate::{
    Error,
    cli::interactive,
    connection::{RepositoryConfig, connect, resolve},
};

pub(crate) async fn run(repository_config: Option<RepositoryConfig>) -> Result<(), Error> {
    if interactive() {
        cliclack::intro("Repository writer lock")?;
    }
    let result = super::interruptible(async {
        let repository_config =
            tokio::task::spawn_blocking(move || resolve(repository_config)).await??;
        let storage_client = connect(repository_config).await?;

        let message = match rrepo_server::repository::lock::owner(&storage_client).await? {
            Some(owner) => format!("Writer lock owner: {owner}"),
            None => "No writer lock".into(),
        };
        if interactive() {
            cliclack::outro(message)?;
        } else {
            println!("{message}");
        }
        Ok(())
    })
    .await;
    if interactive() {
        match &result {
            Ok(()) => {}
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Lock inspection cancelled."
                } else {
                    "Lock inspection failed."
                });
            }
        }
    }
    result
}
