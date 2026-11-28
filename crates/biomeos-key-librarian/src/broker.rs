use std::sync::Arc;

use thiserror::Error;

use crate::audit::{AuditError, AuditLedger, Decision};
use crate::cloudflare::{DnsPlan, DnsRecord, plan_dns};
use crate::custody::{
    CustodyError, ProviderRequest, ProviderResponse, RedirectPolicy, SecretCustody,
};
use crate::identity::VerifiedPrincipal;
use crate::policy::{
    CapabilityState, DIGITALOCEAN_DROPLETS_PATH, HETZNER_SERVERS_PATH, HttpMethod, OVH_VPS_PATH,
    Operation, Policy, TOKEN_VERIFY_PATH, VULTR_INSTANCES_PATH, ZONES_READ_PATH, valid_zone_id,
};
use crate::vps::{
    VpsDeploymentPlan, VpsDeploymentSpec, VpsProvider, VpsServerPlan, VpsServerSpec,
    plan_existing_node,
};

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
        self.vps_inventory_read(requester, handle, VpsProvider::Hetzner)
            .await
    }

    pub fn hetzner_server_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        spec: VpsServerSpec,
    ) -> Result<VpsServerPlan, BrokerError> {
        self.existing_node_deployment_plan(requester, handle, VpsProvider::Hetzner, spec)
    }

    pub async fn digitalocean_droplets_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.vps_inventory_read(requester, handle, VpsProvider::DigitalOcean)
            .await
    }

    pub fn digitalocean_droplet_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        spec: VpsDeploymentSpec,
    ) -> Result<VpsDeploymentPlan, BrokerError> {
        self.existing_node_deployment_plan(requester, handle, VpsProvider::DigitalOcean, spec)
    }

    pub async fn vultr_instances_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.vps_inventory_read(requester, handle, VpsProvider::Vultr)
            .await
    }

    pub fn vultr_instance_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        spec: VpsDeploymentSpec,
    ) -> Result<VpsDeploymentPlan, BrokerError> {
        self.existing_node_deployment_plan(requester, handle, VpsProvider::Vultr, spec)
    }

    pub async fn ovh_vps_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
    ) -> Result<ProviderResponse, BrokerError> {
        self.vps_inventory_read(requester, handle, VpsProvider::Ovh)
            .await
    }

    pub fn ovh_vps_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        spec: VpsDeploymentSpec,
    ) -> Result<VpsDeploymentPlan, BrokerError> {
        self.existing_node_deployment_plan(requester, handle, VpsProvider::Ovh, spec)
    }

    /// Typed inventory operation: callers choose a provider enum, never a URL.
    pub async fn vps_inventory_read(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        provider: VpsProvider,
    ) -> Result<ProviderResponse, BrokerError> {
        let (operation, path) = match provider {
            VpsProvider::Hetzner => (Operation::HetznerServersRead, HETZNER_SERVERS_PATH),
            VpsProvider::DigitalOcean => (
                Operation::DigitalOceanDropletsRead,
                DIGITALOCEAN_DROPLETS_PATH,
            ),
            VpsProvider::Vultr => (Operation::VultrInstancesRead, VULTR_INSTANCES_PATH),
            VpsProvider::Ovh => (Operation::OvhVpsRead, OVH_VPS_PATH),
        };
        self.read(requester, handle, operation, path.to_owned())
            .await
    }

    /// Produces a plan for an existing node. There is deliberately no apply API.
    pub fn existing_node_deployment_plan(
        &self,
        requester: &VerifiedPrincipal,
        handle: &str,
        provider: VpsProvider,
        spec: VpsDeploymentSpec,
    ) -> Result<VpsDeploymentPlan, BrokerError> {
        let operation = match provider {
            VpsProvider::Hetzner => Operation::HetznerServerPlan,
            VpsProvider::DigitalOcean => Operation::DigitalOceanDropletPlan,
            VpsProvider::Vultr => Operation::VultrInstancePlan,
            VpsProvider::Ovh => Operation::OvhVpsPlan,
        };
        if self
            .authorize(requester, handle, operation, CapabilityState::Inner)
            .is_err()
        {
            return self.refuse(requester, handle, operation);
        }
        let Some(item) = self.policy.handle(handle) else {
            return self.refuse(requester, handle, operation);
        };
        let Ok(plan) = plan_existing_node(provider, spec, &item.budget) else {
            return self.refuse(requester, handle, operation);
        };
        self.audit.append(
            requester.as_str(),
            handle,
            operation.name(),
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

    fn vps_broker(
        prefix: &str,
        inventory: &str,
        plan: &str,
        host: &str,
        path: &str,
        approval: bool,
    ) -> (
        Broker<CaptureCustody>,
        Arc<CaptureCustody>,
        std::path::PathBuf,
    ) {
        let source = format!(
            r#"# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "vps"
state = "inner"
principals = ["gaia"]
operations = ["{prefix}.{inventory}.read", "{prefix}.{plan}.plan"]
[handles.provider]
host = "{host}"
methods = ["GET"]
paths = ["{path}"]
[handles.approvals]
required = {approval}
[handles.budget]
max_spend_usd = 20
allowed_regions = ["region"]
allowed_sizes = ["size"]
"#
        );
        let policy = Policy::parse(&source).unwrap_or_else(|error| panic!("{error}"));
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let ledger = directory.keep().join("audit.jsonl");
        let audit = AuditLedger::open(&ledger).unwrap_or_else(|error| panic!("{error}"));
        let custody = Arc::new(CaptureCustody::default());
        (
            Broker::new(policy, Arc::clone(&custody), Arc::new(audit)),
            custody,
            ledger,
        )
    }

    fn deployment_spec() -> VpsDeploymentSpec {
        VpsDeploymentSpec {
            node_id: "existing-123".to_owned(),
            region: "region".to_owned(),
            server_type: "size".to_owned(),
            estimated_monthly_usd: 10,
        }
    }

    #[tokio::test]
    async fn all_vps_providers_use_exact_read_boundaries_and_plan_existing_nodes() {
        let gaia = VerifiedPrincipal::for_test("gaia");
        for (provider, inventory, plan_name, host, path) in [
            (
                VpsProvider::Hetzner,
                "servers",
                "server",
                "api.hetzner.cloud",
                HETZNER_SERVERS_PATH,
            ),
            (
                VpsProvider::DigitalOcean,
                "droplets",
                "droplet",
                "api.digitalocean.com",
                DIGITALOCEAN_DROPLETS_PATH,
            ),
            (
                VpsProvider::Vultr,
                "instances",
                "instance",
                "api.vultr.com",
                VULTR_INSTANCES_PATH,
            ),
            (
                VpsProvider::Ovh,
                "vps",
                "vps",
                "eu.api.ovh.com",
                OVH_VPS_PATH,
            ),
        ] {
            let (broker, custody, ledger) =
                vps_broker(provider.name(), inventory, plan_name, host, path, false);
            let read = match provider {
                VpsProvider::Hetzner => broker.hetzner_servers_read(&gaia, "vps").await,
                VpsProvider::DigitalOcean => broker.digitalocean_droplets_read(&gaia, "vps").await,
                VpsProvider::Vultr => broker.vultr_instances_read(&gaia, "vps").await,
                VpsProvider::Ovh => broker.ovh_vps_read(&gaia, "vps").await,
            };
            assert!(read.is_ok());
            let plan = match provider {
                VpsProvider::Hetzner => broker.hetzner_server_plan(&gaia, "vps", deployment_spec()),
                VpsProvider::DigitalOcean => {
                    broker.digitalocean_droplet_plan(&gaia, "vps", deployment_spec())
                }
                VpsProvider::Vultr => broker.vultr_instance_plan(&gaia, "vps", deployment_spec()),
                VpsProvider::Ovh => broker.ovh_vps_plan(&gaia, "vps", deployment_spec()),
            }
            .unwrap_or_else(|error| panic!("{error}"));
            assert_eq!(plan.provider, provider.name());
            assert!(!plan.apply_supported);
            let requests = custody
                .requests
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            assert_eq!(
                requests.as_slice(),
                [ProviderRequest {
                    host: host.to_owned(),
                    method: HttpMethod::Get,
                    path: path.to_owned(),
                    body: None,
                    redirect: RedirectPolicy::Deny,
                }]
            );
            assert_eq!(crate::audit::verify(&ledger).unwrap_or_default(), 2);
        }
    }

    #[test]
    fn vps_budget_and_approval_refusals_are_audited() {
        let gaia = VerifiedPrincipal::for_test("gaia");
        let (broker, _, ledger) = vps_broker(
            "vultr",
            "instances",
            "instance",
            "api.vultr.com",
            VULTR_INSTANCES_PATH,
            false,
        );
        let mut too_expensive = deployment_spec();
        too_expensive.estimated_monthly_usd = 21;
        assert!(
            broker
                .vultr_instance_plan(&gaia, "vps", too_expensive)
                .is_err()
        );
        let (approval, _, approval_ledger) =
            vps_broker("ovh", "vps", "vps", "eu.api.ovh.com", OVH_VPS_PATH, true);
        assert!(
            approval
                .ovh_vps_plan(&gaia, "vps", deployment_spec())
                .is_err()
        );
        assert_eq!(crate::audit::verify(&ledger).unwrap_or_default(), 1);
        assert_eq!(
            crate::audit::verify(&approval_ledger).unwrap_or_default(),
            1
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
