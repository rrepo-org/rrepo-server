use crate::{Error, cli::Args, connections::connect};

pub(crate) async fn run(args: Args) -> Result<(), Error> {
    let interactive = crate::cli::interactive();
    if interactive {
        cliclack::intro("Repository writer lock")?;
    }
    let result = super::interruptible(async {
        let args = tokio::task::spawn_blocking(move || crate::connections::resolve(args)).await??;
        let container = connect(&args).await?;
        match rrepo_server::repository::lock::owner(&container).await? {
            Some(owner) => println!("Writer lock owner: {owner}"),
            None => println!("No writer lock"),
        }
        Ok(())
    })
    .await;
    if interactive {
        match &result {
            Ok(()) => cliclack::outro("Lock inspection complete.")?,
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
