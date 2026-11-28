use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Allow,
    Refuse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditEntry {
    pub sequence: u64,
    pub requester: String,
    pub handle_hash: String,
    pub operation: String,
    pub decision: Decision,
    pub provider_status: Option<u16>,
    pub previous_hash: String,
    pub current_hash: String,
}

#[derive(Serialize)]
struct HashMaterial<'a> {
    sequence: u64,
    requester: &'a str,
    handle_hash: &'a str,
    operation: &'a str,
    decision: &'a Decision,
    provider_status: Option<u16>,
    previous_hash: &'a str,
}

#[derive(Debug, Error)]
pub enum AuditError {
    #[error("audit I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("audit serialization failed: {0}")]
    Json(#[from] serde_json::Error),
    #[error("audit lock poisoned")]
    Lock,
    #[error("audit chain broken at line {line}")]
    BrokenChain { line: usize },
}

#[derive(Debug)]
struct LedgerState {
    sequence: u64,
    current_hash: String,
}

pub struct AuditLedger {
    path: PathBuf,
    state: Mutex<LedgerState>,
}

impl AuditLedger {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, AuditError> {
        let path = path.into();
        let entries = verify_file(&path)?;
        let state = entries.last().map_or_else(
            || LedgerState {
                sequence: 0,
                current_hash: genesis_hash(),
            },
            |entry| LedgerState {
                sequence: entry.sequence,
                current_hash: entry.current_hash.clone(),
            },
        );
        Ok(Self {
            path,
            state: Mutex::new(state),
        })
    }

    pub fn append(
        &self,
        requester: &str,
        handle: &str,
        operation: &str,
        decision: Decision,
        provider_status: Option<u16>,
    ) -> Result<AuditEntry, AuditError> {
        let mut state = self.state.lock().map_err(|_| AuditError::Lock)?;
        let sequence = state.sequence.saturating_add(1);
        let handle_hash = blake3::hash(handle.as_bytes()).to_hex().to_string();
        let material = HashMaterial {
            sequence,
            requester,
            handle_hash: &handle_hash,
            operation,
            decision: &decision,
            provider_status,
            previous_hash: &state.current_hash,
        };
        let current_hash = hash_material(&material)?;
        let entry = AuditEntry {
            sequence,
            requester: requester.to_owned(),
            handle_hash,
            operation: operation.to_owned(),
            decision,
            provider_status,
            previous_hash: state.current_hash.clone(),
            current_hash: current_hash.clone(),
        };
        let line = serde_json::to_vec(&entry)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(&line)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        state.sequence = sequence;
        state.current_hash = current_hash;
        Ok(entry)
    }
}

pub fn verify(path: &Path) -> Result<usize, AuditError> {
    verify_file(path).map(|entries| entries.len())
}

fn verify_file(path: &Path) -> Result<Vec<AuditEntry>, AuditError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut previous = genesis_hash();
    let mut expected_sequence = 1_u64;
    let mut entries = Vec::new();
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line_number = index + 1;
        let line = line?;
        let entry: AuditEntry = serde_json::from_str(&line)?;
        let material = HashMaterial {
            sequence: entry.sequence,
            requester: &entry.requester,
            handle_hash: &entry.handle_hash,
            operation: &entry.operation,
            decision: &entry.decision,
            provider_status: entry.provider_status,
            previous_hash: &entry.previous_hash,
        };
        let valid = entry.sequence == expected_sequence
            && entry.previous_hash == previous
            && entry.current_hash == hash_material(&material)?;
        if !valid {
            return Err(AuditError::BrokenChain { line: line_number });
        }
        expected_sequence = expected_sequence.saturating_add(1);
        previous.clone_from(&entry.current_hash);
        entries.push(entry);
    }
    Ok(entries)
}

fn hash_material(material: &HashMaterial<'_>) -> Result<String, serde_json::Error> {
    serde_json::to_vec(material).map(|bytes| blake3::hash(&bytes).to_hex().to_string())
}

fn genesis_hash() -> String {
    blake3::hash(b"biomeos-key-librarian-audit-v1")
        .to_hex()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_tampering_and_masks_handle() {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
        let path = directory.path().join("audit.jsonl");
        let ledger = AuditLedger::open(&path).unwrap_or_else(|error| panic!("{error}"));
        let result = ledger.append(
            "gaia",
            "sensitive-handle",
            "cloudflare.token.verify",
            Decision::Allow,
            Some(200),
        );
        assert!(result.is_ok());
        let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{error}"));
        assert!(!text.contains("sensitive-handle"));
        let tampered = text.replace("\"provider_status\":200", "\"provider_status\":201");
        std::fs::write(&path, tampered).unwrap_or_else(|error| panic!("{error}"));
        assert!(verify(&path).is_err());
    }
}
