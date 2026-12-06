//! Process-wide Azure credential selection, with bounded IMDS discovery.

use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use azure_core::{
    credentials::{AccessToken, TokenCredential, TokenRequestOptions},
    error::{Error, ErrorKind},
    http::{HttpClient, Method, Request},
};
use azure_identity::{AzureCliCredential, ManagedIdentityCredential};
use tokio::sync::Mutex;

const IMDS_ENDPOINT: &str = "http://169.254.169.254/metadata/identity/oauth2/token";
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) fn credential() -> azure_core::Result<Arc<dyn TokenCredential>> {
    static CREDENTIAL: LazyLock<Result<Arc<dyn TokenCredential>, String>> = LazyLock::new(|| {
        build(std::env::var("AZURE_TOKEN_CREDENTIALS").ok().as_deref())
            .map_err(|error| error.to_string())
    });
    CREDENTIAL.as_ref().map(Arc::clone).map_err(error)
}

fn build(requested: Option<&str>) -> azure_core::Result<Arc<dyn TokenCredential>> {
    match requested
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "managedidentitycredential" => Ok(ManagedIdentityCredential::new(None)?),
        "azureclicredential" => Ok(AzureCliCredential::new(None)?),
        "" => {
            let probe = uses_imds(|name| std::env::var_os(name).is_some())
                .then(|| azure_core::http::new_http_client(None));
            Ok(Arc::new(FallbackCredential {
                managed: ManagedIdentityCredential::new(None)
                    .map(|credential| credential as Arc<dyn TokenCredential>),
                cli: AzureCliCredential::new(None)
                    .map(|credential| credential as Arc<dyn TokenCredential>),
                probe,
                state: Mutex::new(State::default()),
            }))
        }
        _ => Err(error(
            "Invalid AZURE_TOKEN_CREDENTIALS: use ManagedIdentityCredential or AzureCliCredential, or unset it for automatic selection",
        )),
    }
}

// Match azure_identity 1.0's managed-identity source selection. A VM has no
// identifying environment variables; configured endpoints bypass discovery.
fn uses_imds(has_env: impl Fn(&str) -> bool) -> bool {
    if has_env("IDENTITY_ENDPOINT") {
        !has_env("IDENTITY_HEADER") && !has_env("IMDS_ENDPOINT")
    } else {
        !has_env("MSI_ENDPOINT")
    }
}

fn error(message: impl Into<String>) -> Error {
    Error::with_message(ErrorKind::Credential, message.into())
}

#[derive(Debug, Default)]
struct State {
    selected: Option<Arc<dyn TokenCredential>>,
    imds_available: Option<bool>,
}

#[derive(Debug)]
struct FallbackCredential {
    managed: azure_core::Result<Arc<dyn TokenCredential>>,
    cli: azure_core::Result<Arc<dyn TokenCredential>>,
    probe: Option<Arc<dyn HttpClient>>,
    state: Mutex<State>,
}

impl FallbackCredential {
    async fn discover(&self, state: &mut State) -> bool {
        let Some(client) = &self.probe else {
            return true;
        };
        if let Some(available) = state.imds_available {
            return available;
        }
        // A raw transport request avoids SDK retries. No Metadata header:
        // any HTTP response establishes reachability without requesting a token.
        let request = Request::new(IMDS_ENDPOINT.parse().expect("valid IMDS URL"), Method::Get);
        let available = matches!(
            tokio::time::timeout(DISCOVERY_TIMEOUT, client.execute_request(&request)).await,
            Ok(Ok(_))
        );
        state.imds_available = Some(available);
        available
    }
}

#[async_trait::async_trait]
impl TokenCredential for FallbackCredential {
    async fn get_token(
        &self,
        scopes: &[&str],
        options: Option<TokenRequestOptions<'_>>,
    ) -> azure_core::Result<AccessToken> {
        // Only initial selection is serialized. All clients share this instance.
        let mut state = self.state.lock().await;
        if let Some(selected) = state.selected.clone() {
            drop(state);
            return selected.get_token(scopes, options).await;
        }

        let managed_error = match &self.managed {
            Ok(managed) if self.discover(&mut state).await => {
                match managed.get_token(scopes, options.clone()).await {
                    Ok(token) => {
                        state.selected = Some(managed.clone());
                        tracing::info!("Azure authentication selected managed identity");
                        return Ok(token);
                    }
                    Err(error) => error.to_string(),
                }
            }
            Ok(_) => "IMDS unavailable after one-second discovery or a transport error".into(),
            Err(error) => error.to_string(),
        };
        let cli_error = match &self.cli {
            Ok(cli) => match cli.get_token(scopes, options).await {
                Ok(token) => {
                    state.selected = Some(cli.clone());
                    tracing::info!("Azure authentication selected Azure CLI");
                    return Ok(token);
                }
                Err(error) => error.to_string(),
            },
            Err(error) => error.to_string(),
        };
        Err(error(format!(
            "Azure authentication failed. Managed identity: {managed_error}. Azure CLI: {cli_error}. For local use, install Azure CLI and run az login."
        )))
    }
}

#[cfg(test)]
mod tests;
