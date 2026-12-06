//! Local connection history; credentials remain with the storage SDKs.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::{
    Error,
    cli::{self, Args, Command, Connection, Provider},
    storage::Storage,
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct History {
    connections: Vec<Connection>,
}

fn path() -> Result<PathBuf, Error> {
    ProjectDirs::from("org", "rrepo", "rrepo-server")
        .map(|dirs| dirs.config_dir().join("connections.toml"))
        .ok_or_else(|| Error::History("cannot locate the user config directory".into()))
}

fn read(path: &Path) -> Result<History, Error> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(History::default()),
        Err(error) => return Err(error.into()),
    };
    let history: History = toml::from_str(&text)
        .map_err(|error| Error::History(format!("{}: {error}", path.display())))?;
    for connection in &history.connections {
        connection
            .validate()
            .map_err(|error| Error::History(format!("{}: {error}", path.display())))?;
    }
    Ok(history)
}

pub(crate) fn resolve(mut args: Args) -> Result<Args, Error> {
    let missing = args.connection.storage.is_none()
        || args.connection.bucket.is_none()
        || (args.connection.storage == Some(Provider::Azure)
            && args.connection.azure_storage_account.is_none());
    if !missing || !cli::interactive() || matches!(args.command, Some(Command::Serve)) {
        args.connection.validate()?;
        return Ok(args);
    }

    // Explicit flags and environment values never pick up fields from a recent connection.
    if args.connection == Connection::default() {
        let history = read(&path()?)?;
        if !history.connections.is_empty() {
            let mut select = cliclack::select("Which repository?")
                .filter_mode()
                .max_rows(10);
            for (index, connection) in history.connections.iter().enumerate() {
                select = select.item(
                    Some(index),
                    label(connection),
                    if index == 0 { "last used" } else { "" },
                );
            }
            if let Some(index) = select.item(None, "New connection…", "").interact()? {
                args.connection = history.connections[index].clone();
                return Ok(args);
            }
        }
        prompt(&mut args.connection, true)?;
    } else {
        prompt(&mut args.connection, false)?;
    }
    args.connection.validate()?;
    Ok(args)
}

fn label(connection: &Connection) -> String {
    let bucket = connection.bucket.as_deref().unwrap_or_default();
    let label = match connection.storage {
        Some(Provider::Azure) => format!(
            "Azure · {} / {bucket}",
            connection
                .azure_storage_account
                .as_deref()
                .unwrap_or_default()
        ),
        Some(Provider::S3) => format!("S3 · {bucket}"),
        None => unreachable!("stored connections are validated before display"),
    };
    match &connection.endpoint {
        Some(endpoint) => format!("{label} · {endpoint}"),
        None => label,
    }
}

fn prompt(connection: &mut Connection, new: bool) -> Result<(), Error> {
    let provider = if let Some(provider) = connection.storage {
        provider
    } else {
        let provider = cliclack::select("Storage provider")
            .item(Provider::Azure, "Azure Blob Storage", "")
            .item(Provider::S3, "S3", "experimental")
            .interact()?;
        connection.storage = Some(provider);
        provider
    };
    if provider == Provider::Azure && connection.azure_storage_account.is_none() {
        connection.azure_storage_account =
            Some(cliclack::input("Azure storage account").interact()?);
    }
    if connection.bucket.is_none() {
        let label = match provider {
            Provider::Azure => "Blob container",
            Provider::S3 => "S3 bucket",
        };
        connection.bucket = Some(cliclack::input(label).interact()?);
    }
    if new {
        let endpoint: String = cliclack::input("Custom endpoint (optional)")
            .placeholder("Leave empty for the provider's default endpoint")
            .required(false)
            .interact()?;
        if !endpoint.is_empty() {
            connection.endpoint = Some(
                endpoint
                    .parse()
                    .map_err(|error| Error::InputRequired(format!("invalid endpoint: {error}")))?,
            );
            match provider {
                Provider::S3 => {
                    connection.s3_force_path_style =
                        cliclack::confirm("Use path-style S3 addressing?")
                            .initial_value(false)
                            .interact()?;
                }
                Provider::Azure => {
                    let cert: String = cliclack::input("Additional CA certificate path (optional)")
                        .required(false)
                        .interact()?;
                    if !cert.is_empty() {
                        connection.azure_ca_cert = Some(cert.into());
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn remember(connection: &Connection) -> Result<(), Error> {
    connection.validate()?;
    let mut connection = connection.clone();
    if let Some(cert) = &connection.azure_ca_cert {
        connection.azure_ca_cert = Some(std::fs::canonicalize(cert)?);
    }
    let path = path()?;
    let mut history = read(&path)?;
    history
        .connections
        .retain(|previous| previous != &connection);
    history.connections.insert(0, connection);
    history.connections.truncate(10);
    let text =
        toml::to_string_pretty(&history).map_err(|error| Error::History(error.to_string()))?;
    let directory = path.parent().expect("config file has a parent directory");
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    temporary.write_all(text.as_bytes())?;
    temporary.persist(&path).map_err(|error| error.error)?;
    Ok(())
}

pub(crate) async fn connect(args: &Args) -> Result<Storage, Error> {
    args.connection.validate()?;
    let container = args.connection.connect().await?;
    container.check_access().await?;
    if cli::interactive() && !matches!(args.command, Some(Command::Serve)) {
        let connection = args.connection.clone();
        if let Err(error) = tokio::task::spawn_blocking(move || remember(&connection)).await? {
            tracing::warn!(%error, "could not save recent connection");
        }
    }
    Ok(container)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toml_connections_preserve_provider_specific_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.toml");
        let text = r#"
[[connections]]
storage = "azure"
bucket = "packages"
azure-storage-account = "example"
endpoint = "https://example.test/account"
azure-ca-cert = "/certs/ca.pem"

[[connections]]
storage = "s3"
bucket = "r-packages"
endpoint = "http://localhost:4566"
s3-force-path-style = true
"#;
        std::fs::write(&path, text).unwrap();
        let history = read(&path).unwrap();
        assert_eq!(history.connections.len(), 2);
        assert_eq!(
            history.connections[0].azure_ca_cert.as_deref(),
            Some(Path::new("/certs/ca.pem"))
        );
        assert!(history.connections[1].s3_force_path_style);
        let serialized = toml::to_string_pretty(&history).unwrap();
        let restored: History = toml::from_str(&serialized).unwrap();
        assert_eq!(restored.connections, history.connections);
    }

    #[test]
    fn invalid_history_is_reported_without_replacing_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.toml");
        assert!(read(&path).unwrap().connections.is_empty());
        for text in [
            "not valid TOML",
            "[[connections]]\nstorage = 'azure'\nbucket = 'packages'",
            "[[connections]]\nstorage = 's3'\nbucket = 'packages'\nendpoint = 'https://example.test?token=secret'",
            "[[connections]]\nstorage = 's3'\nbucket = 'packages'\nsecret = 'not-supported'",
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(read(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }
}
