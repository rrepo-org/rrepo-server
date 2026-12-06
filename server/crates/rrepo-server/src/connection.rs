//! Complete connection settings shared by CLI arguments, forms, and saved history.

use std::path::PathBuf;

use rrepo_server::storage::{self, Storage};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Error, cli::ConnectionArgs};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "storage", rename_all = "lowercase", try_from = "ConnectionArgs")]
pub(crate) enum Connection {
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

impl Connection {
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
