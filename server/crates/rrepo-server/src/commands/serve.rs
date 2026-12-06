use crate::{Error, cli::Connection};
use tokio::net::TcpListener;

pub(crate) async fn run(connection: Connection, listen: std::net::SocketAddr) -> Result<(), Error> {
    connection.validate()?;
    let container = connection.connect().await?;
    container.check_access().await?;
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
    tracing::info!(address = %listener.local_addr()?, bucket = connection.bucket.as_deref(), "serving read-only blobs");
    axum::serve(listener, rrepo_server::router(container))
        .with_graceful_shutdown(shutdown)
        .await?;
    Ok(())
}
