use std::{io::IsTerminal, net::SocketAddr, path::PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use r_metadata::Version;
use rrepo_server::repository::{RSeries, upload::ArtifactKind};
use rrepo_server::storage::{self, Storage};
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Provider {
    Azure,
    S3,
}

#[derive(Parser)]
#[command(version, about = "Bucket-backed R repository")]
pub(crate) struct Args {
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
    /// Address on which to serve HTTP.
    #[arg(long, env = "RREPO_LISTEN", default_value = "127.0.0.1:8080")]
    pub(crate) listen: SocketAddr,
    /// Object storage provider.
    #[arg(long, env = "RREPO_STORAGE", value_enum)]
    storage: Provider,
    /// Existing S3 bucket or Azure blob container.
    #[arg(long, env = "RREPO_BUCKET")]
    pub(crate) bucket: String,
    /// Override the service URL; include the account path for Azurite.
    #[arg(long, env = "RREPO_ENDPOINT")]
    endpoint: Option<Url>,
    /// Azure storage account name (not a tenant or subscription).
    #[arg(long, env = "RREPO_AZURE_STORAGE_ACCOUNT")]
    azure_storage_account: Option<String>,
    /// Additional trusted PEM certificate for a custom Azure endpoint.
    #[arg(long, env = "RREPO_AZURE_CA_CERT")]
    azure_ca_cert: Option<PathBuf>,
    /// Use path-style S3 addressing, for example with a local emulator.
    #[arg(long, env = "RREPO_S3_FORCE_PATH_STYLE")]
    s3_force_path_style: bool,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Upload source and binary archives, inferring each artifact's target.
    Upload(UploadArgs),
    /// Delete a package version, or select multiple versions interactively, across all targets.
    Delete {
        /// Package name. Select interactively if omitted.
        #[arg(requires = "version")]
        package: Option<String>,
        /// Package version to remove from every target.
        #[arg(requires = "package")]
        version: Option<Version>,
    },
    /// Show the current writer lock owner, without acquiring a lock.
    Lock,
    /// Clear the current lock. Stop its previous writer before using this command.
    Unlock,
    /// Regenerate source and binary indexes from saved descriptions.
    Rebuild {
        /// Re-extract all descriptions from archives before rebuilding indexes.
        #[arg(long)]
        full: bool,
    },
}

#[derive(Clone, clap::Args)]
pub(crate) struct UploadArgs {
    /// One local package archive. Omit to select multiple files interactively.
    pub(crate) file: Option<PathBuf>,
    /// Replace existing artifacts; otherwise an existing destination is an error.
    #[arg(long)]
    pub(crate) force: bool,
    /// Requested artifact kind; conflicting metadata is an error.
    #[arg(long, value_enum, requires = "file")]
    pub(crate) kind: Option<ArtifactKind>,
    /// Requested macOS platform; conflicting metadata is an error.
    #[arg(long, requires = "file")]
    pub(crate) platform: Option<String>,
    /// Linux distro label (for example noble); architecture comes from the archive.
    #[arg(long, requires = "file")]
    pub(crate) linux_distro: Option<String>,
    /// Requested binary R major.minor series; conflicting metadata is an error.
    #[arg(long, requires = "file")]
    pub(crate) r_series: Option<RSeries>,
}

pub(crate) fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

#[derive(Debug, thiserror::Error, miette::Diagnostic)]
#[error("invalid configuration: {0}")]
pub(crate) struct ConfigError(&'static str);

impl Args {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        if self.endpoint.as_ref().is_some_and(|endpoint| {
            !matches!(endpoint.scheme(), "http" | "https")
                || endpoint.host_str().is_none()
                || !endpoint.username().is_empty()
                || endpoint.password().is_some()
                || endpoint.query().is_some()
                || endpoint.fragment().is_some()
        }) {
            return Err(ConfigError(
                "endpoint must be an HTTP(S) URL without credentials, query, or fragment",
            ));
        }
        if self.bucket.trim().is_empty() || self.bucket.contains('/') {
            return Err(ConfigError(
                "bucket must be a nonempty bucket or container name",
            ));
        }
        match self.storage {
            Provider::Azure => {
                if self.azure_storage_account.as_ref().is_none_or(|account| {
                    account.is_empty()
                        || !account
                            .bytes()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                }) {
                    return Err(ConfigError(
                        "Azure requires --azure-storage-account with a valid storage account name",
                    ));
                }
                if self.s3_force_path_style {
                    return Err(ConfigError("--s3-force-path-style requires S3"));
                }
            }
            Provider::S3 => {
                if self.azure_storage_account.is_some() || self.azure_ca_cert.is_some() {
                    return Err(ConfigError("Azure options require --storage azure"));
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn connect(&self) -> Result<Storage, super::Error> {
        match self.storage {
            Provider::Azure => {
                let account = self
                    .azure_storage_account
                    .as_deref()
                    .ok_or(ConfigError("Azure storage account is required"))?;
                let endpoint = self.endpoint.clone().map_or_else(
                    || {
                        Url::parse(&format!("https://{account}.blob.core.windows.net"))
                            .map_err(|_| ConfigError("invalid Azure storage account"))
                    },
                    Ok,
                )?;
                Ok(storage::azure_client(
                    endpoint,
                    &self.bucket,
                    self.azure_ca_cert.as_deref(),
                )?)
            }
            Provider::S3 => Ok(storage::s3_client(
                self.bucket.clone(),
                self.endpoint.as_ref().map(Url::as_str),
                self.s3_force_path_style,
            )
            .await),
        }
    }
}
