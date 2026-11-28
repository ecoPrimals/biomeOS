use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::policy::{HttpMethod, ProviderPolicy, provider_path_allowed};

pub type CustodyFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, CustodyError>> + Send + 'a>>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderRequest {
    pub host: String,
    pub method: HttpMethod,
    pub path: String,
    pub body: Option<Vec<u8>>,
    pub redirect: RedirectPolicy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RedirectPolicy {
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProviderResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub struct ImportRequest {
    pub handle: String,
    pub secret: Zeroizing<String>,
    pub provider: ProviderPolicy,
}

#[derive(Debug, Error)]
pub enum CustodyError {
    #[error("custody service unavailable")]
    Unavailable,
    #[error("unknown secret handle")]
    UnknownHandle,
    #[error("provider request refused: {0}")]
    Refused(&'static str),
    #[error("custody protocol error: {0}")]
    Protocol(String),
}

pub trait SecretCustody: Send + Sync {
    fn import(&self, request: ImportRequest) -> CustodyFuture<'_, ()>;
    fn send(&self, handle: String, request: ProviderRequest)
    -> CustodyFuture<'_, ProviderResponse>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: u64,
    pub method: String,
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: u64,
    pub result: Option<serde_json::Value>,
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsonRpcError {
    pub code: i64,
    pub message: String,
}

pub trait BearDogTransport: Send + Sync {
    fn call(&self, request: JsonRpcRequest) -> CustodyFuture<'_, JsonRpcResponse>;
}

#[derive(Clone)]
pub struct CustodyAuthorization {
    pub(crate) subject: String,
    pub(crate) proof: Zeroizing<Vec<u8>>,
}

pub struct BearDogCustody<T> {
    transport: Option<T>,
    authorization: Option<CustodyAuthorization>,
}

impl<T> BearDogCustody<T> {
    pub const fn new(transport: T, authorization: CustodyAuthorization) -> Self {
        Self {
            transport: Some(transport),
            authorization: Some(authorization),
        }
    }

    pub const fn unavailable() -> Self {
        Self {
            transport: None,
            authorization: None,
        }
    }
}

impl<T: BearDogTransport> BearDogCustody<T> {
    fn rpc<'a>(
        &'a self,
        method: &'static str,
        params: serde_json::Value,
    ) -> CustodyFuture<'a, serde_json::Value> {
        Box::pin(async move {
            let transport = self.transport.as_ref().ok_or(CustodyError::Unavailable)?;
            let response = transport
                .call(JsonRpcRequest {
                    jsonrpc: "2.0".to_owned(),
                    id: 1,
                    method: method.to_owned(),
                    params,
                })
                .await?;
            if let Some(error) = response.error {
                return Err(CustodyError::Protocol(error.message));
            }
            response
                .result
                .ok_or_else(|| CustodyError::Protocol("missing result".to_owned()))
        })
    }
}

impl<T: BearDogTransport> SecretCustody for BearDogCustody<T> {
    fn import(&self, request: ImportRequest) -> CustodyFuture<'_, ()> {
        Box::pin(async move {
            let authorization = self
                .authorization
                .as_ref()
                .ok_or(CustodyError::Unavailable)?;
            let params = serde_json::json!({
                "authorization": {
                    "subject": authorization.subject.as_str(),
                    "proof": authorization.proof.as_slice(),
                },
                "handle": request.handle,
                "secret": request.secret.as_str(),
                "provider": request.provider,
            });
            self.rpc("custody.import", params).await.map(|_| ())
        })
    }

    fn send(
        &self,
        handle: String,
        request: ProviderRequest,
    ) -> CustodyFuture<'_, ProviderResponse> {
        Box::pin(async move {
            let authorization = self
                .authorization
                .as_ref()
                .ok_or(CustodyError::Unavailable)?;
            let result = self
                .rpc(
                    "custody.provider_send",
                    serde_json::json!({
                        "authorization": {
                            "subject": authorization.subject.as_str(),
                            "proof": authorization.proof.as_slice(),
                        },
                        "handle": handle,
                        "request": request,
                    }),
                )
                .await?;
            serde_json::from_value(result)
                .map_err(|error| CustodyError::Protocol(error.to_string()))
        })
    }
}

pub trait AuthenticatedSender: Send + Sync {
    fn send(
        &self,
        request: ProviderRequest,
        authorization: Zeroizing<String>,
    ) -> CustodyFuture<'_, ProviderResponse>;
}

struct MemorySecret {
    value: Zeroizing<String>,
    provider: ProviderPolicy,
}

pub struct MemoryCustody<S> {
    secrets: Mutex<HashMap<String, MemorySecret>>,
    sender: Arc<S>,
}

/// Persistent OS-bound custody used by the separate custodian process.
///
/// The platform keyring binds storage to the operating-system identity under
/// which the custodian runs. The broker receives only opaque handles.
pub struct KeyringCustody<S> {
    service: String,
    sender: Arc<S>,
}

