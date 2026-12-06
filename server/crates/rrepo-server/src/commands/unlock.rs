use crate::{Error, cli::Args, connections::connect};

pub(crate) async fn run(args: Args) -> Result<(), Error> {
    let interactive = crate::cli::interactive();
    if interactive {
        cliclack::intro("Clear writer lock")?;
    }
    let result = super::interruptible(async {
        let args = tokio::task::spawn_blocking(move || crate::connections::resolve(args)).await??;
        let container = connect(&args).await?;
        rrepo_server::repository::lock::unlock(&container).await?;
        tracing::info!("writer lock cleared");
        Ok(())
    })
    .await;
    if interactive {
        match &result {
            Ok(()) => cliclack::outro("Writer lock cleared.")?,
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                // Keep the operational error if terminal output also fails.
                let _ = cliclack::outro_cancel(if matches!(error, Error::Cancelled) {
                    "Unlock cancelled."
                } else {
                    "Unlock failed."
                });
            }
        }
    }
    result
}
