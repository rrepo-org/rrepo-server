//! Local connection history; credentials remain with the storage SDKs.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::{
    Error,
    cli::{Provider, interactive},
    connection::{Connection, parse_account, parse_bucket, parse_endpoint},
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
    Ok(history)
}

pub(crate) fn resolve(connection: Option<Connection>) -> Result<Connection, Error> {
    if let Some(connection) = connection {
        return Ok(connection);
    }
    if !interactive() {
        return Err(Error::InputRequired(
            "provide connection settings or use an interactive terminal".into(),
        ));
    }

    let mut history = read(&path()?)?;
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
            return Ok(history.connections.remove(index));
        }
    }
    prompt()
}

fn label(connection: &Connection) -> String {
    let (label, endpoint) = match connection {
        Connection::Azure {
            account,
            bucket,
            endpoint,
            ..
        } => (format!("Azure · {account} / {bucket}"), endpoint),
        Connection::S3 {
            bucket, endpoint, ..
        } => (format!("S3 · {bucket}"), endpoint),
    };
    match endpoint {
        Some(endpoint) => format!("{label} · {endpoint}"),
        None => label,
    }
}

fn prompt() -> Result<Connection, Error> {
    let provider = cliclack::select("Storage provider")
        .item(Provider::Azure, "Azure Blob Storage", "")
        .item(Provider::S3, "S3", "experimental")
        .interact()?;
    match provider {
        Provider::Azure => {
            let account = cliclack::input("Azure storage account")
                .validate(|value: &String| parse_account(value).map(|_| ()))
                .interact()?;
            let bucket = cliclack::input("Blob container")
                .validate(|value: &String| parse_bucket(value).map(|_| ()))
                .interact()?;
            let endpoint = prompt_endpoint()?;
            let ca_cert = if endpoint.is_some() {
                let cert: String = cliclack::input("Additional CA certificate path (optional)")
                    .required(false)
                    .interact()?;
                if cert.is_empty() {
                    None
                } else {
                    Some(cert.into())
                }
            } else {
                None
            };
            Ok(Connection::Azure {
                account,
                bucket,
                endpoint,
                ca_cert,
            })
        }
        Provider::S3 => {
            let bucket = cliclack::input("S3 bucket")
                .validate(|value: &String| parse_bucket(value).map(|_| ()))
                .interact()?;
            let endpoint = prompt_endpoint()?;
            let force_path_style = if endpoint.is_some() {
                cliclack::confirm("Use path-style S3 addressing?")
                    .initial_value(false)
                    .interact()?
            } else {
                false
            };
            Ok(Connection::S3 {
                bucket,
                endpoint,
                force_path_style,
            })
        }
    }
}

fn prompt_endpoint() -> Result<Option<url::Url>, Error> {
    let endpoint: String = cliclack::input("Custom endpoint (optional)")
        .placeholder("Leave empty for the provider's default endpoint")
        .required(false)
        .validate(|value: &String| {
            if value.is_empty() {
                Ok(())
            } else {
                parse_endpoint(value).map(|_| ())
            }
        })
        .interact()?;
    if endpoint.is_empty() {
        Ok(None)
    } else {
        Ok(Some(parse_endpoint(&endpoint)?))
    }
}

fn remember(mut connection: Connection) -> Result<(), Error> {
    if let Connection::Azure {
        ca_cert: Some(cert),
        ..
    } = &mut connection
    {
        *cert = std::fs::canonicalize(&*cert)?;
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

/// Connect resolved settings and remember successful interactive connections.
pub(crate) async fn connect(connection: Connection) -> Result<Storage, Error> {
    let container = connection.connect().await?;
    container.check_access().await?;
    if interactive()
        && let Err(error) = tokio::task::spawn_blocking(move || remember(connection)).await?
    {
        tracing::warn!(%error, "could not save recent connection");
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
s3-force-path-style = false

[[connections]]
storage = "s3"
bucket = "r-packages"
endpoint = "http://localhost:4566"
s3-force-path-style = true
"#;
        std::fs::write(&path, text).unwrap();
        let history = read(&path).unwrap();
        assert_eq!(history.connections.len(), 2);
        assert!(
            matches!(&history.connections[0], Connection::Azure { ca_cert: Some(cert), .. } if cert == Path::new("/certs/ca.pem"))
        );
        assert!(matches!(
            &history.connections[1],
            Connection::S3 {
                force_path_style: true,
                ..
            }
        ));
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
