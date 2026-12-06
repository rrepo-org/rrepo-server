use std::num::NonZeroUsize;

use crate::{Error, connection::RepositoryConfig};
use tokio::net::TcpListener;

pub(crate) async fn run(
    repository_config: Option<RepositoryConfig>,
    storage_concurrency: NonZeroUsize,
    listen: std::net::SocketAddr,
) -> Result<(), Error> {
    let repository_config = repository_config.ok_or_else(|| {
        Error::InputRequired("serve requires explicit connection settings".into())
    })?;
    let storage_client = repository_config.connect(storage_concurrency).await?;
    storage_client.check_access().await?;
    let listener = TcpListener::bind(listen).await?;
    #[cfg(unix)]
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let shutdown = async move {
        #[cfg(unix)]
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    };
    tracing::info!(address = %listener.local_addr()?, bucket = repository_config.bucket(), "serving read-only blobs");
    axum::serve(listener, rrepo_server::router(storage_client))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
