//! Custodian-side JSON-RPC dispatch and constrained provider HTTP.
//!
//! This module intentionally does not implement `Debug` for service or sender
//! types and never returns request headers. Custody failures are converted to
//! fixed protocol messages so secret material cannot escape through errors.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::audit::{AuditLedger, Decision};
use crate::custody::{
    AuthenticatedSender, BearDogTransport, CustodyError, CustodyFuture, ImportRequest,
    JsonRpcError, JsonRpcRequest, JsonRpcResponse, ProviderRequest, ProviderResponse,
    RedirectPolicy, SecretCustody,
};
use crate::policy::{
    CapabilityState, DIGITALOCEAN_DROPLETS_PATH, DNS_READ_PATH_TEMPLATE, HETZNER_SERVERS_PATH,
    HttpMethod, OVH_VPS_PATH, Operation, Policy, ProviderPolicy, TOKEN_VERIFY_PATH,
    VULTR_INSTANCES_PATH, ZONES_READ_PATH, provider_path_allowed,
};

const JSONRPC_VERSION: &str = "2.0";
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_REQUEST: i64 = -32600;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;
const UNAUTHORIZED: i64 = -32001;
const CLOUDFLARE_HOST: &str = "api.cloudflare.com";
const HETZNER_HOST: &str = "api.hetzner.cloud";
const DIGITALOCEAN_HOST: &str = "api.digitalocean.com";
const VULTR_HOST: &str = "api.vultr.com";
const OVH_HOST: &str = "eu.api.ovh.com";

pub type IdentityFuture<'a> =
    Pin<Box<dyn Future<Output = Result<IdentityVerification, CustodianError>> + Send + 'a>>;

/// Input accepted by the `identity.verify` custodian method.
///
/// The proof is opaque to this layer; the injected verifier owns its format.
#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IdentityVerifyRequest {
    pub subject: String,
    pub proof: Vec<u8>,
    pub method: String,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct IdentityVerification {
    pub verified: bool,
}

pub trait IdentityVerifier: Send + Sync {
    fn verify(&self, request: IdentityVerifyRequest) -> IdentityFuture<'_>;
}

/// Delegates caller proof verification to BearDog's ionic-token verifier.
pub struct BearDogIdentityVerifier<T> {
    transport: T,
}

impl<T> BearDogIdentityVerifier<T> {
    pub const fn new(transport: T) -> Self {
        Self { transport }
    }
}

impl<T: BearDogTransport> IdentityVerifier for BearDogIdentityVerifier<T> {
    fn verify(&self, request: IdentityVerifyRequest) -> IdentityFuture<'_> {
        Box::pin(async move {
            let token = Zeroizing::new(
                String::from_utf8(request.proof).map_err(|_| CustodianError::Identity)?,
            );
            let response = self
                .transport
                .call(JsonRpcRequest {
                    jsonrpc: JSONRPC_VERSION.to_owned(),
                    id: 0,
                    method: "auth.verify_ionic".to_owned(),
                    params: serde_json::json!({
                        "token": token.as_str(),
                        "method": request.method,
                    }),
                })
                .await
                .map_err(|_| CustodianError::Identity)?;
            let result = response.result.ok_or(CustodianError::Identity)?;
            let verified = result.get("valid").and_then(Value::as_bool) == Some(true)
                && result.get("scope_ok").and_then(Value::as_bool) == Some(true)
                && result
                    .pointer("/claims/sub")
                    .and_then(Value::as_str)
                    .is_some_and(|subject| subject == request.subject);
            Ok(IdentityVerification { verified })
        })
    }
}

#[derive(Debug, Error)]
pub enum CustodianError {
    #[error("identity verification failed")]
    Identity,
    #[error("provider request refused")]
    Refused,
    #[error("provider unavailable")]
    Unavailable,
    #[error("provider response is too large")]
    ResponseTooLarge,
}

/// Strict dispatcher for the complete custodian RPC surface.
pub struct CustodianHandler<C, V> {
    custody: Arc<C>,
    identity: Arc<V>,
    policy: Arc<Policy>,
    audit: Arc<AuditLedger>,
}

impl<C, V> CustodianHandler<C, V> {
    pub fn new(
        custody: Arc<C>,
        identity: Arc<V>,
        policy: Arc<Policy>,
        audit: Arc<AuditLedger>,
    ) -> Self {
        Self {
            custody,
            identity,
            policy,
            audit,
        }
    }
}

