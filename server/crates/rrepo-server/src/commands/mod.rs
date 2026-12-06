pub(crate) mod delete;
pub(crate) mod lock;
mod progress;
pub(crate) mod rebuild;
pub(crate) mod serve;
pub(crate) mod unlock;
pub(crate) mod upload;

use crate::Error;
use std::future::Future;

// Cancel the work, then return to the command so it can finish its own form.
fn interruptible<T>(
    operation: impl Future<Output = Result<T, Error>>,
) -> impl Future<Output = Result<T, Error>> {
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