impl<S> KeyringCustody<S> {
    pub fn new(service: impl Into<String>, sender: Arc<S>) -> Self {
        Self {
            service: service.into(),
            sender,
        }
    }
}

#[derive(Serialize)]
struct StoredSecret<'a> {
    secret: &'a str,
    provider: &'a ProviderPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSecretOwned {
    secret: String,
    provider: ProviderPolicy,
}

impl<S: AuthenticatedSender + 'static> SecretCustody for KeyringCustody<S> {
    fn import(&self, request: ImportRequest) -> CustodyFuture<'_, ()> {
        let service = self.service.clone();
        Box::pin(async move {
            let serialized = Zeroizing::new(
                serde_json::to_string(&StoredSecret {
                    secret: request.secret.as_str(),
                    provider: &request.provider,
                })
                .map_err(|_| CustodyError::Protocol("secret encoding failed".to_owned()))?,
            );
            tokio::task::spawn_blocking(move || {
                let entry = keyring::Entry::new(&service, &request.handle)
                    .map_err(|_| CustodyError::Unavailable)?;
                entry
                    .set_password(serialized.as_str())
                    .map_err(|_| CustodyError::Unavailable)
            })
            .await
            .map_err(|_| CustodyError::Unavailable)??;
            Ok(())
        })
    }

    fn send(
        &self,
        handle: String,
        request: ProviderRequest,
    ) -> CustodyFuture<'_, ProviderResponse> {
        let service = self.service.clone();
        Box::pin(async move {
            let stored = tokio::task::spawn_blocking(move || {
                let entry = keyring::Entry::new(&service, &handle)
                    .map_err(|_| CustodyError::Unavailable)?;
                entry
                    .get_password()
                    .map(Zeroizing::new)
                    .map_err(|_| CustodyError::UnknownHandle)
            })
            .await
            .map_err(|_| CustodyError::Unavailable)??;
            let decoded: StoredSecretOwned = serde_json::from_str(stored.as_str())
                .map_err(|_| CustodyError::Protocol("secret record is invalid".to_owned()))?;
            let secret = Zeroizing::new(decoded.secret);
            let authorization = Zeroizing::new(format!("Bearer {}", secret.as_str()));
            validate_provider_boundary(&decoded.provider, &request)?;
            self.sender.send(request, authorization).await
        })
    }
}

fn validate_provider_boundary(
    provider: &ProviderPolicy,
    request: &ProviderRequest,
) -> Result<(), CustodyError> {
    if request.redirect != RedirectPolicy::Deny {
        return Err(CustodyError::Refused("redirects must be denied"));
    }
    if request.host != provider.host {
        return Err(CustodyError::Refused("host"));
    }
    if !provider.methods.contains(&request.method) {
        return Err(CustodyError::Refused("method"));
    }
    if !provider
        .paths
        .iter()
        .any(|path| provider_path_allowed(path, &request.path))
    {
        return Err(CustodyError::Refused("path"));
    }
    Ok(())
}

impl<S> MemoryCustody<S> {
    pub fn new(sender: Arc<S>) -> Self {
        Self {
            secrets: Mutex::new(HashMap::new()),
            sender,
        }
    }
}

