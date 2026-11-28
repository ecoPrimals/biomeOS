//! Typed, plan-only VPS operations.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::policy::BudgetPolicy;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum VpsProvider {
    Hetzner,
    DigitalOcean,
    Vultr,
    Ovh,
}

impl VpsProvider {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hetzner => "hetzner",
            Self::DigitalOcean => "digitalocean",
            Self::Vultr => "vultr",
            Self::Ovh => "ovh",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VpsDeploymentSpec {
    /// Immutable provider identifier for a node that already exists.
    pub node_id: String,
    pub region: String,
    pub server_type: String,
    pub estimated_monthly_usd: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VpsDeploymentPlan {
    pub provider: String,
    pub spec: VpsDeploymentSpec,
    pub monthly_budget_usd: u64,
    pub apply_supported: bool,
    pub owner_approval_required: bool,
}

/// Backward-compatible name for callers of the original Hetzner-only API.
pub type VpsServerSpec = VpsDeploymentSpec;
/// Backward-compatible name for callers of the original Hetzner-only API.
pub type VpsServerPlan = VpsDeploymentPlan;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum VpsPlanError {
    #[error("invalid VPS specification")]
    InvalidSpec,
    #[error("VPS region is not allowed")]
    RegionRefused,
    #[error("VPS size is not allowed")]
    SizeRefused,
    #[error("VPS plan exceeds the monthly budget")]
    BudgetRefused,
}

pub fn plan_existing_node(
    provider: VpsProvider,
    spec: VpsDeploymentSpec,
    budget: &BudgetPolicy,
) -> Result<VpsDeploymentPlan, VpsPlanError> {
    if !safe_node_id(&spec.node_id)
        || !safe_name(&spec.region)
        || !safe_name(&spec.server_type)
        || spec.estimated_monthly_usd == 0
    {
        return Err(VpsPlanError::InvalidSpec);
    }
    if !budget
        .allowed_regions
        .iter()
        .any(|region| region == &spec.region)
    {
        return Err(VpsPlanError::RegionRefused);
    }
    if !budget
        .allowed_sizes
        .iter()
        .any(|server_type| server_type == &spec.server_type)
    {
        return Err(VpsPlanError::SizeRefused);
    }
    if spec.estimated_monthly_usd > budget.max_spend_usd {
        return Err(VpsPlanError::BudgetRefused);
    }
    Ok(VpsDeploymentPlan {
        provider: provider.name().to_owned(),
        spec,
        monthly_budget_usd: budget.max_spend_usd,
        apply_supported: false,
        owner_approval_required: true,
    })
}

pub fn plan_hetzner_server(
    spec: VpsServerSpec,
    budget: &BudgetPolicy,
) -> Result<VpsServerPlan, VpsPlanError> {
    plan_existing_node(VpsProvider::Hetzner, spec, budget)
}

fn safe_node_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn safe_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn budget() -> BudgetPolicy {
        BudgetPolicy {
            max_spend_usd: 20,
            allowed_regions: vec!["fsn1".to_owned()],
            allowed_sizes: vec!["cx23".to_owned()],
        }
    }

    fn spec() -> VpsServerSpec {
        VpsServerSpec {
            node_id: "existing-node-123".to_owned(),
            region: "fsn1".to_owned(),
            server_type: "cx23".to_owned(),
            estimated_monthly_usd: 5,
        }
    }

    #[test]
    fn plan_is_bounded_and_never_applies() {
        let plan = plan_hetzner_server(spec(), &budget()).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(plan.monthly_budget_usd, 20);
        assert!(!plan.apply_supported);
        assert!(plan.owner_approval_required);
        assert_eq!(plan.spec.node_id, "existing-node-123");
    }

    #[test]
    fn region_size_and_budget_are_enforced() {
        let mut wrong_region = spec();
        wrong_region.region = "ash".to_owned();
        assert_eq!(
            plan_hetzner_server(wrong_region, &budget()),
            Err(VpsPlanError::RegionRefused)
        );

        let mut too_large = spec();
        too_large.estimated_monthly_usd = 21;
        assert_eq!(
            plan_hetzner_server(too_large, &budget()),
            Err(VpsPlanError::BudgetRefused)
        );
    }
}