impl<C, V> CustodianHandler<C, V>
where
    C: SecretCustody,
    V: IdentityVerifier,
{
    pub async fn handle(&self, request: JsonRpcRequest) -> JsonRpcResponse {
        let id = request.id;
        if request.jsonrpc != JSONRPC_VERSION {
            return rpc_error(id, INVALID_REQUEST, "invalid request");
        }

        match request.method.as_str() {
            "custody.import" => self.import(id, request.params).await,
            "custody.provider_send" => self.provider_send(id, request.params).await,
            _ => rpc_error(id, METHOD_NOT_FOUND, "method not found"),
        }
    }

    async fn import(&self, id: u64, params: Value) -> JsonRpcResponse {
        let params: ImportParams = match serde_json::from_value(params) {
            Ok(params) => params,
            Err(_) => return rpc_error(id, INVALID_PARAMS, "invalid params"),
        };
        let subject = params.authorization.subject.clone();
        if !self
            .authorized(&params.authorization, "custody.import")
            .await
        {
            return rpc_error(id, UNAUTHORIZED, "unauthorized");
        }
        if !self.import_allowed(&params.handle, &params.provider) {
            let _ = self.audit.append(
                &subject,
                &params.handle,
                "custody.import",
                Decision::Refuse,
                None,
            );
            return rpc_error(id, INVALID_PARAMS, "invalid provider policy");
        }
        let request = ImportRequest {
            handle: params.handle.clone(),
            secret: Zeroizing::new(params.secret),
            provider: params.provider,
        };
        if self.custody.import(request).await.is_ok() {
            match self.audit.append(
                &subject,
                &params.handle,
                "custody.import",
                Decision::Allow,
                None,
            ) {
                Ok(_) => rpc_result(id, serde_json::json!({ "imported": true })),
                Err(_) => rpc_error(id, INTERNAL_ERROR, "audit operation failed"),
            }
        } else {
            let _ = self.audit.append(
                &subject,
                &params.handle,
                "custody.import",
                Decision::Refuse,
                None,
            );
            rpc_error(id, INTERNAL_ERROR, "custody operation failed")
        }
    }

    async fn provider_send(&self, id: u64, params: Value) -> JsonRpcResponse {
        let params: ProviderSendParams = match serde_json::from_value(params) {
            Ok(params) => params,
            Err(_) => return rpc_error(id, INVALID_PARAMS, "invalid params"),
        };
        let subject = params.authorization.subject.clone();
        if !self
            .authorized(&params.authorization, "custody.provider_send")
            .await
        {
            return rpc_error(id, UNAUTHORIZED, "unauthorized");
        }
        let Some(operation) =
            self.provider_operation_allowed(&subject, &params.handle, &params.request)
        else {
            let _ = self.audit.append(
                &subject,
                &params.handle,
                "custody.provider_send",
                Decision::Refuse,
                None,
            );
            return rpc_error(id, UNAUTHORIZED, "capability refused");
        };
        if let Ok(response) = self
            .custody
            .send(params.handle.clone(), params.request)
            .await
        {
            match serde_json::to_value(response) {
                Ok(value) => match self.audit.append(
                    &subject,
                    &params.handle,
                    operation.name(),
                    Decision::Allow,
                    value
                        .get("status")
                        .and_then(Value::as_u64)
                        .and_then(|status| u16::try_from(status).ok()),
                ) {
                    Ok(_) => rpc_result(id, value),
                    Err(_) => rpc_error(id, INTERNAL_ERROR, "audit operation failed"),
                },
                Err(_) => rpc_error(id, INTERNAL_ERROR, "custody operation failed"),
            }
        } else {
            let _ = self.audit.append(
                &subject,
                &params.handle,
                operation.name(),
                Decision::Refuse,
                None,
            );
            rpc_error(id, INTERNAL_ERROR, "custody operation failed")
        }
    }

    async fn authorized(&self, authorization: &RpcAuthorization, method: &str) -> bool {
        self.identity
            .verify(IdentityVerifyRequest {
                subject: authorization.subject.clone(),
                proof: authorization.proof.clone(),
                method: method.to_owned(),
            })
            .await
            .is_ok_and(|verification| verification.verified)
    }

    fn import_allowed(&self, handle: &str, provider: &ProviderPolicy) -> bool {
        self.policy.handle(handle).is_some_and(|item| {
            item.state == CapabilityState::Null
                && item.provider == *provider
                && valid_import_provider(provider)
        })
    }

    fn provider_operation_allowed(
        &self,
        subject: &str,
        handle: &str,
        request: &ProviderRequest,
    ) -> Option<Operation> {
        let operation = operation_for_request(request)?;
        let item = self.policy.handle(handle)?;
        (matches!(item.state, CapabilityState::Inner | CapabilityState::Outer)
            && item.principals.iter().any(|principal| principal == subject)
            && item.operations.contains(&operation)
            && !item.approvals.required
            && (item.budget.max_spend_usd == 0 || operation.allows_budget())
            && item.provider.host == request.host
            && item.provider.methods.contains(&request.method)
            && item
                .provider
                .paths
                .iter()
                .any(|path| provider_path_allowed(path, &request.path)))
        .then_some(operation)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RpcAuthorization {
    subject: String,
    proof: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ImportParams {
    authorization: RpcAuthorization,
    handle: String,
    secret: String,
    provider: ProviderPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderSendParams {
    authorization: RpcAuthorization,
    handle: String,
    request: ProviderRequest,
}

fn rpc_result(id: u64, result: Value) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: JSONRPC_VERSION.to_owned(),
        id,
        result: Some(result),
        error: None,
    }
}

fn rpc_error(id: u64, code: i64, message: &'static str) -> JsonRpcResponse {
    JsonRpcResponse {
        jsonrpc: JSONRPC_VERSION.to_owned(),
        id,
        result: None,
        error: Some(JsonRpcError {
            code,
            message: message.to_owned(),
        }),
    }
}

fn valid_import_provider(provider: &ProviderPolicy) -> bool {
    if provider.methods != [HttpMethod::Get] || provider.paths.is_empty() {
        return false;
    }
    match provider.host.as_str() {
        CLOUDFLARE_HOST => provider.paths.iter().all(|path| {
            matches!(
                path.as_str(),
                TOKEN_VERIFY_PATH | ZONES_READ_PATH | DNS_READ_PATH_TEMPLATE
            )
        }),
        HETZNER_HOST => provider.paths == [HETZNER_SERVERS_PATH],
        DIGITALOCEAN_HOST => provider.paths == [DIGITALOCEAN_DROPLETS_PATH],
        VULTR_HOST => provider.paths == [VULTR_INSTANCES_PATH],
        OVH_HOST => provider.paths == [OVH_VPS_PATH],
        _ => false,
    }
}

fn operation_for_request(request: &ProviderRequest) -> Option<Operation> {
    if request.method != HttpMethod::Get {
        return None;
    }
    match (request.host.as_str(), request.path.as_str()) {
        (CLOUDFLARE_HOST, TOKEN_VERIFY_PATH) => Some(Operation::CloudflareTokenVerify),
        (CLOUDFLARE_HOST, ZONES_READ_PATH) => Some(Operation::CloudflareZonesRead),
        (CLOUDFLARE_HOST, path) if provider_path_allowed(DNS_READ_PATH_TEMPLATE, path) => {
            Some(Operation::CloudflareDnsRead)
        }
        (HETZNER_HOST, HETZNER_SERVERS_PATH) => Some(Operation::HetznerServersRead),
        (DIGITALOCEAN_HOST, DIGITALOCEAN_DROPLETS_PATH) => {
            Some(Operation::DigitalOceanDropletsRead)
        }
        (VULTR_HOST, VULTR_INSTANCES_PATH) => Some(Operation::VultrInstancesRead),
        (OVH_HOST, OVH_VPS_PATH) => Some(Operation::OvhVpsRead),
        _ => None,
    }
}

#[derive(Clone)]
pub struct ProviderHttpConfig {
    pub timeout: Duration,
    pub connect_timeout: Duration,
    pub max_response_bytes: usize,
}

impl ProviderHttpConfig {
    fn validate(&self) -> Result<(), CustodianError> {
        if self.timeout.is_zero() || self.connect_timeout.is_zero() || self.max_response_bytes == 0
        {
            return Err(CustodianError::Refused);
        }
        Ok(())
    }
}

/// HTTPS sender pinned to the explicitly supported read-only provider slices.
pub struct CloudflareHttpSender {
    client: reqwest::Client,
    max_response_bytes: usize,
}

impl CloudflareHttpSender {
    pub fn new(config: &ProviderHttpConfig) -> Result<Self, CustodianError> {
        config.validate()?;
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.connect_timeout)
            .timeout(config.timeout)
            .build()
            .map_err(|_| CustodianError::Unavailable)?;
        Ok(Self {
            client,
            max_response_bytes: config.max_response_bytes,
        })
    }

    async fn send_inner(
        &self,
        request: ProviderRequest,
        authorization: Zeroizing<String>,
    ) -> Result<ProviderResponse, CustodianError> {
        validate_provider_request(&request)?;

        let url = reqwest::Url::parse(&format!("https://{}{}", request.host, request.path))
            .map_err(|_| CustodianError::Refused)?;
        if url.scheme() != "https"
            || url.host_str() != Some(request.host.as_str())
            || url.port().is_some()
            || url.username() != ""
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || url.path() != request.path
        {
            return Err(CustodianError::Refused);
        }

        let token = authorization
            .strip_prefix("Bearer ")
            .filter(|token| !token.is_empty())
            .ok_or(CustodianError::Refused)?;
        let token_pattern = Zeroizing::new(token.as_bytes().to_vec());
        let bearer_pattern = Zeroizing::new(authorization.as_bytes().to_vec());
        let mut header = reqwest::header::HeaderValue::from_bytes(authorization.as_bytes())
            .map_err(|_| CustodianError::Refused)?;
        header.set_sensitive(true);

        let response = self
            .client
            .get(url)
            .header(reqwest::header::AUTHORIZATION, header)
            .send()
            .await
            .map_err(|_| CustodianError::Unavailable)?;
        let status = response.status().as_u16();
        if response.content_length().is_some_and(|length| {
            length > u64::try_from(self.max_response_bytes).unwrap_or(u64::MAX)
        }) {
            return Err(CustodianError::ResponseTooLarge);
        }

        let mut body = Vec::with_capacity(
            response
                .content_length()
                .and_then(|length| usize::try_from(length).ok())
                .unwrap_or(0)
                .min(self.max_response_bytes),
        );
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|_| CustodianError::Unavailable)?;
            if body.len().saturating_add(chunk.len()) > self.max_response_bytes {
                return Err(CustodianError::ResponseTooLarge);
            }
            body.extend_from_slice(&chunk);
        }

        mask_all(&mut body, bearer_pattern.as_slice());
        mask_all(&mut body, token_pattern.as_slice());
        Ok(ProviderResponse { status, body })
    }
}

