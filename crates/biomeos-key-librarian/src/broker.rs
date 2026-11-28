use std::sync::Arc;

use thiserror::Error;

use crate::audit::{AuditError, AuditLedger, Decision};
use crate::cloudflare::{DnsPlan, DnsRecord, plan_dns};
use crate::custody::{
    CustodyError, ProviderRequest, ProviderResponse, RedirectPolicy, SecretCustody,
};
use crate::policy::{CapabilityState, HttpMethod, Operation, Policy};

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
        requester: &str,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.read(
            requester,
            handle,
            Operation::CloudflareTokenVerify,
            "/client/v4/user/tokens/verify".to_owned(),
        )
        .await
    }

    pub async fn zones_read(
        &self,
        requester: &str,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.read(
            requester,
            handle,
            Operation::CloudflareZonesRead,
            "/client/v4/zones".to_owned(),
        )
        .await
    }

    pub async fn dns_read(
        &self,
        requester: &str,
        handle: &str,
        zone_id: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        if !valid_identifier(zone_id) {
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
        requester: &str,
        handle: &str,
        current: &[DnsRecord],
        desired: &[DnsRecord],
    ) -> Result<DnsPlan, BrokerError> {
        self.authorize(
            requester,
            handle,
            Operation::CloudflareDnsPlan,
            CapabilityState::Inner,
        )?;
        let plan = plan_dns(current, desired);
        self.audit.append(
            requester,
            handle,
            Operation::CloudflareDnsPlan.name(),
            Decision::Allow,
            None,
        )?;
        Ok(plan)
    }

    async fn read(
        &self,
        requester: &str,
        handle: &str,
        operation: Operation,
        path: String,
    ) -> Result<ProviderResponse, BrokerError> {
        let provider = match self.authorize(requester, handle, operation, CapabilityState::Outer) {
            Ok(provider) => provider,
            Err(error) => {
                self.audit
                    .append(requester, handle, operation.name(), Decision::Refuse, None)?;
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
                    requester,
                    handle,
                    operation.name(),
                    Decision::Allow,
                    Some(response.status),
                )?;
                Ok(response)
            }
            Err(error) => {
                self.audit
                    .append(requester, handle, operation.name(), Decision::Refuse, None)?;
                Err(error.into())
            }
        }
    }

    fn authorize(
        &self,
        requester: &str,
        handle: &str,
        operation: Operation,
        minimum_state: CapabilityState,
    ) -> Result<String, BrokerError> {
        let item = self.policy.handle(handle).ok_or(BrokerError::Refused)?;
        let state_allowed = match minimum_state {
            CapabilityState::Null => true,
            CapabilityState::Outer => {
                matches!(item.state, CapabilityState::Outer | CapabilityState::Inner)
            }
            CapabilityState::Inner => item.state == CapabilityState::Inner,
        };
        if !state_allowed
            || !item
                .principals
                .iter()
                .any(|principal| principal == requester)
            || !item.operations.contains(&operation)
            || item.approvals.required
            || item.budget.max_spend_usd != 0
        {
            return Err(BrokerError::Refused);
        }
        Ok(item.provider.host.clone())
    }

    fn refuse<T>(
        &self,
        requester: &str,
        handle: &str,
        operation: Operation,
    ) -> Result<T, BrokerError> {
        self.audit
            .append(requester, handle, operation.name(), Decision::Refuse, None)?;
        Err(BrokerError::Refused)
    }
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custody::{CustodyFuture, ImportRequest};

    struct NoopCustody;

    impl SecretCustody for NoopCustody {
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
                    status: 200,
                    body: Vec::new(),
                })
            })
        }
    }

    fn broker(state: &str, principals: &str) -> Broker<NoopCustody> {
        let source = format!(
            r#"
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "cf"
state = "{state}"
principals = [{principals}]
operations = ["cloudflare.token.verify", "cloudflare.dns.plan"]
[handles.provider]
host = "api.cloudflare.com"
methods = ["GET"]
paths = ["/client/v4/user/tokens/verify"]
[handles.approvals]
required = false
[handles.budget]
max_spend_usd = 0
"#
        );
        let policy = Policy::parse(&source).unwrap_or_else(|error| panic!("{error}"));
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = directory.keep().join("audit.jsonl");
        let audit = AuditLedger::open(path).unwrap_or_else(|error| panic!("{error}"));
        Broker::new(policy, Arc::new(NoopCustody), Arc::new(audit))
    }

    #[tokio::test]
    async fn state_and_principal_are_enforced() {
        assert!(
            broker("null", "\"gaia\"")
                .token_verify("gaia", "cf")
                .await
                .is_err()
        );
        assert!(
            broker("outer", "\"gaia\"")
                .token_verify("other", "cf")
                .await
                .is_err()
        );
        assert!(
            broker("outer", "\"gaia\"")
                .token_verify("gaia", "cf")
                .await
                .is_ok()
        );
        assert!(
            broker("outer", "\"gaia\"")
                .dns_plan("gaia", "cf", &[], &[])
                .is_err()
        );
        assert!(
            broker("inner", "\"gaia\"")
                .dns_plan("gaia", "cf", &[], &[])
                .is_ok()
        );
    }
}
