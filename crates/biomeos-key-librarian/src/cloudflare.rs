use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct DnsRecord {
    pub record_type: String,
    pub name: String,
    pub content: String,
    pub ttl: u32,
    pub proxied: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PlanAction {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlanChange {
    pub action: PlanAction,
    pub before: Option<DnsRecord>,
    pub after: Option<DnsRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DnsPlan {
    pub changes: Vec<PlanChange>,
    pub spend_usd: u64,
}

pub fn plan_dns(current: &[DnsRecord], desired: &[DnsRecord]) -> DnsPlan {
    let key = |record: &DnsRecord| (record.record_type.clone(), record.name.clone());
    let current_by_key: BTreeMap<_, _> = current
        .iter()
        .cloned()
        .map(|record| (key(&record), record))
        .collect();
    let desired_by_key: BTreeMap<_, _> = desired
        .iter()
        .cloned()
        .map(|record| (key(&record), record))
        .collect();
    let mut keys: Vec<_> = current_by_key
        .keys()
        .chain(desired_by_key.keys())
        .cloned()
        .collect();
    keys.sort();
    keys.dedup();
    let mut changes = Vec::new();
    for item_key in keys {
        match (current_by_key.get(&item_key), desired_by_key.get(&item_key)) {
            (None, Some(after)) => changes.push(PlanChange {
                action: PlanAction::Create,
                before: None,
                after: Some(after.clone()),
            }),
            (Some(before), None) => changes.push(PlanChange {
                action: PlanAction::Delete,
                before: Some(before.clone()),
                after: None,
            }),
            (Some(before), Some(after)) if before != after => changes.push(PlanChange {
                action: PlanAction::Update,
                before: Some(before.clone()),
                after: Some(after.clone()),
            }),
            _ => {}
        }
    }
    DnsPlan {
        changes,
        spend_usd: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, content: &str) -> DnsRecord {
        DnsRecord {
            record_type: "A".to_owned(),
            name: name.to_owned(),
            content: content.to_owned(),
            ttl: 300,
            proxied: false,
        }
    }

    #[test]
    fn plan_is_deterministic_and_zero_spend() {
        let current = vec![
            record("b.example", "1.1.1.1"),
            record("a.example", "1.1.1.1"),
        ];
        let desired = vec![
            record("a.example", "2.2.2.2"),
            record("c.example", "3.3.3.3"),
        ];
        let first = plan_dns(&current, &desired);
        let second = plan_dns(&current, &desired);
        assert_eq!(first, second);
        assert_eq!(first.spend_usd, 0);
        assert_eq!(first.changes.len(), 3);
    }
}