impl AuthenticatedSender for CloudflareHttpSender {
    fn send(
        &self,
        request: ProviderRequest,
        authorization: Zeroizing<String>,
    ) -> CustodyFuture<'_, ProviderResponse> {
        Box::pin(async move {
            self.send_inner(request, authorization)
                .await
                .map_err(|error| match error {
                    CustodianError::Refused => CustodyError::Refused("provider boundary"),
                    CustodianError::ResponseTooLarge => {
                        CustodyError::Protocol("provider response too large".to_owned())
                    }
                    CustodianError::Identity | CustodianError::Unavailable => {
                        CustodyError::Unavailable
                    }
                })
        })
    }
}

fn validate_provider_request(request: &ProviderRequest) -> Result<(), CustodianError> {
    if !matches!(
        request.host.as_str(),
        CLOUDFLARE_HOST | HETZNER_HOST | DIGITALOCEAN_HOST | VULTR_HOST | OVH_HOST
    ) || request.method != HttpMethod::Get
        || request.body.is_some()
        || request.redirect != RedirectPolicy::Deny
        || !request.path.starts_with('/')
        || request.path.starts_with("//")
        || request
            .path
            .chars()
            .any(|character| matches!(character, '?' | '#' | '\r' | '\n'))
        || operation_for_request(request).is_none()
    {
        return Err(CustodianError::Refused);
    }
    Ok(())
}

