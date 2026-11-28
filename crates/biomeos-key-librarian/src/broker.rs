use std::sync::Arc;

use thiserror::Error;

use crate::audit::{AuditError, AuditLedger, Decision};
use crate::cloudflare::{DnsPlan, DnsRecord, plan_dns};
use crate::custody::{
    CustodyError, ProviderRequest, ProviderResponse, RedirectPolicy, SecretCustody,
};
use crate::identity::VerifiedPrincipal;
use crate::policy::{
    CapabilityState, HETZNER_SERVERS_PATH, HttpMethod, Operation, Policy, TOKEN_VERIFY_PATH,
    ZONES_READ_PATH, valid_zone_id,
};
use crate::vps::{VpsServerPlan, VpsServerSpec, plan_hetzner_server};

#[derive(Debug, Error)]
pub enum BrokerError {
    #[error("capability refused")]
    Refused,
    #[error("custody failed: {0}")]
    Custody(#[from] CustodyError),
    #[error("audit failed: {0}")]
    Audit(#[from] AuditError),
}

pub struct Broker<C> {
    policy: Policy,
    custody: Arc<C>,
    audit: Arc<AuditLedger>,
}

impl<C: SecretCustody> Broker<C> {
    pub fn new(policy: Policy, custody: Arc<C>, audit: Arc<AuditLedger>) -> Self {
        Self {
            policy,
            custody,
            audit,
        }
    }

    pub async fn token_verify(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.read(
            requester,
            handle,
            Operation::CloudflareTokenVerify,
            TOKEN_VERIFY_PATH.to_owned(),
        )
        .await
    }

    pub async fn zones_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.read(
            requester,
            handle,
            Operation::CloudflareZonesRead,
            ZONES_READ_PATH.to_owned(),
        )
        .await
    }

    pub async fn dns_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        zone_id: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        if !valid_zone_id(zone_id) {
            return self.refuse(requester, handle, Operation::CloudflareDnsRead);
        }
        self.read(
            requester,
            handle,
            Operation::CloudflareDnsRead,
            format!("/client/v4/zones/{zone_id}/dns_records"),
        )
        .await
    }

