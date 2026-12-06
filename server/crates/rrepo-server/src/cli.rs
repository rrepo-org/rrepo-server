use std::net::SocketAddr;

use azure_core::Url;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "Bucket-backed R source repository")]
pub(crate) struct Args {
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
    /// Address on which to serve HTTP.
    #[arg(long, env = "RREPO_LISTEN", default_value = "127.0.0.1:8080")]
    pub(crate) listen: SocketAddr,
    /// Blob service URL, including the account path when using Azurite.
    #[arg(long, env = "RREPO_BLOB_ENDPOINT")]
    pub(crate) endpoint: Url,
    /// Existing blob container to expose.
    #[arg(long, env = "RREPO_CONTAINER")]
    pub(crate) container: String,
    /// Storage account name.
    #[arg(long, env = "RREPO_STORAGE_ACCOUNT")]
    pub(crate) account: String,
    /// Storage account key.
    #[arg(long, env = "RREPO_STORAGE_KEY", hide_env_values = true)]
    pub(crate) access_key: String,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Regenerate indexes from saved descriptions.
    Rebuild {
        /// Re-extract all descriptions from archives before rebuilding indexes.
        #[arg(long)]
        full: bool,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("invalid configuration: {0}")]
pub(crate) struct ConfigError(&'static str);

impl Args {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        if !matches!(self.endpoint.scheme(), "http" | "https")
            || self.endpoint.host_str().is_none()
            || !self.endpoint.username().is_empty()
            || self.endpoint.password().is_some()
            || self.endpoint.query().is_some()
            || self.endpoint.fragment().is_some()
        {
            return Err(ConfigError(
                "endpoint must be an HTTP(S) URL without credentials, query, or fragment",
            ));
        }
        if self.account.trim().is_empty()
            || self.container.trim().is_empty()
            || self.access_key.trim().is_empty()
        {
            return Err(ConfigError("account, container, and key must not be empty"));
        }
        Ok(())
    }
}