impl<S: AuthenticatedSender + 'static> SecretCustody for MemoryCustody<S> {
    fn import(&self, request: ImportRequest) -> CustodyFuture<'_, ()> {
        Box::pin(async move {
            let mut secrets = self.secrets.lock().map_err(|_| CustodyError::Unavailable)?;
            secrets.insert(
                request.handle,
                MemorySecret {
                    value: request.secret,
                    provider: request.provider,
                },
            );
            Ok(())
        })
    }

    fn send(
        &self,
        handle: String,
        request: ProviderRequest,
    ) -> CustodyFuture<'_, ProviderResponse> {
        Box::pin(async move {
            let (authorization, provider) = {
                let secrets = self.secrets.lock().map_err(|_| CustodyError::Unavailable)?;
                let secret = secrets.get(&handle).ok_or(CustodyError::UnknownHandle)?;
                (
                    Zeroizing::new(format!("Bearer {}", secret.value.as_str())),
                    secret.provider.clone(),
                )
            };
            validate_provider_boundary(&provider, &request)?;
            self.sender.send(request, authorization).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Sender;
    struct UnavailableTransport;

    impl BearDogTransport for UnavailableTransport {
        fn call(&self, _request: JsonRpcRequest) -> CustodyFuture<'_, JsonRpcResponse> {
            Box::pin(async { Err(CustodyError::Unavailable) })
        }
    }

    impl AuthenticatedSender for Sender {
        fn send(
            &self,
            _request: ProviderRequest,
            authorization: Zeroizing<String>,
        ) -> CustodyFuture<'_, ProviderResponse> {
            Box::pin(async move {
                assert_eq!(authorization.as_str(), "Bearer secret");
                Ok(ProviderResponse {
                    status: 200,
                    body: Vec::new(),
                })
            })
        }
    }

    fn request(host: &str, method: HttpMethod, path: &str) -> ProviderRequest {
        ProviderRequest {
            host: host.to_owned(),
            method,
            path: path.to_owned(),
            body: None,
            redirect: RedirectPolicy::Deny,
        }
    }

    #[tokio::test]
    async fn custody_refuses_host_method_and_path() {
        let custody = MemoryCustody::new(Arc::new(Sender));
        let imported = custody
            .import(ImportRequest {
                handle: "cf".to_owned(),
                secret: Zeroizing::new("secret".to_owned()),
                provider: ProviderPolicy {
                    host: "api.cloudflare.com".to_owned(),
                    methods: vec![HttpMethod::Get],
                    paths: vec!["/ok".to_owned()],
                },
            })
            .await;
        assert!(imported.is_ok());
        assert!(
            custody
                .send(
                    "cf".to_owned(),
                    request("evil.invalid", HttpMethod::Get, "/ok")
                )
                .await
                .is_err()
        );
        assert!(
            custody
                .send(
                    "cf".to_owned(),
                    request("api.cloudflare.com", HttpMethod::Post, "/ok"),
                )
                .await
                .is_err()
        );
        assert!(
            custody
                .send(
                    "cf".to_owned(),
                    request("api.cloudflare.com", HttpMethod::Get, "/wrong")
                )
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn custody_allows_only_safe_single_segment_templates() {
        let custody = MemoryCustody::new(Arc::new(Sender));
        let imported = custody
            .import(ImportRequest {
                handle: "cf".to_owned(),
                secret: Zeroizing::new("secret".to_owned()),
                provider: ProviderPolicy {
                    host: "api.cloudflare.com".to_owned(),
                    methods: vec![HttpMethod::Get],
                    paths: vec!["/client/v4/zones/{zone_id}/dns_records".to_owned()],
                },
            })
            .await;
        assert!(imported.is_ok());
        assert!(
            custody
                .send(
                    "cf".to_owned(),
                    request(
                        "api.cloudflare.com",
                        HttpMethod::Get,
                        "/client/v4/zones/abc123/dns_records",
                    ),
                )
                .await
                .is_ok()
        );
        for path in [
            "/client/v4/zones/a/b/dns_records",
            "/client/v4/zones/../dns_records",
            "/client/v4/zones/abc123/dns_records?type=A",
            "/client/v4/zones/abc123/dns_records#fragment",
        ] {
            assert!(
                custody
                    .send(
                        "cf".to_owned(),
                        request("api.cloudflare.com", HttpMethod::Get, path),
                    )
                    .await
                    .is_err()
            );
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_keyring_round_trip_uses_opaque_handle() {
        let service = format!(
            "eco.primals.gaia.librarian.test.{}.{}",
            std::process::id(),
            rand::random::<u64>()
        );
        let handle = "dummy-cloudflare";
        let custody = KeyringCustody::new(service.clone(), Arc::new(Sender));
        custody
            .import(ImportRequest {
                handle: handle.to_owned(),
                secret: Zeroizing::new("secret".to_owned()),
                provider: ProviderPolicy {
                    host: "api.cloudflare.com".to_owned(),
                    methods: vec![HttpMethod::Get],
                    paths: vec!["/ok".to_owned()],
                },
            })
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        let response = custody
            .send(
                handle.to_owned(),
                request("api.cloudflare.com", HttpMethod::Get, "/ok"),
            )
            .await
            .unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(response.status, 200);
        let entry = keyring::Entry::new(&service, handle).unwrap_or_else(|error| panic!("{error}"));
        entry
            .delete_credential()
            .unwrap_or_else(|error| panic!("{error}"));
    }

    #[test]
    fn redirect_contract_has_only_deny() {
        assert!(serde_json::from_str::<RedirectPolicy>("\"allow\"").is_err());
        assert_eq!(
            serde_json::to_string(&RedirectPolicy::Deny).unwrap_or_default(),
            "\"deny\""
        );
    }

    #[tokio::test]
    async fn unavailable_beardog_fails_closed() {
        let custody = BearDogCustody::<UnavailableTransport>::unavailable();
        assert!(
            custody
                .import(ImportRequest {
                    handle: "cf".to_owned(),
                    secret: Zeroizing::new("secret".to_owned()),
                    provider: ProviderPolicy {
                        host: "api.cloudflare.com".to_owned(),
                        methods: vec![HttpMethod::Get],
                        paths: vec!["/client/v4/user/tokens/verify".to_owned()],
                    },
                })
                .await
                .is_err()
        );
        assert!(
            custody
                .send(
                    "cf".to_owned(),
                    request(
                        "api.cloudflare.com",
                        HttpMethod::Get,
                        "/client/v4/user/tokens/verify",
                    ),
                )
                .await
                .is_err()
        );
    }
}