    pub fn dns_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        current: &[DnsRecord],
        desired: &[DnsRecord],
    ) -> Result<DnsPlan, BrokerError> {
        if self
            .authorize(
                requester,
                handle,
                Operation::CloudflareDnsPlan,
                CapabilityState::Inner,
            )
            .is_err()
        {
            return self.refuse(requester, handle, Operation::CloudflareDnsPlan);
        }
        let plan = plan_dns(current, desired);
        self.audit.append(
            requester.as_str(),
            handle,
            Operation::CloudflareDnsPlan.name(),
            Decision::Allow,
            None,
        )?;
        Ok(plan)
    }

    pub async fn hetzner_servers_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.read(
            requester,
            handle,
            Operation::HetznerServersRead,
            HETZNER_SERVERS_PATH.to_owned(),
        )
        .await
    }

    pub fn hetzner_server_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        spec: VpsServerSpec,
    ) -> Result<VpsServerPlan, BrokerError> {
        if self
            .authorize(
                requester,
                handle,
                Operation::HetznerServerPlan,
                CapabilityState::Inner,
            )
            .is_err()
        {
            return self.refuse(requester, handle, Operation::HetznerServerPlan);
        }
        let Some(item) = self.policy.handle(handle) else {
            return self.refuse(requester, handle, Operation::HetznerServerPlan);
        };
        let Ok(plan) = plan_hetzner_server(spec, &item.budget) else {
            return self.refuse(requester, handle, Operation::HetznerServerPlan);
        };
        self.audit.append(
            requester.as_str(),
            handle,
            Operation::HetznerServerPlan.name(),
            Decision::Allow,
            None,
        )?;
        Ok(plan)
    }

    async fn read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        operation: Operation,
        path: String,
    ) -> Result<ProviderResponse, BrokerError> {
        let provider = match self.authorize(requester, handle, operation, CapabilityState::Outer) {
            Ok(provider) => provider,
            Err(error) => {
                self.audit.append(
                    requester.as_str(),
                    handle,
                    operation.name(),
                    Decision::Refuse,
                    None,
                )?;
                return Err(error);
            }
        };
        let response = self
            .custody
            .send(
                handle.to_owned(),
                ProviderRequest {
                    host: provider,
                    method: HttpMethod::Get,
                    path,
                    body: None,
                    redirect: RedirectPolicy::Deny,
                },
            )
            .await;
        match response {
            Ok(response) => {
                self.audit.append(
                    requester.as_str(),
                    handle,
                    operation.name(),
                    Decision::Allow,
                    Some(response.status),
                )?;
                Ok(response)
            }
            Err(error) => {
                self.audit.append(
                    requester.as_str(),
                    handle,
                    operation.name(),
                    Decision::Refuse,
                    None,
                )?;
                Err(error.into())
            }
        }
    }

    fn authorize(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        operation: Operation,
        minimum_state: CapabilityState,
    ) -> Result<String, BrokerError> {
        let item = self.policy.handle(handle).ok_or(BrokerError::Refused)?;
        let state_allowed = match minimum_state {
            CapabilityState::Null => item.state == CapabilityState::Null,
            CapabilityState::Outer => {
                matches!(item.state, CapabilityState::Outer | CapabilityState::Inner)
            }
            CapabilityState::Inner => item.state == CapabilityState::Inner,
        };
        if !state_allowed
            || !item
                .principals
                .iter()
                .any(|principal| principal == requester.as_str())
            || !item.operations.contains(&operation)
            || item.approvals.required
            || (item.budget.max_spend_usd != 0 && !operation.allows_budget())
        {
            return Err(BrokerError::Refused);
        }
        Ok(item.provider.host.clone())
    }

    fn refuse<T>(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        operation: Operation,
    ) -> Result<T, BrokerError> {
        self.audit.append(
            requester.as_str(),
            handle,
            operation.name(),
            Decision::Refuse,
            None,
        )?;
        Err(BrokerError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::audit::AuditEntry;
    use crate::custody::{CustodyFuture, ImportRequest};

    #[derive(Default)]
    struct CaptureCustody {
        requests: Mutex<Vec<ProviderRequest>>,
    }

    impl SecretCustody for CaptureCustody {
        fn import(&self, _request: ImportRequest) -> CustodyFuture<'_, ()> {
            Box::pin(async { Ok(()) })
        }

        fn send(
            &self,
            _handle: String,
            request: ProviderRequest,
        ) -> CustodyFuture<'_, ProviderResponse> {
            Box::pin(async move {
                self.requests
                    .lock()
                    .map_err(|_| CustodyError::Unavailable)?
                    .push(request);
                Ok(ProviderResponse {
                    status: 200,
                    body: Vec::new(),
                })
            })
        }
    }

    fn broker(
        state: &str,
        principals: &str,
        approval: bool,
    ) -> (
        Broker<CaptureCustody>,
        Arc<CaptureCustody>,
        std::path::PathBuf,
    ) {
        let source = format!(
            r#"
# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "cf"
state = "{state}"
principals = [{principals}]
operations = [
  "cloudflare.token.verify",
  "cloudflare.zones.read",
  "cloudflare.dns.read",
  "cloudflare.dns.plan",
]
[handles.provider]
host = "api.cloudflare.com"
methods = ["GET"]
paths = [
  "/client/v4/user/tokens/verify",
  "/client/v4/zones",
  "/client/v4/zones/{{zone_id}}/dns_records",
]
[handles.approvals]
required = {approval}
[handles.budget]
max_spend_usd = 0
"#
        );
        let policy = Policy::parse(&source).unwrap_or_else(|error| panic!("{error}"));
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = directory.keep().join("audit.jsonl");
        let audit = AuditLedger::open(&path).unwrap_or_else(|error| panic!("{error}"));
        let custody = Arc::new(CaptureCustody::default());
        (
            Broker::new(policy, Arc::clone(&custody), Arc::new(audit)),
            custody,
            path,
        )
    }

    #[tokio::test]
    async fn cloudflare_operations_map_to_exact_paths() {
        let (broker, custody, _) = broker("inner", "\"gaia\"", false);
        let gaia = VerifiedPrincipal::for_test("gaia");
        assert!(broker.token_verify(&gaia, "cf").await.is_ok());
        assert!(broker.zones_read(&gaia, "cf").await.is_ok());
        assert!(broker.dns_read(&gaia, "cf", "zone_123-abc").await.is_ok());
        assert!(broker.dns_plan(&gaia, "cf", &[], &[]).is_ok());
        let requests = custody
            .requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let paths: Vec<_> = requests
            .iter()
            .map(|request| request.path.as_str())
            .collect();
        assert_eq!(
            paths,
            [
                TOKEN_VERIFY_PATH,
                ZONES_READ_PATH,
                "/client/v4/zones/zone_123-abc/dns_records",
            ]
        );
        assert!(
            requests
                .iter()
                .all(|request| request.method == HttpMethod::Get)
        );
    }

    #[tokio::test]
    async fn invalid_zone_ids_are_refused_before_custody() {
        let (broker, custody, path) = broker("outer", "\"gaia\"", false);
        let gaia = VerifiedPrincipal::for_test("gaia");
        for zone_id in ["", ".", "..", "a/b", "a?x=1", "a#fragment", "a%2fb"] {
            assert!(broker.dns_read(&gaia, "cf", zone_id).await.is_err());
        }
        assert!(
            custody
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
        );
        assert_eq!(crate::audit::verify(&path).unwrap_or_default(), 7);
    }

    #[tokio::test]
    async fn state_principal_and_approval_matrix_is_enforced() {
        let gaia = VerifiedPrincipal::for_test("gaia");
        let (null, _, _) = broker("null", "", false);
        assert!(null.token_verify(&gaia, "cf").await.is_err());
        assert!(null.zones_read(&gaia, "cf").await.is_err());
        assert!(null.dns_read(&gaia, "cf", "zone").await.is_err());
        assert!(null.dns_plan(&gaia, "cf", &[], &[]).is_err());

        let (outer, _, _) = broker("outer", "\"gaia\"", false);
        assert!(outer.token_verify(&gaia, "cf").await.is_ok());
        assert!(outer.zones_read(&gaia, "cf").await.is_ok());
        assert!(outer.dns_read(&gaia, "cf", "zone").await.is_ok());
        assert!(outer.dns_plan(&gaia, "cf", &[], &[]).is_err());

        let (inner, _, _) = broker("inner", "\"gaia\"", false);
        assert!(inner.token_verify(&gaia, "cf").await.is_ok());
        assert!(inner.zones_read(&gaia, "cf").await.is_ok());
        assert!(inner.dns_read(&gaia, "cf", "zone").await.is_ok());
        assert!(inner.dns_plan(&gaia, "cf", &[], &[]).is_ok());

        for approval in [false, true] {
            let requester = if approval { "gaia" } else { "other" };
            let requester = VerifiedPrincipal::for_test(requester);
            let (refused, _, _) = broker("inner", "\"gaia\"", approval);
            assert!(refused.token_verify(&requester, "cf").await.is_err());
            assert!(refused.zones_read(&requester, "cf").await.is_err());
            assert!(refused.dns_read(&requester, "cf", "zone").await.is_err());
            assert!(refused.dns_plan(&requester, "cf", &[], &[]).is_err());
        }
    }

    #[test]
    fn refused_dns_plan_is_audited() {
        let (broker, _, path) = broker("outer", "\"gaia\"", false);
        let gaia = VerifiedPrincipal::for_test("gaia");
        assert!(broker.dns_plan(&gaia, "cf", &[], &[]).is_err());
        let text = std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{error}"));
        let entry: AuditEntry =
            serde_json::from_str(text.trim()).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(entry.operation, Operation::CloudflareDnsPlan.name());
        assert_eq!(entry.decision, Decision::Refuse);
    }
}
