// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! biomeOS operating mode detection.
//!
//! Determines Bootstrap (genesis, no ecosystem) vs Coordinated (participant, ecosystem exists).

use std::path::PathBuf;
use tokio::time::{Duration, timeout};
use tracing::{debug, info, warn};

use biomeos_core::{TransportEndpoint, connect_transport};

/// biomeOS Operating Mode
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BiomeOsMode {
    /// Bootstrap Mode: No ecosystem exists, biomeOS creates foundation
    Bootstrap,

    /// Coordinated Mode: Ecosystem exists, biomeOS participates as primal
    Coordinated,
}

impl BiomeOsMode {
    /// Detect which mode biomeOS should operate in
    ///
    /// Priority:
    /// 1. `BIOMEOS_MODE` environment variable (explicit override)
    /// 2. Auto-detect based on Tower Atomic presence
    ///
    /// Returns:
    /// - Bootstrap if Tower Atomic does not exist (or `BIOMEOS_MODE=bootstrap`)
    /// - Coordinated if Tower Atomic exists (or `BIOMEOS_MODE=coordinated`)
    pub async fn detect(family_id: &str) -> Self {
        Self::detect_with_mode(
            family_id,
            std::env::var(biomeos_types::env_config::vars::MODE)
                .ok()
                .as_deref(),
        )
        .await
    }

    /// Like [`Self::detect`], but supplies the `BIOMEOS_MODE` value directly (for tests and tooling).
    ///
    /// Pass `None` when the variable is unset (auto-detect only).
    pub async fn detect_with_mode(family_id: &str, mode_env: Option<&str>) -> Self {
        info!("🔍 Detecting biomeOS operating mode...");

        // Priority 1: Check for explicit mode override
        if let Some(mode_override) = mode_env {
            match mode_override.to_lowercase().as_str() {
                "coordinated" | "coord" | "join" => {
                    info!(
                        "✅ BIOMEOS_MODE={} - entering COORDINATED MODE (explicit)",
                        mode_override
                    );
                    return Self::Coordinated;
                }
                "bootstrap" | "boot" | "genesis" => {
                    info!(
                        "🌱 BIOMEOS_MODE={} - entering BOOTSTRAP MODE (explicit)",
                        mode_override
                    );
                    return Self::Bootstrap;
                }
                _ => {
                    warn!(
                        "⚠️  Unknown BIOMEOS_MODE '{}', falling back to auto-detect",
                        mode_override
                    );
                }
            }
        }

        // Priority 2: Auto-detect based on Tower Atomic presence
        if Self::tower_atomic_exists(family_id).await {
            info!("✅ Tower Atomic detected - entering COORDINATED MODE");
            Self::Coordinated
        } else {
            info!("🌱 No Tower Atomic found - entering BOOTSTRAP MODE");
            Self::Bootstrap
        }
    }

    /// Check if Tower Atomic exists and is reachable
    async fn tower_atomic_exists(family_id: &str) -> bool {
        use crate::nucleation::SocketNucleation;

        // Tower Atomic consists of security + network primals
        // If either is reachable, Tower Atomic exists
        // Uses SocketNucleation for deterministic paths
        // Bootstrap hints from canonical constants; production uses runtime discovery

        let security_provider = std::env::var(biomeos_types::env_config::vars::SECURITY_PROVIDER)
            .ok()
            .or_else(|| {
                biomeos_types::capability_taxonomy::CapabilityTaxonomy::resolve_to_primal(
                    "security",
                )
                .map(String::from)
            })
            .unwrap_or_else(|| {
                tracing::debug!("security provider: taxonomy miss, using name fallback");
                biomeos_types::primal_names::BEARDOG.to_string()
            });
        let network_provider = std::env::var(biomeos_types::env_config::vars::NETWORK_PROVIDER)
            .ok()
            .or_else(|| {
                biomeos_types::capability_taxonomy::CapabilityTaxonomy::resolve_to_primal(
                    "discovery",
                )
                .map(String::from)
            })
            .unwrap_or_else(|| {
                tracing::debug!("network provider: taxonomy miss, using name fallback");
                biomeos_types::primal_names::SONGBIRD.to_string()
            });

        let mut nucleation = SocketNucleation::default();
        let security_socket = nucleation.assign_socket(&security_provider, family_id);
        let network_socket = nucleation.assign_socket(&network_provider, family_id);

        // Check security provider
        if Self::primal_reachable(security_socket.to_string_lossy().as_ref()).await {
            debug!(
                "✅ Security provider ({}) reachable at {:?}",
                security_provider, security_socket
            );
            return true;
        }

        // Check network provider
        if Self::primal_reachable(network_socket.to_string_lossy().as_ref()).await {
            debug!(
                "✅ Network provider ({}) reachable at {:?}",
                network_provider, network_socket
            );
            return true;
        }

        for provider in [&security_provider, &network_provider] {
            if Self::tcp_hint_reachable(provider).await {
                debug!("✅ Tower provider ({}) reachable via TCP hint", provider);
                return true;
            }
        }

        debug!(
            "❌ Tower Atomic not found (checked {:?} and {:?})",
            security_socket, network_socket
        );
        false
    }

