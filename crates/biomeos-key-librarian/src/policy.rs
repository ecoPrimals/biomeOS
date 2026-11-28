use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const POLICY_SCHEMA: &str = "gaia.capability-policy/v1";
pub const POLICY_MAGIC: &str = "# gaia-capability-policy/v1";
pub const TOKEN_VERIFY_PATH: &str = "/client/v4/user/tokens/verify";
pub const ZONES_READ_PATH: &str = "/client/v4/zones";
pub const DNS_READ_PATH_TEMPLATE: &str = "/client/v4/zones/{zone_id}/dns_records";
pub const HETZNER_SERVERS_PATH: &str = "/v1/servers";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub schema: String,
    pub handles: Vec<HandlePolicy>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HandlePolicy {
    pub handle: String,
    pub state: CapabilityState,
    pub principals: Vec<String>,
    pub operations: Vec<Operation>,
    pub provider: ProviderPolicy,
    pub approvals: ApprovalPolicy,
    pub budget: BudgetPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CapabilityState {
    Null,
    Outer,
    Inner,
}

/// Secret-free evidence required to move a capability boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TransitionEvidence {
    pub custody_imported: bool,
    pub owner_approved: bool,
    pub outer_access_revoked: bool,
}

/// Validate a state transition without moving or exposing the underlying key.
pub const fn transition_allowed(
    from: CapabilityState,
    to: CapabilityState,
    evidence: TransitionEvidence,
) -> bool {
    match (from, to) {
        (current, next) if current as u8 == next as u8 => true,
        (_, CapabilityState::Null) => true,
        (CapabilityState::Null, CapabilityState::Inner) => evidence.custody_imported,
        (CapabilityState::Inner, CapabilityState::Outer) => evidence.owner_approved,
        (CapabilityState::Outer, CapabilityState::Inner) => evidence.outer_access_revoked,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Operation {
    #[serde(rename = "cloudflare.token.verify")]
    CloudflareTokenVerify,
    #[serde(rename = "cloudflare.zones.read")]
    CloudflareZonesRead,
    #[serde(rename = "cloudflare.dns.read")]
    CloudflareDnsRead,
    #[serde(rename = "cloudflare.dns.plan")]
    CloudflareDnsPlan,
    #[serde(rename = "hetzner.servers.read")]
    HetznerServersRead,
    #[serde(rename = "hetzner.server.plan")]
    HetznerServerPlan,
}

impl Operation {
    pub const fn name(self) -> &'static str {
        match self {
            Self::CloudflareTokenVerify => "cloudflare.token.verify",
            Self::CloudflareZonesRead => "cloudflare.zones.read",
            Self::CloudflareDnsRead => "cloudflare.dns.read",
            Self::CloudflareDnsPlan => "cloudflare.dns.plan",
            Self::HetznerServersRead => "hetzner.servers.read",
            Self::HetznerServerPlan => "hetzner.server.plan",
        }
    }

    const fn provider_path(self) -> Option<&'static str> {
        match self {
            Self::CloudflareTokenVerify => Some(TOKEN_VERIFY_PATH),
            Self::CloudflareZonesRead => Some(ZONES_READ_PATH),
            Self::CloudflareDnsRead => Some(DNS_READ_PATH_TEMPLATE),
            Self::HetznerServersRead => Some(HETZNER_SERVERS_PATH),
            Self::CloudflareDnsPlan | Self::HetznerServerPlan => None,
        }
    }

    pub const fn allows_budget(self) -> bool {
        matches!(self, Self::HetznerServersRead | Self::HetznerServerPlan)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderPolicy {
    pub host: String,
    pub methods: Vec<HttpMethod>,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
}

impl HttpMethod {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ApprovalPolicy {
    pub required: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BudgetPolicy {
    pub max_spend_usd: u64,
    #[serde(default)]
    pub allowed_regions: Vec<String>,
    #[serde(default)]
    pub allowed_sizes: Vec<String>,
}

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("policy path must end in .policy.pi")]
    Extension,
    #[error("policy must begin with the gaia capability-policy magic header")]
    Magic,
    #[error("could not read policy: {0}")]
    Read(#[from] std::io::Error),
    #[error("invalid policy TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("unsupported schema {0:?}")]
    Schema(String),
    #[error("duplicate handle {0:?}")]
    DuplicateHandle(String),
    #[error("active non-null handle {0:?} requires at least one principal")]
    ActiveWithoutPrincipal(String),
    #[error("invalid handle {0:?}")]
    InvalidHandle(String),
    #[error("provider host must be a DNS name without scheme or path")]
    InvalidHost,
    #[error("provider paths must be absolute, query-free paths with safe templates")]
    InvalidPath,
    #[error("provider paths and methods do not match enabled operations for handle {0:?}")]
    OperationPathMismatch(String),
    #[error("budget requires a plan-only VPS policy with region and size allowlists")]
    NonZeroBudget,
}

impl Policy {
    pub fn from_path(path: &Path) -> Result<Self, PolicyError> {
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".policy.pi"))
        {
            return Err(PolicyError::Extension);
        }
        Self::parse(&std::fs::read_to_string(path)?)
    }

    pub fn parse(source: &str) -> Result<Self, PolicyError> {
        if source.trim_start().lines().next() != Some(POLICY_MAGIC) {
            return Err(PolicyError::Magic);
        }
        let policy: Self = toml::from_str(source)?;
        policy.validate()?;
        Ok(policy)
    }

    pub fn validate(&self) -> Result<(), PolicyError> {
        if self.schema != POLICY_SCHEMA {
            return Err(PolicyError::Schema(self.schema.clone()));
        }
        let mut handles = HashSet::new();
        for item in &self.handles {
            if item.handle.is_empty()
                || !item
                    .handle
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
            {
                return Err(PolicyError::InvalidHandle(item.handle.clone()));
            }
            if !handles.insert(&item.handle) {
                return Err(PolicyError::DuplicateHandle(item.handle.clone()));
            }
            if item.state != CapabilityState::Null
                && !item.operations.is_empty()
                && item.principals.is_empty()
            {
                return Err(PolicyError::ActiveWithoutPrincipal(item.handle.clone()));
            }
            if item.provider.host.is_empty()
                || item.provider.host.contains(['/', ':'])
                || item.provider.host.starts_with('.')
            {
                return Err(PolicyError::InvalidHost);
            }
            if item
                .provider
                .paths
                .iter()
                .any(|path| !valid_policy_path(path))
            {
                return Err(PolicyError::InvalidPath);
            }
            let provider_operations: HashSet<_> = item
                .operations
                .iter()
                .filter_map(|operation| operation.provider_path().map(|path| (*operation, path)))
                .collect();
            if (!provider_operations.is_empty()
                && !item.provider.methods.contains(&HttpMethod::Get))
                || provider_operations
                    .iter()
                    .any(|(_, required)| !item.provider.paths.iter().any(|path| path == required))
                || item.provider.paths.iter().any(|path| {
                    !provider_operations
                        .iter()
                        .any(|(_, required)| path == required)
                })
            {
                return Err(PolicyError::OperationPathMismatch(item.handle.clone()));
            }
            let budgeted = item.budget.max_spend_usd != 0;
            if budgeted
                && (item.operations.is_empty()
                    || item
                        .operations
                        .iter()
                        .any(|operation| !operation.allows_budget())
                    || item.budget.allowed_regions.is_empty()
                    || item.budget.allowed_sizes.is_empty())
            {
                return Err(PolicyError::NonZeroBudget);
            }
            if !budgeted
                && (!item.budget.allowed_regions.is_empty()
                    || !item.budget.allowed_sizes.is_empty())
            {
                return Err(PolicyError::NonZeroBudget);
            }
            let cloudflare = item
                .operations
                .iter()
                .any(|operation| operation.name().starts_with("cloudflare."));
            let hetzner = item
                .operations
                .iter()
                .any(|operation| operation.name().starts_with("hetzner."));
            if (cloudflare && item.provider.host != "api.cloudflare.com")
                || (hetzner && item.provider.host != "api.hetzner.cloud")
                || (cloudflare && hetzner)
            {
                return Err(PolicyError::OperationPathMismatch(item.handle.clone()));
            }
        }
        Ok(())
    }

    pub fn handle(&self, name: &str) -> Option<&HandlePolicy> {
        self.handles.iter().find(|item| item.handle == name)
    }
}

pub fn provider_path_allowed(policy_path: &str, request_path: &str) -> bool {
    if !valid_policy_path(policy_path) || request_path.contains(['?', '#']) {
        return false;
    }
    let policy_segments: Vec<_> = policy_path.split('/').collect();
    let request_segments: Vec<_> = request_path.split('/').collect();
    policy_segments.len() == request_segments.len()
        && policy_segments
            .iter()
            .zip(request_segments)
            .all(|(policy, request)| {
                if *policy == "{zone_id}" {
                    valid_zone_id(request)
                } else {
                    *policy == request
                }
            })
}

pub fn valid_zone_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn valid_policy_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.contains(['?', '#'])
        && path.split('/').all(|segment| {
            !matches!(segment, "." | "..")
                && (!segment.contains(['{', '}']) || segment == "{zone_id}")
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"
# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "cf-main"
state = "outer"
principals = ["gaia"]
operations = ["cloudflare.token.verify"]
[handles.provider]
host = "api.cloudflare.com"
methods = ["GET"]
paths = ["/client/v4/user/tokens/verify"]
[handles.approvals]
required = false
[handles.budget]
max_spend_usd = 0
"#;

    #[test]
    fn strict_policy_and_states() {
        let policy = Policy::parse(BASE).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(policy.handles[0].state, CapabilityState::Outer);
        for state in ["null", "outer", "inner"] {
            let source = BASE.replace("state = \"outer\"", &format!("state = \"{state}\""));
            let result = Policy::parse(&source);
            assert!(result.is_ok());
        }
        assert!(Policy::parse(&format!("{BASE}\nunknown = true")).is_err());
        assert!(Policy::parse(&BASE.replace(POLICY_SCHEMA, "bad")).is_err());
    }

    #[test]
    fn duplicates_and_active_without_principal_fail() {
        let duplicate = format!(
            "{BASE}\n[[handles]]{}",
            BASE.split("[[handles]]").nth(1).unwrap_or("")
        );
        assert!(matches!(
            Policy::parse(&duplicate),
            Err(PolicyError::DuplicateHandle(_))
        ));
        let empty = BASE.replace("principals = [\"gaia\"]", "principals = []");
        assert!(matches!(
            Policy::parse(&empty),
            Err(PolicyError::ActiveWithoutPrincipal(_))
        ));
        let inner = empty.replace("state = \"outer\"", "state = \"inner\"");
        assert!(matches!(
            Policy::parse(&inner),
            Err(PolicyError::ActiveWithoutPrincipal(_))
        ));
        let null = empty.replace("state = \"outer\"", "state = \"null\"");
        assert!(Policy::parse(&null).is_ok());
    }

    #[test]
    fn operations_require_exact_cloudflare_paths() {
        let missing = BASE.replace("paths = [\"/client/v4/user/tokens/verify\"]", "paths = []");
        assert!(matches!(
            Policy::parse(&missing),
            Err(PolicyError::OperationPathMismatch(_))
        ));
        let wrong = BASE.replace(
            "/client/v4/user/tokens/verify",
            "/client/v4/zones/{zone_id}/dns_records",
        );
        assert!(matches!(
            Policy::parse(&wrong),
            Err(PolicyError::OperationPathMismatch(_))
        ));
    }

    #[test]
    fn budgeted_hetzner_plan_requires_allowlists() {
        let source = r#"
# gaia-capability-policy/v1
schema = "gaia.capability-policy/v1"
[[handles]]
handle = "hetzner-canary"
state = "inner"
principals = ["gaia"]
operations = ["hetzner.servers.read", "hetzner.server.plan"]
[handles.provider]
host = "api.hetzner.cloud"
methods = ["GET"]
paths = ["/v1/servers"]
[handles.approvals]
required = false
[handles.budget]
max_spend_usd = 20
allowed_regions = ["fsn1"]
allowed_sizes = ["cx23"]
"#;
        assert!(Policy::parse(source).is_ok());
        assert!(matches!(
            Policy::parse(&source.replace("allowed_sizes = [\"cx23\"]", "allowed_sizes = []")),
            Err(PolicyError::NonZeroBudget)
        ));
        assert!(matches!(
            Policy::parse(&source.replace("api.hetzner.cloud", "api.cloudflare.com")),
            Err(PolicyError::OperationPathMismatch(_))
        ));
    }

    #[test]
    fn templates_match_one_safe_zone_segment() {
        assert!(provider_path_allowed(
            DNS_READ_PATH_TEMPLATE,
            "/client/v4/zones/abc_123-def/dns_records"
        ));
        for path in [
            "/client/v4/zones//dns_records",
            "/client/v4/zones/a/b/dns_records",
            "/client/v4/zones/../dns_records",
            "/client/v4/zones/a?x=1/dns_records",
            "/client/v4/zones/a/dns_records#fragment",
        ] {
            assert!(!provider_path_allowed(DNS_READ_PATH_TEMPLATE, path));
        }
    }

    #[test]
    fn rejects_queries_fragments_and_unsafe_templates() {
        for path in [
            "/client/v4/zones?active=true",
            "/client/v4/zones#fragment",
            "/client/v4/zones/{zone_id}suffix/dns_records",
            "/client/v4/zones/{anything}/dns_records",
        ] {
            let source = BASE.replace(TOKEN_VERIFY_PATH, path);
            assert!(matches!(
                Policy::parse(&source),
                Err(PolicyError::InvalidPath | PolicyError::OperationPathMismatch(_))
            ));
        }
    }

    #[test]
    fn requires_policy_pi_extension() {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = directory.path().join("policy.toml");
        std::fs::write(&path, BASE).unwrap_or_else(|error| panic!("{error}"));
        assert!(matches!(
            Policy::from_path(&path),
            Err(PolicyError::Extension)
        ));
    }

    #[test]
    fn magic_header_and_state_transition_rules_are_enforced() {
        assert!(matches!(
            Policy::parse(BASE.trim_start_matches("\n# gaia-capability-policy/v1")),
            Err(PolicyError::Magic)
        ));
        let imported = TransitionEvidence {
            custody_imported: true,
            ..TransitionEvidence::default()
        };
        assert!(transition_allowed(
            CapabilityState::Null,
            CapabilityState::Inner,
            imported
        ));
        assert!(!transition_allowed(
            CapabilityState::Null,
            CapabilityState::Outer,
            imported
        ));
        assert!(!transition_allowed(
            CapabilityState::Inner,
            CapabilityState::Outer,
            TransitionEvidence::default()
        ));
        assert!(transition_allowed(
            CapabilityState::Inner,
            CapabilityState::Null,
            TransitionEvidence::default()
        ));
    }
}
