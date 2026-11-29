// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! `lithoSpore` (hypogeal cotyledon) & `ecoBin` doctor commands.
//!
//! Per the wateringHole standards:
//! - `gaia-ide doctor` inspects embedded vendor + embedded HUD + mesh + local services.
//! - `gaia-ide spore` / `validate` / `verify` (or `argv[0]` symlink dispatch)
//!   verifies every entry in `BLAKE3SUMS` in pure Rust and appends a hashed
//!   provenance record to `liveSpore.json`.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::discovery;
use crate::hud;
use crate::vendor;

/// Which spore verb was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SporeMode {
    /// Verify `BLAKE3SUMS` and record provenance in `liveSpore.json`.
    Validate,
    /// Verify `BLAKE3SUMS` only (read-only check).
    Verify,
    /// Print spore identity, manifest summary, and verification state.
    Status,
}

/// Summary returned by a BLAKE3 check over `BLAKE3SUMS`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// Root folder of the spore.
    pub root: PathBuf,
    /// Number of files whose BLAKE3 digest matched.
    pub verified: usize,
    /// Number of files missing or mismatched.
    pub failed: usize,
    /// Human-readable error lines for any failures.
    pub errors: Vec<String>,
    /// Number of gates declared in `ecosystem_manifest.toml`, if present.
    pub mesh_gates: usize,
}

/// Locate the spore root (containing `.biomeos-spore` or `BLAKE3SUMS`).
pub fn find_spore_root() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("GAIA_SPORE_ROOT") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for cand in cwd.ancestors().take(4) {
            if cand.join(".biomeos-spore").exists() || cand.join("BLAKE3SUMS").is_file() {
                return Some(cand.to_path_buf());
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for cand in exe.ancestors().skip(1).take(4) {
            if cand.join(".biomeos-spore").exists() || cand.join("BLAKE3SUMS").is_file() {
                return Some(cand.to_path_buf());
            }
        }
    }
    None
}

/// Compute the pure-Rust BLAKE3 hex digest of one file.
pub fn hash_file(path: &Path) -> Result<String, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// Verify every `<hex>  <path>` line in `<root>/BLAKE3SUMS`.
pub fn check_spore(root: &Path) -> Result<CheckReport, String> {
    let sums_path = root.join("BLAKE3SUMS");
    let raw = std::fs::read_to_string(&sums_path)
        .map_err(|e| format!("cannot read {}: {e}", sums_path.display()))?;

    let mut verified = 0usize;
    let mut failed = 0usize;
    let mut errors = Vec::new();

    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((expected, rel)) = trimmed.split_once(char::is_whitespace) else {
            failed += 1;
            errors.push(format!("line {}: malformed BLAKE3SUMS entry", idx + 1));
            continue;
        };
        let rel = rel.trim();
        if rel.contains("..") || Path::new(rel).is_absolute() {
            failed += 1;
            errors.push(format!("line {}: unsafe path {rel:?}", idx + 1));
            continue;
        }
        let target = root.join(rel);
        match hash_file(&target) {
            Ok(actual) if actual.eq_ignore_ascii_case(expected) => verified += 1,
            Ok(actual) => {
                failed += 1;
                errors.push(format!(
                    "MISMATCH {rel}: expected {expected}, got {actual}"
                ));
            }
            Err(why) => {
                failed += 1;
                errors.push(format!("MISSING  {rel}: {why}"));
            }
        }
    }

    let mesh_gates = std::fs::read_to_string(root.join("ecosystem_manifest.toml"))
        .ok()
        .and_then(|s| s.parse::<toml::Table>().ok())
        .and_then(|t| t.get("gates").and_then(toml::Value::as_table).map(toml::Table::len))
        .unwrap_or(0);

    Ok(CheckReport {
        root: root.to_path_buf(),
        verified,
        failed,
        errors,
        mesh_gates,
    })
}