    /// Probe the `<PRIMAL>_TCP` endpoint hint (same convention as socket discovery).
    /// Platforms without Unix sockets run Tower primals on TCP only.
    async fn tcp_hint_reachable(primal_name: &str) -> bool {
        let key = format!("{}_TCP", primal_name.to_uppercase().replace('-', "_"));
        let Some(endpoint) = std::env::var(&key)
            .ok()
            .and_then(|v| TransportEndpoint::parse(&v))
            .filter(|e| matches!(e, TransportEndpoint::TcpSocket { .. }))
        else {
            return false;
        };
        matches!(
            timeout(Duration::from_millis(250), connect_transport(&endpoint)).await,
            Ok(Ok(_))
        )
    }

    /// Check if a primal is reachable via its transport endpoint.
    async fn primal_reachable(socket_path: &str) -> bool {
        let path = PathBuf::from(socket_path);
        let pid_path = path.with_extension("pid");

        let endpoint_available = {
            #[cfg(unix)]
            {
                path.exists()
            }
            #[cfg(windows)]
            {
                // sock · tarpc .port · NUCLEUS-written .pid (tcp/windows substrate)
                path.exists() || path.with_extension("port").exists() || pid_path.exists()
            }
        };

        if !endpoint_available {
            debug!("Transport endpoint not found: {}", socket_path);
            return false;
        }

        // Windows TCP substrate: UDS connect always fails even when the primal
        // is supervised. PID file (written at spawn) = Tower atom present.
        #[cfg(windows)]
        if !path.exists() && pid_path.exists() {
            debug!(
                "Tower primal live via pid (tcp/windows): {} → {}",
                socket_path,
                pid_path.display()
            );
            return true;
        }

        let endpoint = TransportEndpoint::UnixSocket { path };

        match timeout(Duration::from_millis(100), connect_transport(&endpoint)).await {
            Ok(Ok(_stream)) => {
                debug!("Successfully connected to {}", socket_path);
                true
            }
            Ok(Err(e)) => {
                debug!(
                    "Endpoint exists but connection failed: {} - {}",
                    socket_path, e
                );
                // Last resort on Windows: pid still means NUCLEUS is supervising it
                #[cfg(windows)]
                if pid_path.exists() {
                    return true;
                }
                false
            }
            Err(_) => {
                debug!("Connection timeout: {}", socket_path);
                #[cfg(windows)]
                if pid_path.exists() {
                    return true;
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![expect(clippy::unwrap_used, reason = "test assertions")]

    use super::*;
    use tempfile::tempdir;
    #[cfg(unix)]
    use tokio::net::UnixListener;

    #[test]
    fn test_biome_os_mode_debug() {
        let bootstrap = BiomeOsMode::Bootstrap;
        let coordinated = BiomeOsMode::Coordinated;

        assert!(format!("{bootstrap:?}").contains("Bootstrap"));
        assert!(format!("{coordinated:?}").contains("Coordinated"));
    }

    #[test]
    fn test_biome_os_mode_clone() {
        let mode = BiomeOsMode::Bootstrap;
        let cloned = mode;
        assert_eq!(mode, cloned);
    }

    #[test]
    fn test_biome_os_mode_copy() {
        let mode = BiomeOsMode::Coordinated;
        let copied: BiomeOsMode = mode;
        assert_eq!(mode, copied);
    }

    #[test]
    fn test_biome_os_mode_equality() {
        assert_eq!(BiomeOsMode::Bootstrap, BiomeOsMode::Bootstrap);
        assert_eq!(BiomeOsMode::Coordinated, BiomeOsMode::Coordinated);
        assert_ne!(BiomeOsMode::Bootstrap, BiomeOsMode::Coordinated);
    }

    #[tokio::test]
    async fn test_detect_bootstrap_mode() {
        // No Tower Atomic exists for random family ID
        let mode = BiomeOsMode::detect("test-bootstrap-random-12345").await;
        assert_eq!(mode, BiomeOsMode::Bootstrap);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_detect_coordinated_mode_with_socket() {
        // Create mock BearDog socket in a temp directory
        let dir = tempdir().unwrap();
        let socket_path = dir.path().join("test-socket.sock");
        let _listener = UnixListener::bind(&socket_path).unwrap();

        // Test that primal_reachable works with existing socket
        let reachable = BiomeOsMode::primal_reachable(socket_path.to_str().unwrap()).await;
        assert!(reachable, "Should detect socket as reachable");
    }

    #[tokio::test]
    async fn test_primal_reachable_nonexistent() {
        let reachable = BiomeOsMode::primal_reachable("/tmp/nonexistent-socket-xyz.sock").await;
        assert!(!reachable);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_primal_reachable_with_valid_socket() {
        let dir = tempdir().unwrap();
        let socket_path = dir.path().join("reachable-test.sock");
        let _listener = UnixListener::bind(&socket_path).unwrap();

        let reachable = BiomeOsMode::primal_reachable(socket_path.to_str().unwrap()).await;
        assert!(reachable);
    }

    #[tokio::test]
    async fn test_tower_atomic_exists_no_sockets() {
        // With a random family ID that doesn't have sockets
        let exists = BiomeOsMode::tower_atomic_exists("no-tower-exists-xyz").await;
        assert!(!exists);
    }

    #[tokio::test]
    async fn test_detect_coordinated_mode_explicit() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("coordinated")).await;
        assert_eq!(mode, BiomeOsMode::Coordinated);
    }

    #[tokio::test]
    async fn test_detect_coordinated_mode_coord_alias() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("coord")).await;
        assert_eq!(mode, BiomeOsMode::Coordinated);
    }

    #[tokio::test]
    async fn test_detect_coordinated_mode_join_alias() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("join")).await;
        assert_eq!(mode, BiomeOsMode::Coordinated);
    }

