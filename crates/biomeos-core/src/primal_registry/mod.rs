// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Primal binary registry and deployment system
//!
//! `BiomeOS` as a bootable platform needs to:
//! 1. Discover available primal binaries (local USB, remote GitHub)
//! 2. Manage primal versions
//! 3. Deploy primals to target nodes
//! 4. Update primals from registries
//!
//! This is the foundation for `BiomeOS` as a "PopOS/Windows bootloader" for primals.

pub mod remote;

use anyhow::Result;
use biomeos_types::CapabilityTaxonomy; // Phase 1 enum (not PrimalCapability struct!)
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Primal binary metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimalBinary {
    /// Primal name (e.g., "beardog", "songbird")
    pub name: String,
    /// Version (e.g., "1.0.0", "2.1.3")
    pub version: String,
    /// Binary path (local or remote)
    pub path: BinaryLocation,
    /// SHA256 checksum for verification
    pub checksum: Option<String>,
    /// Metadata
    pub metadata: PrimalMetadata,
}

/// Binary location
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum BinaryLocation {
    /// Local file path (e.g., USB drive)
    Local(PathBuf),
    /// GitHub release
    GitHub {
        /// GitHub organization or user
        org: String,
        /// Repository name
        repo: String,
        /// Release tag (e.g., "v1.0.0")
        tag: String,
        /// Release asset filename
        asset: String,
    },
    /// Custom URL
    Remote(String),
}

/// Primal metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimalMetadata {
    /// Description
    pub description: String,
    /// Required capabilities
    pub capabilities: Vec<String>,
    /// Default ports
    pub default_ports: HashMap<String, u16>,
    /// Configuration hints
    pub config_hints: HashMap<String, String>,
}

/// Primal registry - manages available binaries
pub struct PrimalRegistry {
    /// Local binary directory (e.g., ../phase1bins/)
    local_dir: PathBuf,
    /// Available binaries
    binaries: HashMap<String, Vec<PrimalBinary>>,
}

impl PrimalRegistry {
    /// Create a new registry
    pub fn new(local_dir: impl Into<PathBuf>) -> Self {
        Self {
            local_dir: local_dir.into(),
            binaries: HashMap::new(),
        }
    }

    /// Scan local directory for primal binaries
    pub async fn scan_local(&mut self) -> Result<()> {
        if !self.local_dir.exists() {
            tracing::warn!(
                "Local binary directory does not exist: {:?}",
                self.local_dir
            );
            return Ok(());
        }

        // Scan for binaries
        let entries = std::fs::read_dir(&self.local_dir)?;

        for entry in entries {
            let entry = entry?;
            let path = entry.path();

            // Check if it's an executable
            if path.is_file()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
            {
                // Try to detect primal type from name
                let primal_name = Self::detect_primal_name(name);
                let version = self
                    .detect_version(&path)
                    .await
                    .unwrap_or_else(|| "unknown".to_string());

                let binary = PrimalBinary {
                    name: primal_name.clone(),
                    version,
                    path: BinaryLocation::Local(path.clone()),
                    checksum: self.compute_checksum(&path).await.ok(),
                    metadata: Self::default_metadata(&primal_name),
                };

                self.binaries.entry(primal_name).or_default().push(binary);
            }
        }

        tracing::info!(
            "Scanned local directory, found {} primal types",
            self.binaries.len()
        );
        Ok(())
    }

    /// Fetch available binaries from GitHub releases
    pub async fn fetch_from_github(&mut self, org: &str, repos: &[&str]) -> Result<()> {
        tracing::info!("Fetching primal binaries from GitHub: {}", org);

        for repo in repos {
            let release = match remote::github_latest_release(org, repo).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!(
                        "Skipping {}/{}: could not load latest release: {}",
                        org,
                        repo,
                        e
                    );
                    continue;
                }
            };

