//! Repository settings, shared connection prompts, and private recent-history storage.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use clap::ValueEnum;
use directories::ProjectDirs;
use rrepo_server::storage::{self, Storage};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Error, cli::interactive};

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Provider {
    Azure,
    S3,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "storage",
    rename_all = "lowercase",
    try_from = "SavedRepository"
)]
pub(crate) enum RepositoryConfig {
    Azure {
        #[serde(rename = "azure-storage-account")]
        account: String,
        bucket: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        endpoint: Option<Url>,
        #[serde(rename = "azure-ca-cert", skip_serializing_if = "Option::is_none")]
        ca_cert: Option<PathBuf>,
    },
    S3 {
        bucket: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        endpoint: Option<Url>,
        #[serde(rename = "s3-force-path-style")]
        force_path_style: bool,
    },
}

impl RepositoryConfig {
    pub(crate) fn bucket(&self) -> &str {
        match self {
            Self::Azure { bucket, .. } | Self::S3 { bucket, .. } => bucket,
        }
    }

    pub(crate) async fn connect(&self) -> Result<Storage, Error> {
        match self {
            Self::Azure {
                account,
                bucket,
                endpoint,
                ca_cert,
            } => {
                let endpoint = match endpoint {
                    Some(endpoint) => endpoint.clone(),
                    None => Url::parse(&format!("https://{account}.blob.core.windows.net"))
                        .map_err(|_| ConfigError("invalid Azure storage account"))?,
                };
                Ok(storage::azure_client(endpoint, bucket, ca_cert.as_deref())?)
            }
            Self::S3 {
                bucket,
                endpoint,
                force_path_style,
            } => Ok(storage::s3_client(
                bucket.to_owned(),
                endpoint.as_ref().map(Url::as_str),
                *force_path_style,
            )
            .await),
        }
    }
}

#[derive(Debug, thiserror::Error, miette::Diagnostic)]
#[error("invalid configuration: {0}")]
pub(crate) struct ConfigError(pub(crate) &'static str);

pub(crate) fn parse_bucket(value: &str) -> Result<String, ConfigError> {
    if value.trim().is_empty() || value.contains('/') {
        return Err(ConfigError(
            "bucket must be a nonempty bucket or container name",
        ));
    }
    Ok(value.to_owned())
}

pub(crate) fn parse_account(value: &str) -> Result<String, ConfigError> {
    if value.is_empty()
        || !value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    {
        return Err(ConfigError(
            "Azure storage account must contain lowercase letters and digits",
        ));
    }
    Ok(value.to_owned())
}

pub(crate) fn parse_endpoint(value: &str) -> Result<Url, ConfigError> {
    let error =
        || ConfigError("endpoint must be an HTTP(S) URL without credentials, query, or fragment");
    let endpoint = Url::parse(value).map_err(|_| error())?;
    if !matches!(endpoint.scheme(), "http" | "https")
        || endpoint.host_str().is_none()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.query().is_some()
        || endpoint.fragment().is_some()
    {
        return Err(error());
    }
    Ok(endpoint)
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
struct SavedRepository {
    storage: Provider,
    bucket: String,
    endpoint: Option<Url>,
    azure_storage_account: Option<String>,
    azure_ca_cert: Option<PathBuf>,
    // Older history files included this default even for Azure connections.
    #[serde(default)]
    s3_force_path_style: bool,
}

impl TryFrom<SavedRepository> for RepositoryConfig {
    type Error = ConfigError;

    fn try_from(saved: SavedRepository) -> Result<Self, Self::Error> {
        let bucket = parse_bucket(&saved.bucket)?;
        let endpoint = saved
            .endpoint
            .as_ref()
            .map(|url| parse_endpoint(url.as_str()))
            .transpose()?;
        match saved.storage {
            Provider::Azure => {
                if saved.s3_force_path_style {
                    return Err(ConfigError("s3-force-path-style requires S3"));
                }
                let account = saved
                    .azure_storage_account
                    .ok_or(ConfigError("Azure requires azure-storage-account"))?;
                Ok(Self::Azure {
                    account: parse_account(&account)?,
                    bucket,
                    endpoint,
                    ca_cert: saved.azure_ca_cert,
                })
            }
            Provider::S3 => {
                if saved.azure_storage_account.is_some() || saved.azure_ca_cert.is_some() {
                    return Err(ConfigError("Azure settings require storage = azure"));
                }
                Ok(Self::S3 {
                    bucket,
                    endpoint,
                    force_path_style: saved.s3_force_path_style,
                })
            }
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct History {
    connections: Vec<RepositoryConfig>,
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

pub(crate) fn resolve(connection: Option<RepositoryConfig>) -> Result<RepositoryConfig, Error> {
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

fn label(connection: &RepositoryConfig) -> String {
    let (label, endpoint) = match connection {
        RepositoryConfig::Azure {
            account,
            bucket,
            endpoint,
            ..
        } => (format!("Azure · {account} / {bucket}"), endpoint),
        RepositoryConfig::S3 {
            bucket, endpoint, ..
        } => (format!("S3 · {bucket}"), endpoint),
    };
    match endpoint {
        Some(endpoint) => format!("{label} · {endpoint}"),
        None => label,
    }
}

fn prompt() -> Result<RepositoryConfig, Error> {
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
            Ok(RepositoryConfig::Azure {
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
            Ok(RepositoryConfig::S3 {
                bucket,
                endpoint,
                force_path_style,
            })
        }
    }
}

fn prompt_endpoint() -> Result<Option<Url>, Error> {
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

fn remember(mut connection: RepositoryConfig) -> Result<(), Error> {
    if let RepositoryConfig::Azure {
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
pub(crate) async fn connect(connection: RepositoryConfig) -> Result<Storage, Error> {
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
            matches!(&history.connections[0], RepositoryConfig::Azure { ca_cert: Some(cert), .. } if cert == Path::new("/certs/ca.pem"))
        );
        assert!(matches!(
            &history.connections[1],
            RepositoryConfig::S3 {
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
            "[[connections]]\nstorage = 'azure'\nbucket = 'packages'\nazure-storage-account = 'INVALID'",
            "[[connections]]\nstorage = 'azure'\nbucket = 'packages'\nazure-storage-account = 'example'\ns3-force-path-style = true",
            "[[connections]]\nstorage = 's3'\nbucket = 'packages'\nazure-storage-account = 'example'",
            "[[connections]]\nstorage = 's3'\nbucket = 'not/a/bucket'",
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
