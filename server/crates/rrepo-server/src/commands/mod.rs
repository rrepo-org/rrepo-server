pub(crate) mod delete;
pub(crate) mod lock;
pub(crate) mod rebuild;
pub(crate) mod serve;
pub(crate) mod unlock;
pub(crate) mod upload;

use crate::{
    Error,
    cli::{Args, Command},
    connections,
};

pub(crate) async fn run(
    args: Args,
    progress: &mut Option<cliclack::ProgressBar>,
) -> Result<(), Error> {
    let args = tokio::task::spawn_blocking(move || connections::resolve(args)).await??;
    match &args.command {
        None => unreachable!("missing command handled before dispatch"),
        Some(Command::Serve) => serve::run(&args).await,
        Some(Command::Rebuild { full }) => rebuild::run(&args, *full).await,
        Some(Command::Lock) => lock::run(&args).await,
        Some(Command::Unlock) => unlock::run(&args).await,
        Some(Command::Upload(options)) => upload::run(&args, options.clone(), progress).await,
        Some(Command::Delete { package, version }) => {
            delete::run(&args, package.clone(), version.clone(), progress).await
        }
    }
}
