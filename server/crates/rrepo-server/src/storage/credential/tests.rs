use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use azure_core::{
    Bytes,
    http::{AsyncRawResponse, StatusCode, headers::Headers},
    time::OffsetDateTime,
};

use super::*;

#[derive(Debug)]
struct Probe {
    available: bool,
    calls: AtomicUsize,
}

#[async_trait::async_trait]
impl HttpClient for Probe {
    async fn execute_request(&self, request: &Request) -> azure_core::Result<AsyncRawResponse> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert_eq!(request.url().as_str(), IMDS_ENDPOINT);
        assert!(
            request
                .headers()
                .get_optional_str(&"metadata".into())
                .is_none()
        );
        if !self.available {
            return std::future::pending().await;
        }
        Ok(AsyncRawResponse::from_bytes(
            StatusCode::BadRequest,
            Headers::default(),
            Bytes::new(),
        ))
    }
}

#[derive(Debug)]
struct Credential {
    succeeds: AtomicBool,
    calls: AtomicUsize,
}

impl Credential {
    fn new(succeeds: bool) -> Arc<Self> {
        Arc::new(Self {
            succeeds: AtomicBool::new(succeeds),
            calls: AtomicUsize::new(0),
        })
    }
}

#[async_trait::async_trait]
impl TokenCredential for Credential {
    async fn get_token(
        &self,
        _: &[&str],
        _: Option<TokenRequestOptions<'_>>,
    ) -> azure_core::Result<AccessToken> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if !self.succeeds.load(Ordering::SeqCst) {
            return Err(error("test authentication failure"));
        }
        // Token acquisition/renewal may legitimately take longer than discovery.
        tokio::time::sleep(Duration::from_secs(2)).await;
        Ok(AccessToken::new("test", OffsetDateTime::now_utc()))
    }
}

#[tokio::test(start_paused = true)]
async fn unavailable_discovery_is_cached_across_failures_concurrency_and_refresh() {
    let probe = Arc::new(Probe {
        available: false,
        calls: AtomicUsize::new(0),
    });
    let managed = Credential::new(true);
    let cli = Credential::new(false);
    let chain = FallbackCredential {
        managed: Ok(managed.clone()),
        cli: Ok(cli.clone()),
        probe: Some(probe.clone()),
        state: Mutex::new(State::default()),
    };
    let start = tokio::time::Instant::now();
    let (a, b) = tokio::join!(
        chain.get_token(&["scope"], None),
        chain.get_token(&["scope"], None)
    );
    assert!(a.is_err() && b.is_err());
    assert_eq!(start.elapsed(), DISCOVERY_TIMEOUT);
    assert_eq!(probe.calls.load(Ordering::SeqCst), 1);
    assert_eq!(managed.calls.load(Ordering::SeqCst), 0);

    cli.succeeds.store(true, Ordering::SeqCst);
    let (a, b) = tokio::join!(
        chain.get_token(&["scope"], None),
        chain.get_token(&["scope"], None)
    );
    assert!(a.is_ok() && b.is_ok());
    cli.succeeds.store(false, Ordering::SeqCst);
    assert!(chain.get_token(&["scope"], None).await.is_err());
    assert_eq!(probe.calls.load(Ordering::SeqCst), 1);
    assert_eq!(managed.calls.load(Ordering::SeqCst), 0);
    assert_eq!(cli.calls.load(Ordering::SeqCst), 5);
}

#[tokio::test(start_paused = true)]
async fn reachable_imds_keeps_normal_authentication_and_pins_the_identity() {
    let probe = Arc::new(Probe {
        available: true,
        calls: AtomicUsize::new(0),
    });
    let managed = Credential::new(true);
    let cli = Credential::new(true);
    let chain = FallbackCredential {
        managed: Ok(managed.clone()),
        cli: Ok(cli.clone()),
        probe: Some(probe.clone()),
        state: Mutex::new(State::default()),
    };
    let start = tokio::time::Instant::now();
    let (a, b) = tokio::join!(
        chain.get_token(&["scope"], None),
        chain.get_token(&["scope"], None)
    );
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(start.elapsed(), Duration::from_secs(4));
    managed.succeeds.store(false, Ordering::SeqCst);
    assert!(chain.get_token(&["scope"], None).await.is_err());
    assert_eq!(probe.calls.load(Ordering::SeqCst), 1);
    assert_eq!(managed.calls.load(Ordering::SeqCst), 3);
    assert_eq!(cli.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn configured_managed_identity_endpoints_bypass_imds_discovery() {
    for (names, expected) in [
        (vec![], true),
        (vec!["AZURE_CLIENT_ID"], true),
        (vec!["IDENTITY_ENDPOINT", "IDENTITY_HEADER"], false),
        (vec!["IDENTITY_ENDPOINT", "IMDS_ENDPOINT"], false),
        (vec!["MSI_ENDPOINT"], false),
        (vec!["IDENTITY_ENDPOINT"], true),
    ] {
        assert_eq!(uses_imds(|name| names.contains(&name)), expected);
    }
}

#[test]
fn overrides_are_validated_and_the_process_shares_one_credential() {
    assert!(build(Some(" azureclicredential ")).is_ok());
    assert!(build(Some("ManagedIdentityCredential")).is_ok());
    assert!(
        build(Some("typo"))
            .unwrap_err()
            .to_string()
            .contains("AZURE_TOKEN_CREDENTIALS")
    );
    assert!(Arc::ptr_eq(&credential().unwrap(), &credential().unwrap()));
}