/// Append a provenance entry to `<root>/liveSpore.json` (BLAKE3-hashed host).
pub fn append_provenance(root: &Path, report: &CheckReport) -> Result<PathBuf, String> {
    let journal_path = root.join("liveSpore.json");
    let mut root_val: serde_json::Value = std::fs::read_to_string(&journal_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| {
            serde_json::json!({
                "spore_class": "lithoSpore",
                "subclass": "hypogeal-cotyledon",
                "binary": "gaia-ide",
                "entries": []
            })
        });

    let host_raw = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .or_else(|_| std::fs::read_to_string("/etc/hostname").map(|s| s.trim().to_string()))
        .unwrap_or_else(|_| "unknown-host".to_string());
    let host_hash = blake3::hash(host_raw.as_bytes()).to_hex().to_string();

    let entry = serde_json::json!({
        "ts": chrono::Utc::now().to_rfc3339(),
        "host_blake3": &host_hash[..16],
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "version": env!("CARGO_PKG_VERSION"),
        "embed_vendor": vendor::embedded(),
        "embed_hud": hud::embedded(),
        "hud_assets": hud::embedded_count(),
        "mesh_gates": report.mesh_gates,
        "verified": report.verified,
        "failed": report.failed,
        "status": if report.failed == 0 { "PASS" } else { "FAIL" },
    });

    if let Some(arr) = root_val.get_mut("entries").and_then(serde_json::Value::as_array_mut) {
        arr.push(entry);
    } else {
        root_val["entries"] = serde_json::json!([entry]);
    }

    let formatted = serde_json::to_string_pretty(&root_val).map_err(|e| e.to_string())?;
    std::fs::write(&journal_path, format!("{formatted}\n"))
        .map_err(|e| format!("{}: {e}", journal_path.display()))?;
    Ok(journal_path)
}

/// Run `spore`, `validate`, or `verify`. Returns exit code (0 on pass, 1 on fail).
pub fn run_spore(mode: SporeMode) -> i32 {
    let Some(root) = find_spore_root() else {
        eprintln!(
            "gaia-ide: no lithoSpore root found (expected .biomeos-spore or BLAKE3SUMS beside the binary or cwd)"
        );
        return 1;
    };

    match check_spore(&root) {
        Ok(report) => {
            println!("lithoSpore root : {}", report.root.display());
            println!(
                "ecobin          : gaia-ide {} ({}/{})",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            println!(
                "embedded        : vendor={} · hud={} ({} assets)",
                vendor::embedded(),
                hud::embedded(),
                hud::embedded_count()
            );
            println!("mesh gates      : {}", report.mesh_gates);
            println!(
                "blake3 check    : {} verified, {} failed",
                report.verified, report.failed
            );
            for err in &report.errors {
                eprintln!("  ! {err}");
            }
            if mode == SporeMode::Validate {
                match append_provenance(&root, &report) {
                    Ok(p) => println!("provenance      : appended -> {}", p.display()),
                    Err(e) => eprintln!("provenance warn : {e}"),
                }
            }
            i32::from(report.failed != 0)
        }
        Err(why) => {
            eprintln!("lithoSpore error: {why}");
            1
        }
    }
}

/// Run `gaia-ide doctor` — UniBin/ecoBin health self-check.
pub async fn run_doctor() -> i32 {
    let config = Config::from_env();
    let services = discovery::discover_services(&config).await;
    let hud_repo = hud::discover_repo();
    let spore_root = find_spore_root();

    let report = serde_json::json!({
        "primal": "gaia-ide",
        "standard": "ecoBin v3.0 + lithoSpore",
        "version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "embed_vendor": vendor::embedded(),
        "monaco_ready": vendor::has(&config.vendor_dir, "monaco/vs/loader.js"),
        "xterm_ready": vendor::has(&config.vendor_dir, "xterm/xterm.js"),
        "embed_hud": hud::embedded(),
        "hud_assets": hud::embedded_count(),
        "hud_repo": hud_repo,
        "spore_root": spore_root,
        "ollama": services.ollama_url,
        "forge": services.forge_url,
        "primals_detected": services.primals,
        "status": "ok",
    });
    if let Ok(pretty) = serde_json::to_string_pretty(&report) {
        println!("{pretty}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_blake3_manifest_and_journals_provenance() {
        let dir = std::env::temp_dir().join(format!(
            "gaia-spore-test-{}-{:x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let sample = dir.join("hello.txt");
        std::fs::write(&sample, b"tuebor-peptidoglycan").unwrap();
        let digest = hash_file(&sample).unwrap();
        std::fs::write(dir.join("BLAKE3SUMS"), format!("{digest}  hello.txt\n")).unwrap();

        let report = check_spore(&dir).unwrap();
        assert_eq!(report.verified, 1);
        assert_eq!(report.failed, 0);

        let journal = append_provenance(&dir, &report).unwrap();
        let text = std::fs::read_to_string(&journal).unwrap();
        assert!(text.contains("\"status\": \"PASS\""));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
