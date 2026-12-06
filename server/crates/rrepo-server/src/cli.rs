use std::{
    io::{IsTerminal, stderr, stdin},
    net::SocketAddr,
    num::NonZeroUsize,
    path::PathBuf,
};

use clap::{Parser, Subcommand};
use r_metadata::Version;
use rrepo_server::repository::{RSeries, upload::ArtifactKind};
use url::Url;

use crate::connection::{Provider, parse_endpoint};

#[derive(Parser)]
#[command(version, about = "Bucket-backed R repository")]
pub(crate) struct Args {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, clap::Args)]
#[group(requires_all = ["storage", "bucket"])]
pub(crate) struct RepositoryArgs {
    /// Object storage provider.
    #[arg(long, env = "RREPO_STORAGE", value_enum, required = false)]
    pub(crate) storage: Provider,
    /// Existing S3 bucket or Azure blob container.
    #[arg(long, env = "RREPO_BUCKET", required = false)]
    pub(crate) bucket: String,
    /// Override the service URL; include the account path for Azurite.
    #[arg(long, env = "RREPO_ENDPOINT", value_parser = parse_endpoint)]
    pub(crate) endpoint: Option<Url>,
    /// Azure storage account name (not a tenant or subscription).
    #[arg(
        long,
        env = "RREPO_AZURE_STORAGE_ACCOUNT",
        required_if_eq("storage", "azure"),
        conflicts_with = "s3_force_path_style"
    )]
    pub(crate) azure_storage_account: Option<String>,
    /// Additional trusted PEM certificate for a custom Azure endpoint.
    #[arg(
        long,
        env = "RREPO_AZURE_CA_CERT",
        requires = "azure_storage_account",
        conflicts_with = "s3_force_path_style"
    )]
    pub(crate) azure_ca_cert: Option<PathBuf>,
    /// Use path-style S3 addressing, for example with a local emulator.
    #[arg(long, env = "RREPO_S3_FORCE_PATH_STYLE")]
    pub(crate) s3_force_path_style: bool,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Start the read-only HTTP server.
    Serve(ServeArgs),
    /// Upload source and binary archives, inferring each artifact's target.
    Upload(UploadArgs),
    /// Delete a package version, or select multiple versions interactively, across all targets.
    Delete(DeleteArgs),
    /// Show the current writer lock owner, without acquiring a lock.
    Lock(LockArgs),
    /// Clear the current lock. Stop its previous writer before using this command.
    Unlock(LockArgs),
    /// Regenerate source and binary indexes from saved descriptions.
    Rebuild(RebuildArgs),
}

#[derive(clap::Args)]
#[command(group(clap::ArgGroup::new("serve_repository").args(["storage"]).required(true)))]
pub(crate) struct ServeArgs {
    #[command(flatten)]
    pub(crate) repository: RepositoryArgs,
    /// Maximum simultaneous storage operations.
    #[arg(long, env = "RREPO_STORAGE_CONCURRENCY", default_value = "8")]
    pub(crate) storage_concurrency: NonZeroUsize,
    /// Address on which to serve HTTP.
    #[arg(long, env = "RREPO_LISTEN", default_value = "127.0.0.1:8080")]
    pub(crate) listen: SocketAddr,
}

#[derive(clap::Args)]
pub(crate) struct ClientArgs {
    #[command(flatten)]
    pub(crate) repository: Option<RepositoryArgs>,
    /// Maximum simultaneous storage operations and rebuild archive jobs.
    #[arg(long, env = "RREPO_STORAGE_CONCURRENCY", default_value = "8")]
    pub(crate) storage_concurrency: NonZeroUsize,
}

#[derive(clap::Args)]
pub(crate) struct LockArgs {
    #[command(flatten)]
    pub(crate) repository: Option<RepositoryArgs>,
}

#[derive(clap::Args)]
pub(crate) struct DeleteArgs {
    #[command(flatten)]
    pub(crate) client: ClientArgs,
    /// Package name. Select interactively if omitted.
    #[arg(requires = "version")]
    pub(crate) package: Option<String>,
    /// Package version to remove from every target.
    #[arg(requires = "package")]
    pub(crate) version: Option<Version>,
}

#[derive(clap::Args)]
pub(crate) struct RebuildArgs {
    #[command(flatten)]
    pub(crate) client: ClientArgs,
    /// Re-extract all descriptions from archives before rebuilding indexes.
    #[arg(long)]
    pub(crate) full: bool,
}

#[derive(clap::Args)]
pub(crate) struct UploadArgs {
    #[command(flatten)]
    pub(crate) client: ClientArgs,
    #[command(flatten)]
    pub(crate) options: UploadOptions,
}

#[derive(clap::Args)]
pub(crate) struct UploadOptions {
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
