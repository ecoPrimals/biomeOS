// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Socket-based primal lookup and transport health probing for discovery.

use anyhow::{Context, Result, anyhow};
use std::sync::Arc;
use tracing::debug;

use crate::nucleation::SocketNucleation;
use biomeos_core::TransportEndpoint;
use biomeos_core::atomic_client::AtomicClient;

use super::NeuralRouter;
use super::types::DiscoveredPrimal;

impl NeuralRouter {
    /// Find primal by socket pattern (runtime discovery)
    pub(crate) async fn find_primal_by_socket(
        &self,
        primal_name: &str,
    ) -> Result<DiscoveredPrimal> {
        self.find_primal_by_socket_with_runtime_dir(primal_name, None)
            .await
    }

    /// Like [`Self::find_primal_by_socket`], but supplies `$XDG_RUNTIME_DIR` parent explicitly (tests).
    pub(crate) async fn find_primal_by_socket_with_runtime_dir(
        &self,
        primal_name: &str,
        xdg_runtime_parent: Option<&std::path::Path>,
    ) -> Result<DiscoveredPrimal> {
        {
            let cache = self.discovered_primals.read().await;
            if let Some(primal) = cache.get(primal_name) {
                debug!("   📦 Cache hit: {}", primal_name);
                return Ok(primal.clone());
            }
        }

        let mut nucleation = SocketNucleation::default();
        let family_suffixed = nucleation.assign_socket_with_runtime_dir(
            primal_name,
            &self.family_id,
            xdg_runtime_parent,
        );

        // Try family-suffixed path first, then unsuffixed, then full resolve_primal_socket
        let socket_path = if family_suffixed.exists() {
            family_suffixed
        } else {
            let unsuffixed = family_suffixed
                .parent()
                .map(|dir| dir.join(format!("{primal_name}.sock")))
                .unwrap_or_else(|| std::path::PathBuf::from(format!("{primal_name}.sock")));
            if unsuffixed.exists() {
                debug!(
                    "   📍 {} found at unsuffixed path: {}",
                    primal_name,
                    unsuffixed.display()
                );
                unsuffixed
            } else {
                let resolved =
                    std::path::PathBuf::from(crate::capability_translation::resolve_primal_socket(
                        primal_name,
                        &self.family_id,
                    ));
                if resolved.exists() {
                    resolved
                } else if let Some(win_endpoint) =
                    Self::windows_portfile_endpoint(&family_suffixed)
                {
                    win_endpoint
                } else {
                    return Err(anyhow!(
                        "Primal '{}' not found: tried {} and {}",
                        primal_name,
                        family_suffixed.display(),
                        unsuffixed.display(),
                    ));
                }
            }
        };

        let endpoint = TransportEndpoint::UnixSocket {
            path: socket_path.clone(),
        };

        let primal = DiscoveredPrimal {
            name: Arc::from(primal_name),
            endpoint: endpoint.clone(),
            capabilities: vec![],
            healthy: true,
            last_check: chrono::Utc::now(),
        };

        {
            let mut cache = self.discovered_primals.write().await;
            cache.insert(primal_name.to_string(), primal.clone());
        }

        debug!(
            "   ✅ Discovered: {} @ {}",
            primal_name,
            endpoint.display_string(),
        );

        Ok(primal)
    }

    /// On Windows, primals never create `.sock` files; they advertise a TCP
    /// port through a companion port-file. If either naming form exists
    /// (`name.port` replace-form or `name.sock.port` append-form), return the
    /// family-suffixed path so connect-time port-file indirection can resolve
    /// the real TCP port. Returns `None` on non-Windows or when no port-file
    /// companion exists.
    #[cfg(windows)]
    fn windows_portfile_endpoint(socket_path: &std::path::Path) -> Option<std::path::PathBuf> {
        let replace_form = socket_path.with_extension("port");
        let mut appended = socket_path.as_os_str().to_os_string();
        appended.push(".port");
        let append_form = std::path::PathBuf::from(appended);
        if replace_form.exists() || append_form.exists() {
            debug!(
                "   📍 Windows port-file companion found for {}; using {} as endpoint",
                socket_path.display(),
                socket_path.display()
            );
            Some(socket_path.to_path_buf())
        } else {
            None
        }
    }