    #[tokio::test]
    async fn test_detect_bootstrap_mode_explicit() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("bootstrap")).await;
        assert_eq!(mode, BiomeOsMode::Bootstrap);
    }

    #[tokio::test]
    async fn test_detect_bootstrap_mode_boot_alias() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("boot")).await;
        assert_eq!(mode, BiomeOsMode::Bootstrap);
    }

    #[tokio::test]
    async fn test_detect_bootstrap_mode_genesis_alias() {
        let mode = BiomeOsMode::detect_with_mode("any-family", Some("genesis")).await;
        assert_eq!(mode, BiomeOsMode::Bootstrap);
    }

    #[tokio::test]
    async fn test_detect_unknown_mode_falls_back_to_autodetect() {
        let mode =
            BiomeOsMode::detect_with_mode("no-tower-exists-xyz", Some("unknown_mode_xyz")).await;
        assert_eq!(mode, BiomeOsMode::Bootstrap);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_primal_reachable_timeout() {
        let dir = tempdir().unwrap();
        let socket_path = dir.path().join("timeout.sock");
        let _listener = UnixListener::bind(&socket_path).unwrap();
        let reachable = BiomeOsMode::primal_reachable(socket_path.to_str().unwrap()).await;
        assert!(reachable);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_primal_reachable_connection_failed() {
        let dir = tempdir().unwrap();
        let socket_path = dir.path().join("conn_fail.sock");
        std::fs::File::create(&socket_path).unwrap();
        let reachable = BiomeOsMode::primal_reachable(socket_path.to_str().unwrap()).await;
        assert!(!reachable);
    }
}
