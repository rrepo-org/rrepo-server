pub(crate) mod delete;
pub(crate) mod lock;
pub(crate) mod rebuild;
pub(crate) mod serve;
pub(crate) mod unlock;
pub(crate) mod upload;

use crate::{
    Error,
    cli::{Args, Command},
};
use std::future::Future;

pub(crate) async fn run(args: Args) -> Result<(), Error> {
    match &args.command {
        Command::Serve => serve::run(&args).await,
        Command::Rebuild { full } => {
            let full = *full;
            rebuild::run(args, full).await
        }
        Command::Lock => lock::run(args).await,
        Command::Unlock => unlock::run(args).await,
        Command::Upload(options) => {
            let options = options.clone();
            upload::run(args, options).await
        }
        Command::Delete { package, version } => {
            let (package, version) = (package.clone(), version.clone());
            delete::run(args, package, version).await
        }
    }
}

// Cancel the work, then return to the command so it can finish its own form.
fn interruptible(
    operation: impl Future<Output = Result<(), Error>>,
) -> impl Future<Output = Result<(), Error>> {
    let operation = Box::pin(operation);
    async move {
        tokio::select! {
            result = operation => result,
            signal = tokio::signal::ctrl_c() => match signal {
                Ok(()) => Err(Error::Cancelled),
                Err(error) => Err(Error::Io(error)),
            },
        }
    }
}
