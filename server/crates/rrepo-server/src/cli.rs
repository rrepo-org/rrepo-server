use std::{
    io::{IsTerminal, stderr, stdin},
    net::SocketAddr,
    path::PathBuf,
};

use clap::{Parser, Subcommand, ValueEnum};
use r_metadata::Version;
use rrepo_server::repository::{RSeries, upload::ArtifactKind};
use serde::Deserialize;
use url::Url;

use crate::connection::{ConfigError, Connection, parse_account, parse_bucket, parse_endpoint};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Azure,
    S3,
}

#[derive(Parser)]
#[command(version, about = "Bucket-backed R repository")]
pub(crate) struct Args {
    #[command(subcommand)]
    pub(crate) command: Command,
    /// Address on which to serve HTTP.
    #[arg(long, env = "RREPO_LISTEN", default_value = "127.0.0.1:8080")]
    pub(crate) listen: SocketAddr,
    #[command(flatten)]
    pub(crate) connection: Option<ConnectionArgs>,
}

#[derive(Debug, clap::Args, Deserialize)]
#[group(requires_all = ["storage", "bucket"])]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub(crate) struct ConnectionArgs {
    /// Object storage provider.
    #[arg(long, env = "RREPO_STORAGE", value_enum, required = false)]
    storage: Provider,
    /// Existing S3 bucket or Azure blob container.
    #[arg(long, env = "RREPO_BUCKET", required = false, value_parser = parse_bucket)]
    bucket: String,
    /// Override the service URL; include the account path for Azurite.
    #[arg(long, env = "RREPO_ENDPOINT", value_parser = parse_endpoint)]
    endpoint: Option<Url>,
    /// Azure storage account name (not a tenant or subscription).
    #[arg(long, env = "RREPO_AZURE_STORAGE_ACCOUNT", required_if_eq("storage", "azure"), value_parser = parse_account, conflicts_with = "s3_force_path_style")]
    azure_storage_account: Option<String>,
    /// Additional trusted PEM certificate for a custom Azure endpoint.
    #[arg(
        long,
        env = "RREPO_AZURE_CA_CERT",
        requires = "azure_storage_account",
        conflicts_with = "s3_force_path_style"
    )]
    azure_ca_cert: Option<PathBuf>,
    /// Use path-style S3 addressing, for example with a local emulator.
    #[arg(long, env = "RREPO_S3_FORCE_PATH_STYLE")]
    #[serde(default)]
    s3_force_path_style: bool,
}

impl TryFrom<ConnectionArgs> for Connection {
    type Error = ConfigError;

    fn try_from(args: ConnectionArgs) -> Result<Self, Self::Error> {
        let bucket = parse_bucket(&args.bucket)?;
        let endpoint = args
            .endpoint
            .as_ref()
            .map(|url| parse_endpoint(url.as_str()))
            .transpose()?;
        match args.storage {
            Provider::Azure => {
                if args.s3_force_path_style {
                    return Err(ConfigError("--s3-force-path-style requires S3"));
                }
                let account = args
                    .azure_storage_account
                    .ok_or(ConfigError("Azure requires --azure-storage-account"))?;
                Ok(Self::Azure {
                    account: parse_account(&account)?,
                    bucket,
                    endpoint,
                    ca_cert: args.azure_ca_cert,
                })
            }
            Provider::S3 => {
                if args.azure_storage_account.is_some() || args.azure_ca_cert.is_some() {
                    return Err(ConfigError("Azure options require --storage azure"));
                }
                Ok(Self::S3 {
                    bucket,
                    endpoint,
                    force_path_style: args.s3_force_path_style,
                })
            }
        }
    }
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Start the read-only HTTP server.
    Serve,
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

#[derive(clap::Args)]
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
    /// Ubuntu release; architecture comes from the archive.
    #[arg(long, requires = "file", value_parser = ["resolute", "noble", "jammy"])]
    pub(crate) linux_distro: Option<String>,
    /// Requested binary R major.minor series; conflicting metadata is an error.
    #[arg(long, requires = "file")]
    pub(crate) r_series: Option<RSeries>,
}

pub(crate) fn interactive() -> bool {
    stdin().is_terminal() && stderr().is_terminal()
}