            let tag = release.tag_name.clone();
            for asset in &release.assets {
                if remote::is_skippable_non_binary_asset(&asset.name) {
                    continue;
                }
                if !remote::asset_matches_platform(&asset.name) {
                    tracing::debug!(
                        "Skipping asset (platform mismatch): {} in {}/{}",
                        asset.name,
                        org,
                        repo
                    );
                    continue;
                }

                let primal_name = Self::detect_primal_name(&asset.name);
                let version = tag.trim_start_matches('v').to_string();
                let binary = PrimalBinary {
                    name: primal_name.clone(),
                    version,
                    path: BinaryLocation::GitHub {
                        org: org.to_string(),
                        repo: (*repo).to_string(),
                        tag: tag.clone(),
                        asset: asset.name.clone(),
                    },
                    checksum: None,
                    metadata: Self::default_metadata(&primal_name),
                };

                tracing::info!(
                    "Registered primal candidate {} v{} from {}/{} (asset {})",
                    binary.name,
                    binary.version,
                    org,
                    repo,
                    asset.name
                );
                self.binaries.entry(primal_name).or_default().push(binary);
            }
        }

        Ok(())
    }

    /// Get all available versions of a primal
    #[must_use]
    pub fn get_primal_versions(&self, name: &str) -> Vec<&PrimalBinary> {
        self.binaries
            .get(name)
            .map(|v| v.iter().collect())
            .unwrap_or_default()
    }

    /// Get latest version of a primal
    #[must_use]
    pub fn get_latest(&self, name: &str) -> Option<&PrimalBinary> {
        self.binaries.get(name).and_then(|versions| {
            versions.iter().max_by(|a, b| {
                // Lexicographic comparison: sufficient for CalVer/SemVer with
                // consistent zero-padding. Avoids a `semver` crate dependency.
                a.version.cmp(&b.version)
            })
        })
    }

    /// Get all available primals
    #[must_use]
    pub fn list_primals(&self) -> Vec<String> {
        self.binaries.keys().cloned().collect()
    }

    /// Find primals by capability (capability-based discovery!)
    ///
    /// **Deep Debt Principle**: No hardcoded primal names!
    /// Discovers primals based on what they can do, not what they're called.
    pub fn find_by_capability(&self, capability: &CapabilityTaxonomy) -> Vec<&PrimalBinary> {
        let capability_str = capability.to_string();
        let mut results = Vec::new();

        for binaries in self.binaries.values() {
            for binary in binaries {
                // Check if this primal provides the requested capability
                if binary
                    .metadata
                    .capabilities
                    .iter()
                    .any(|c| c == &capability_str || Self::capability_matches(c, &capability_str))
                {
                    results.push(binary);
                }
            }
        }

        tracing::debug!(
            "Found {} primals providing capability: {:?}",
            results.len(),
            capability
        );

        results
    }

    /// Find primals by multiple capabilities (all must match)
    ///
    /// Useful for finding primals that provide multiple capabilities, e.g.,
    /// "I need both encryption AND federation"
    pub fn find_by_capabilities(&self, capabilities: &[CapabilityTaxonomy]) -> Vec<&PrimalBinary> {
        let mut results = Vec::new();

        for binaries in self.binaries.values() {
            for binary in binaries {
                // Check if this primal provides ALL requested capabilities
                let provides_all = capabilities.iter().all(|cap| {
                    let cap_str = cap.to_string();
                    binary
                        .metadata
                        .capabilities
                        .iter()
                        .any(|c| c == &cap_str || Self::capability_matches(c, &cap_str))
                });

                if provides_all {
                    results.push(binary);
                }
            }
        }

        tracing::debug!(
            "Found {} primals providing all capabilities: {:?}",
            results.len(),
            capabilities
        );

        results
    }

    /// Get the best primal for a capability (latest version)
    ///
    /// Returns the primal with the highest version number that provides
    /// the requested capability.
    #[must_use]
    pub fn get_best_for_capability(
        &self,
        capability: &CapabilityTaxonomy,
    ) -> Option<&PrimalBinary> {
        let mut candidates = self.find_by_capability(capability);

        // Sort by version (descending)
        candidates.sort_by(|a, b| b.version.cmp(&a.version));

        candidates.first().copied()
    }

    /// Helper: Check if a capability string matches (fuzzy match)
    ///
    /// Handles legacy string capabilities that might not exactly match
    /// the `CapabilityTaxonomy` enum strings.
    fn capability_matches(legacy_cap: &str, new_cap: &str) -> bool {
        let legacy_lower = legacy_cap.to_lowercase();
        let new_lower = new_cap.to_lowercase();

        // Exact match
        if legacy_lower == new_lower {
            return true;
        }

        // Fuzzy matches for common synonyms
        match new_cap {
            "encryption" => legacy_lower.contains("crypto") || legacy_lower.contains("security"),
            "discovery" => legacy_lower.contains("mesh") || legacy_lower.contains("federation"),
            "compute" => legacy_lower.contains("orchestration"),
            "storage" => legacy_lower.contains("data"),
            "ai" => legacy_lower.contains("ml") || legacy_lower.contains("intelligence"),
            _ => false,
        }
    }

    /// Deploy a primal binary to a target
    pub async fn deploy_to_target(
        &self,
        primal_name: &str,
        version: Option<&str>,
        target: &str,
    ) -> Result<PathBuf> {
        let binary = if let Some(v) = version {
            self.binaries
                .get(primal_name)
                .and_then(|versions| versions.iter().find(|b| b.version == v))
                .ok_or_else(|| anyhow::anyhow!("Primal {primal_name} version {v} not found"))?
        } else {
            self.get_latest(primal_name)
                .ok_or_else(|| anyhow::anyhow!("Primal {primal_name} not found"))?
        };

        tracing::info!(
            "Deploying {} v{} to {}",
            primal_name,
            binary.version,
            target
        );

        match &binary.path {
            BinaryLocation::Local(path) => {
                // Copy local binary to target
                tracing::info!("Copying from local: {:?}", path);
                Ok(path.clone())
            }
            BinaryLocation::GitHub {
                org,
                repo,
                tag,
                asset,
            } => {
                tracing::info!(
                    "Downloading from GitHub: {}/{} @ {} ({})",
                    org,
                    repo,
                    tag,
                    asset
                );
                let release = remote::github_release_for_tag(org, repo, tag).await?;
                let gh_asset = release
                    .assets
                    .iter()
                    .find(|a| a.name == *asset)
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Asset {asset:?} not found in release {tag} for {org}/{repo}"
                        )
                    })?;
                let dest = remote::cached_download_path(
                    &gh_asset.browser_download_url,
                    org,
                    repo,
                    tag,
                    asset,
                )?;
                remote::download_url_to_path_with_verify(
                    &gh_asset.browser_download_url,
                    &dest,
                    binary.checksum.as_deref(),
                )
                .await?;
                tracing::info!("Cached GitHub asset at {:?}", dest);
                Ok(dest)
            }
            BinaryLocation::Remote(url) => {
                tracing::info!("Downloading from URL: {}", url);
                let dest = remote::cached_download_path(url, "", "", "", url)?;
                remote::download_url_to_path_with_verify(url, &dest, binary.checksum.as_deref())
                    .await?;
                tracing::info!("Cached remote asset at {:?}", dest);
                Ok(dest)
            }
        }
    }

    /// Detect primal name from filename
    /// TRUE PRIMAL: No hardcoded list - accept any binary
    fn detect_primal_name(filename: &str) -> String {
        // Remove common suffixes
        let name = filename
            .trim_end_matches(".exe")
            .trim_end_matches("-linux")
            .trim_end_matches("-macos")
            .trim_end_matches("-windows")
            .trim_start_matches("biomeos-")
            .trim_end_matches("-bin")
            .trim_end_matches("-server")
            .trim_end_matches("-cli");

        // TRUE PRIMAL: No hardcoded list of known primals
        // Accept any binary and query it for capabilities at runtime
        name.to_string()
    }

    /// Detect version from binary (`--version`), with a 5 second timeout.
    async fn detect_version(&self, path: &Path) -> Option<String> {
        let mut cmd = tokio::process::Command::new(path);
        cmd.arg("--version");
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());

        let run = cmd.output();
        let out = tokio::time::timeout(
            biomeos_types::constants::timeouts::HEALTH_SWEEP_PRIMAL_TIMEOUT,
            run,
        )
        .await;
        let output = match out {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => {
                tracing::debug!("detect_version: failed to run {:?}: {}", path, e);
                return None;
            }
            Err(_) => {
                tracing::debug!("detect_version: timed out for {:?}", path);
                return None;
            }
        };

        if !output.status.success() {
            return None;
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let combined = if stdout.trim().is_empty() {
            stderr.as_ref()
        } else {
            stdout.as_ref()
        };
        remote::extract_version_from_output(combined)
    }

    /// Compute SHA256 checksum
    async fn compute_checksum(&self, path: &Path) -> Result<String> {
        remote::compute_checksum_file(path).await
    }

    /// Get default metadata for a primal
    /// TRUE PRIMAL: No hardcoded metadata - primals announce their own capabilities
    fn default_metadata(name: &str) -> PrimalMetadata {
        // Return minimal metadata - primal should announce its own capabilities
        // This is only used as a fallback for legacy primals that don't support
        // capability announcement
        PrimalMetadata {
            description: format!("{name} primal (query for capabilities)"),
            capabilities: vec![], // Will be discovered at runtime via JSON-RPC
            default_ports: HashMap::new(), // Will be discovered or configured
            config_hints: HashMap::new(),
        }
    }
}

#[cfg(test)]
mod tests;
