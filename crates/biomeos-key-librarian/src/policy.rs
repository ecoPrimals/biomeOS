use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const POLICY_SCHEMA: &str = "gaia.capability-policy/v1";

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
}

impl Operation {
    pub const fn name(self) -> &'static str {
        match self {
            Self::CloudflareTokenVerify => "cloudflare.token.verify",
            Self::CloudflareZonesRead => "cloudflare.zones.read",
            Self::CloudflareDnsRead => "cloudflare.dns.read",
            Self::CloudflareDnsPlan => "cloudflare.dns.plan",
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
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
}

#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("policy path must end in .policy.pi")]
    Extension,
    #[error("could not read policy: {0}")]
    Read(#[from] std::io::Error),
    #[error("invalid policy TOML: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("unsupported schema {0:?}")]
    Schema(String),
    #[error("duplicate handle {0:?}")]
    DuplicateHandle(String),
    #[error("outer handle {0:?} requires at least one principal")]
    OuterWithoutPrincipal(String),
    #[error("invalid handle {0:?}")]
    InvalidHandle(String),
    #[error("provider host must be a DNS name without scheme or path")]
    InvalidHost,
    #[error("provider paths must begin with / and may not contain traversal")]
    InvalidPath,
    #[error("only zero-spend policies are supported")]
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
            if item.state == CapabilityState::Outer && item.principals.is_empty() {
                return Err(PolicyError::OuterWithoutPrincipal(item.handle.clone()));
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
                .any(|path| !path.starts_with('/') || path.contains(".."))
            {
                return Err(PolicyError::InvalidPath);
            }
            if item.budget.max_spend_usd != 0 {
                return Err(PolicyError::NonZeroBudget);
            }
        }
        Ok(())
    }

    pub fn handle(&self, name: &str) -> Option<&HandlePolicy> {
        self.handles.iter().find(|item| item.handle == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"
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
    fn duplicates_and_outer_without_principal_fail() {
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
            Err(PolicyError::OuterWithoutPrincipal(_))
        ));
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
}