    /// Non-Windows stub: socket files are authoritative on Unix.
    #[cfg(not(windows))]
    fn windows_portfile_endpoint(_socket_path: &std::path::Path) -> Option<std::path::PathBuf> {
        None
    }

    /// Refresh a stale endpoint for a primal by re-scanning the socket directory.
    ///
    /// Called after a forward failure to a graph-bootstrap registered endpoint.
    /// If the primal's actual socket is at a different path than what the registry
    /// recorded (e.g., unsuffixed vs family-suffixed), this finds and updates it.
    ///
    /// Returns `Some(new_endpoint)` if a live socket was found, `None` otherwise.
    pub(crate) async fn refresh_stale_endpoint(
        &self,
        primal_name: &str,
    ) -> Option<TransportEndpoint> {
        let socket_dirs = crate::handlers::TopologyHandler::get_socket_directories();

        for dir in &socket_dirs {
            let entries = match std::fs::read_dir(dir) {
                Ok(e) => e,
                Err(_) => continue,
            };

            for entry in entries.flatten() {
                let path = entry.path();
                let filename = match path.file_name().and_then(|f| f.to_str()) {
                    Some(f) => f,
                    None => continue,
                };

                if !filename.ends_with(".sock") {
                    continue;
                }

                let stem = match filename.strip_suffix(".sock") {
                    Some(s) => s,
                    None => continue,
                };

                // Match: exact primal name or primal-{anything} prefix
                let is_match = stem == primal_name
                    || stem.starts_with(&format!("{primal_name}-"))
                    || stem.starts_with(&format!("{primal_name}."));

                if !is_match {
                    continue;
                }

                let endpoint = TransportEndpoint::UnixSocket { path: path.clone() };
                if Self::check_endpoint_health(&endpoint).await {
                    debug!(
                        "   🔄 Refreshed stale endpoint for {}: {}",
                        primal_name,
                        path.display()
                    );

                    // Update discovery cache
                    {
                        let mut cache = self.discovered_primals.write().await;
                        if let Some(cached) = cache.get_mut(primal_name) {
                            cached.endpoint = endpoint.clone();
                            cached.healthy = true;
                            cached.last_check = chrono::Utc::now();
                        }
                    }

                    // Update capability registry
                    let registry = self.capability_registry.read().await;
                    let caps_to_update: Vec<String> = registry
                        .iter()
                        .filter(|(_cap, providers)| {
                            providers
                                .iter()
                                .any(|p| p.primal_name.as_ref() == primal_name)
                        })
                        .map(|(cap, _)| cap.clone())
                        .collect();
                    drop(registry);

                    for cap in caps_to_update {
                        let _ = self
                            .register_capability_unix(&cap, primal_name, &path, "endpoint-refresh")
                            .await;
                    }

                    return Some(endpoint);
                }
            }
        }

        None
    }

    /// Transport-aware health check (static, for use without `&self`)
    ///
    /// Dual-protocol: tries plain JSON-RPC first, BTSP fallback. Any successful
    /// response = alive. Connection failures and timeouts indicate death.
    pub(crate) async fn check_endpoint_health(endpoint: &TransportEndpoint) -> bool {
        use tokio::time::{Duration, timeout};

        let probe = async {
            let client =
                AtomicClient::from_endpoint(endpoint.clone()).with_timeout(Duration::from_secs(2));

            // Plain JSON-RPC first (works for most primals)
            if client
                .call("health.check", serde_json::json!({}))
                .await
                .is_ok()
            {
                return Ok::<bool, anyhow::Error>(true);
            }

            // BTSP fallback (secure primals)
            client
                .call_btsp("health.check", serde_json::json!({}))
                .await
                .context("health.check call failed (both plain and BTSP)")?;
            Ok(true)
        };

        match timeout(Duration::from_secs(3), probe).await {
            Ok(Ok(alive)) => alive,
            _ => false,
        }
    }
}