fn mask_all(body: &mut Vec<u8>, needle: &[u8]) {
    const MASK: &[u8] = b"[REDACTED]";
    if needle.is_empty() {
        return;
    }
    let mut cursor = 0;
    while let Some(offset) = body[cursor..]
        .windows(needle.len())
        .position(|window| window == needle)
    {
        let start = cursor + offset;
        body.splice(start..start + needle.len(), MASK.iter().copied());
        cursor = start + MASK.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DenyVerifier;
    struct NeverCustody;

    impl IdentityVerifier for DenyVerifier {
        fn verify(&self, _request: IdentityVerifyRequest) -> IdentityFuture<'_> {
            Box::pin(async { Ok(IdentityVerification { verified: false }) })
        }
    }

    impl SecretCustody for NeverCustody {
        fn import(&self, _request: ImportRequest) -> CustodyFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn send(
            &self,
            _handle: String,
            _request: ProviderRequest,
        ) -> CustodyFuture<'_, ProviderResponse> {
            Box::pin(async {
                Ok(ProviderResponse {
                    status: 500,
                    body: Vec::new(),
                })
            })
        }
    }

    #[tokio::test]
    async fn custody_rpc_refuses_unverified_callers() {
        let policy = Policy::parse(
            r#"# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "cloudflare-primary"
state = "outer"
principals = ["gaia"]
operations = ["cloudflare.zones.read"]
[handles.provider]
host = "api.cloudflare.com"
methods = ["GET"]
paths = ["/client/v4/zones"]
[handles.approvals]
required = false
[handles.budget]
max_spend_usd = 0
"#,
        )
        .unwrap_or_else(|error| panic!("{error}"));
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let audit = AuditLedger::open(directory.path().join("audit.jsonl"))
            .unwrap_or_else(|error| panic!("{error}"));
        let handler = CustodianHandler::new(
            Arc::new(NeverCustody),
            Arc::new(DenyVerifier),
            Arc::new(policy),
            Arc::new(audit),
        );
        let response = handler
            .handle(JsonRpcRequest {
                jsonrpc: JSONRPC_VERSION.to_owned(),
                id: 7,
                method: "custody.provider_send".to_owned(),
                params: serde_json::json!({
                    "authorization": {"subject": "attacker", "proof": [1, 2, 3]},
                    "handle": "cloudflare-primary",
                    "request": {
                        "host": CLOUDFLARE_HOST,
                        "method": "GET",
                        "path": "/client/v4/zones",
                        "body": null,
                        "redirect": "deny"
                    }
                }),
            })
            .await;
        assert_eq!(response.error.map(|error| error.code), Some(UNAUTHORIZED));
    }

    #[test]
    fn masks_bearer_and_bare_token() {
        let mut body = b"Bearer secret; reflected=secret".to_vec();
        mask_all(&mut body, b"Bearer secret");
        mask_all(&mut body, b"secret");
        assert_eq!(body, b"[REDACTED]; reflected=[REDACTED]");
    }

    #[test]
    fn provider_boundary_rejects_non_get_and_authority_paths() {
        let mut request = ProviderRequest {
            host: CLOUDFLARE_HOST.to_owned(),
            method: HttpMethod::Post,
            path: "/client/v4/zones".to_owned(),
            body: None,
            redirect: RedirectPolicy::Deny,
        };
        assert!(validate_provider_request(&request).is_err());
        request.method = HttpMethod::Get;
        request.path = "//evil.invalid/path".to_owned();
        assert!(validate_provider_request(&request).is_err());
    }

    #[test]
    fn vps_boundaries_allow_only_exact_inventory_routes() {
        for (host, path, operation) in [
            (
                HETZNER_HOST,
                HETZNER_SERVERS_PATH,
                Operation::HetznerServersRead,
            ),
            (
                DIGITALOCEAN_HOST,
                DIGITALOCEAN_DROPLETS_PATH,
                Operation::DigitalOceanDropletsRead,
            ),
            (
                VULTR_HOST,
                VULTR_INSTANCES_PATH,
                Operation::VultrInstancesRead,
            ),
            (OVH_HOST, OVH_VPS_PATH, Operation::OvhVpsRead),
        ] {
            let request = ProviderRequest {
                host: host.to_owned(),
                method: HttpMethod::Get,
                path: path.to_owned(),
                body: None,
                redirect: RedirectPolicy::Deny,
            };
            assert_eq!(operation_for_request(&request), Some(operation));
            assert!(validate_provider_request(&request).is_ok());
            let mut generic = request;
            generic.path = "/v1/generic".to_owned();
            assert!(validate_provider_request(&generic).is_err());
        }
    }
}
