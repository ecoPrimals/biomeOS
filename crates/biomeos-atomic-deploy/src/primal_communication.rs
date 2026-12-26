// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Primal Communication Module
//!
//! **Universal IPC v3.0**: Uses `AtomicClient` for multi-transport support.
//!
//! Pure Rust JSON-RPC for primal health verification and secure tunnel
//! establishment. Follows Deep Debt principles:
//! - Self-knowledge only - discover primals at runtime
//! - Capability-based communication
//! - Pure Rust JSON-RPC (no C dependencies)
//! - Multi-transport support (Unix, Abstract, TCP)

use anyhow::{Context, Result, anyhow};
use biomeos_core::atomic_client::AtomicClient;
use biomeos_types::primal_names;
use serde_json::json;
use std::path::Path;
use tracing::{debug, info, warn};

/// Extract capability names from a primal.capabilities result.
///
/// Accepts three forms:
/// - `{"capabilities": ["name", ...]}` — bare string array
/// - `{"capabilities": [{"name": "...", ...}, ...]}` — Universal IPC
///   introspection objects
/// - `{"name": {...descriptor...}, ...}` — capability map (beardog's form)
fn extract_capability_names(response: &serde_json::Value) -> Vec<String> {
    if let Some(arr) = response.get("capabilities").and_then(|c| c.as_array()) {
        return arr
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .map(String::from)
                    .or_else(|| v.get("name").and_then(|n| n.as_str()).map(String::from))
            })
            .collect();
    }
    if let Some(obj) = response.as_object() {
        return obj.keys().cloned().collect();
    }
    Vec::new()
}

/// Verify the mesh intercom (network provider) with bounded retry.
///
/// Direct socket path first; on failure fall back to auto-discovery and
/// retry — tower-atomic readiness is pid-based on Windows and flips true
/// before the primal has bound its JSON-RPC door.
pub async fn verify_mesh_first(
    socket_path: &Path,
    primal_name: &str,
) -> Result<(Vec<String>, &'static str)> {
    const MESH_VERIFY_ATTEMPTS: u32 = 6;

    match verify_primal_health(socket_path, primal_name).await {
        Ok(caps) => return Ok((caps, "direct socket")),
        Err(e) => debug!("Direct mesh verify failed, falling back to discovery: {e}"),
    }

    let mut last_err = None;
    for attempt in 1..=MESH_VERIFY_ATTEMPTS {
        match verify_primal_health_with_discovery(primal_name).await {
            Ok(caps) => return Ok((caps, "discovery")),
            Err(e) => {
                debug!("Mesh verify attempt {attempt}/{MESH_VERIFY_ATTEMPTS} failed: {e}");
                last_err = Some(e);
                if attempt < MESH_VERIFY_ATTEMPTS {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow!("mesh verification failed")))
}

/// Exchange the Tower Atomic graph with the mesh intercom.
///
/// The tower atomic's graph rides on songbird, in both directions:
/// 1. Pull `mesh.topology` — the live tower view (nodes/edges/self) that
///    boot composition anchors on. This is the graph loading from the
///    songbird tower.
/// 2. Push the embedded bootstrap graph projected into the mesh's Graph
///    dialect via `graph.validate`: nodes (capability from `by_capability` /
///    `capabilities`), `depends_on` edges, produced `output` keys, and full
///    metadata. Best-effort: a rejection is logged, never fatal.
pub async fn hand_off_graph_to_mesh(network_provider: &str) {
    const BOOTSTRAP_GRAPH_TOML: &str = include_str!("../../../graphs/tower_atomic_bootstrap.toml");

    let raw = match toml::from_str::<toml::Value>(BOOTSTRAP_GRAPH_TOML) {
        Ok(v) => v,
        Err(e) => {
            warn!("⚠️ Graph handoff: bootstrap graph parse failed: {e}");
            return;
        }
    };
    let g = raw.get("graph").unwrap_or(&raw);
    let graph_id = g
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or("tower_atomic_bootstrap");
    let graph_name = g
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(graph_id);

    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    // `[[nodes]]` lives at the TOML document root (each `[section]` resets
    // the path), not under `[graph]` - check root first, then under graph.
    let nodes_value = raw.get("nodes").or_else(|| g.get("nodes"));
    match nodes_value {
        Some(toml::Value::Table(tbl)) => {
            for (key, node) in tbl {
                let (node_id, node_json, depends_on) = project_mesh_node(key, node);
                edges.extend(depends_on_edges(&node_id, &depends_on));
                nodes.push(node_json);
            }
        }
        Some(toml::Value::Array(arr)) => {
            for (idx, node) in arr.iter().enumerate() {
                let fallback = format!("node-{idx}");
                let (node_id, node_json, depends_on) = project_mesh_node(&fallback, node);
                edges.extend(depends_on_edges(&node_id, &depends_on));
                nodes.push(node_json);
            }
        }
        _ => {}
    }

    // GraphMetadata requires created_by/created_at/version; description and
    // tags are optional. The bootstrap TOML carries its own description.
    let mut metadata = json!({
        "created_by": "biomeos-bootstrap",
        "created_at": chrono::Utc::now().to_rfc3339(),
        "tags": ["tower-atomic", "bootstrap"],
        "version": "1.0",
    });
    if let Some(desc) = g.get("description").and_then(|v| v.as_str()) {
        metadata["description"] = json!(desc);
    }

    let graph_json = json!({
        "id": graph_id,
        "name": graph_name,
        "nodes": nodes,
        "edges": edges,
        "metadata": metadata,
    });

    let client = match AtomicClient::discover(network_provider).await {
        Ok(c) => c,
        Err(e) => {
            warn!("⚠️ Graph handoff: cannot reach {network_provider}: {e}");
            return;
        }
    };

    // Pull the live tower view: this is the graph loading from the songbird
    // tower - boot composition anchors on it.
    match client.call("mesh.topology", json!({})).await {
        Ok(topo) => {
            let self_node = topo
                .get("self_node_id")
                .and_then(|v| v.as_str())
                .unwrap_or("?");
            let node_count = topo
                .get("node_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let edge_count = topo
                .get("edge_count")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            info!(
                "✅ Tower graph loaded from {network_provider}: self={self_node}, nodes={node_count}, edges={edge_count}"
            );
        }
        Err(e) => {
            warn!("⚠️ Graph handoff: mesh.topology pull failed: {e}");
        }
    }

    match client.call("graph.validate", graph_json).await {
        Ok(result) => {
            let valid = result.get("valid").and_then(|v| v.as_bool());
            info!(
                "✅ Tower atomic graph '{}' validated through {network_provider} mesh ({} nodes, valid={:?})",
                graph_id,
                nodes.len(),
                valid
            );
        }
        Err(e) => {
            warn!("⚠️ Graph handoff: graph.validate rejected: {e}");
        }
    }
}

/// Project one biomeOS bootstrap-graph node into the mesh GraphNode dialect.
///
/// Returns `(node_id, projected_node, depends_on)` so the caller can build
/// Graph edges. The bootstrap dialect names a node's produced data with
/// `output` and its discovery key with `[nodes.primal].by_capability`; both
/// map into the mesh dialect (`outputs`, `capability`).
fn project_mesh_node(
    fallback_id: &str,
    node: &toml::Value,
) -> (String, serde_json::Value, Vec<String>) {
    let tbl = node.as_table();
    let get_str = |key: &str| {
        tbl.and_then(|t| t.get(key))
            .and_then(|v| v.as_str())
            .map(String::from)
    };
    let node_id = get_str("id").unwrap_or_else(|| fallback_id.to_string());

    // Capability: prefer the discovery key biomeOS resolves the primal by,
    // then the first registered capability namespace, then a singular
    // `capability` key, then the rpc_call target.
    let capability = tbl
        .and_then(|t| t.get("primal"))
        .and_then(|p| p.get("by_capability"))
        .and_then(|v| v.as_str())
        .or_else(|| {
            tbl.and_then(|t| t.get("capabilities"))
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
        })
        .or_else(|| {
            tbl.and_then(|t| t.get("capability"))
                .and_then(|v| v.as_str())
        })
        .or_else(|| {
            tbl.and_then(|t| t.get("operation"))
                .and_then(|o| o.get("target"))
                .and_then(|v| v.as_str())
        })
        .unwrap_or("unknown");

    let string_array = |key: &str| -> Vec<String> {
        tbl.and_then(|t| t.get(key))
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    let inputs = string_array("inputs");
    let mut outputs = string_array("outputs");
    if outputs.is_empty() {
        if let Some(o) = get_str("output") {
            outputs.push(o);
        }
    }
    let depends_on = string_array("depends_on");

    let node_json = json!({
        "id": node_id.as_str(),
        "capability": capability,
        "inputs": inputs,
        "outputs": outputs,
        "config": {},
    });
    (node_id, node_json, depends_on)
}

/// Build Graph edges from a node's `depends_on` list.
///
/// Graph dialect: an edge says the target node (`to`) depends on the source
/// node (`from`), so each dependency becomes `{from: dep, to: node_id}`.
fn depends_on_edges(node_id: &str, depends_on: &[String]) -> Vec<serde_json::Value> {
    depends_on
        .iter()
        .map(|dep| json!({ "from": dep, "to": node_id }))
        .collect()
}

/// Verify a primal is healthy and query its capabilities (Universal IPC v3.0)
///
/// Uses `AtomicClient` for multi-transport support.
/// Returns the list of capabilities the primal provides.
///
/// # Arguments
/// * `socket_path` - Path to the primal's Unix socket
/// * `primal_name` - Name of the primal (for logging)
///
/// # Returns
/// Vector of capability strings the primal provides
pub async fn verify_primal_health(socket_path: &Path, primal_name: &str) -> Result<Vec<String>> {
    // Create AtomicClient with 5 second timeout
    let client = AtomicClient::unix(socket_path)
        .with_timeout(biomeos_types::constants::timeouts::HEALTH_SWEEP_PRIMAL_TIMEOUT);

    // Query capabilities
    let response = client
        .call("primal.capabilities", json!({}))
        .await
        .context(format!("Failed to query capabilities from {primal_name}"))?;

    // Extract capabilities from result
    let capabilities = extract_capability_names(&response);

    debug!(
        "Primal {} provides capabilities: {:?}",
        primal_name, capabilities
    );

    Ok(capabilities)
}

/// Verify a primal is healthy using auto-discovery (Universal IPC v3.0)
///
/// Uses `AtomicClient::discover()` for automatic transport selection.
///
/// # Arguments
/// * `primal_name` - Name of the primal to discover and verify
///
/// # Returns
/// Vector of capability strings the primal provides
pub async fn verify_primal_health_with_discovery(primal_name: &str) -> Result<Vec<String>> {
    // Discover primal with automatic transport fallback
    let client = AtomicClient::discover(primal_name)
        .await
        .context(format!("Failed to discover primal: {primal_name}"))?;

    debug!("Discovered {} via {}", primal_name, client.endpoint());

    // Query capabilities
    let response = client
        .call("primal.capabilities", json!({}))
        .await
        .context(format!("Failed to query capabilities from {primal_name}"))?;

    // Extract capabilities from result
    let capabilities = extract_capability_names(&response);

    debug!(
        "Primal {} provides capabilities: {:?}",
        primal_name, capabilities
    );

    Ok(capabilities)
}

/// Establish a BTSP (`BearDog` Transport Security Protocol) tunnel (Universal IPC v3.0)
///
/// This creates a cryptographically secured channel for inter-primal
/// communication. The tunnel is authenticated using family lineage.
///
/// # Arguments
/// * `security_socket` - Path to the security provider's Unix socket (`BearDog` transport)
/// * `family_id` - The family identifier for lineage authentication
///
/// # Returns
/// Session ID for the established tunnel
pub async fn establish_btsp_tunnel(security_socket: &Path, family_id: &str) -> Result<String> {
    let client = AtomicClient::unix(security_socket)
        .with_timeout(biomeos_types::constants::timeouts::DEFAULT_HEALTH_CHECK_TIMEOUT);

    // Request BTSP tunnel establishment
    let response = client
        .call(
            "btsp.establish_tunnel",
            json!({
                "family_id": family_id,
                "tunnel_type": "local",
                "require_lineage_proof": false  // Local deployments don't require proof
            }),
        )
        .await
        .context("BTSP tunnel establishment failed")?;

    // Extract session ID
    let session_id = response
        .get("session_id")
        .and_then(|s| s.as_str())
        .ok_or_else(|| anyhow::anyhow!("Missing session_id in BTSP response"))?;

    Ok(session_id.to_string())
}

/// Establish a BTSP tunnel using auto-discovery (Universal IPC v3.0)
///
/// Uses `AtomicClient::discover()` to find `BearDog` automatically.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "wired for mesh BTSP tunnel establishment")
)]
pub async fn establish_btsp_tunnel_with_discovery(family_id: &str) -> Result<String> {
    // Discover security provider with automatic transport fallback
    // Provider name resolved from env, not hardcoded
    let security_provider = std::env::var(biomeos_types::env_config::vars::SECURITY_PROVIDER)
        .ok()
        .or_else(|| {
            biomeos_types::capability_taxonomy::CapabilityTaxonomy::resolve_to_primal("security")
                .map(String::from)
        })
        .unwrap_or_else(|| primal_names::BEARDOG.to_string());
    let client = AtomicClient::discover(&security_provider)
        .await
        .context(format!(
            "Failed to discover {security_provider} for BTSP tunnel"
        ))?;

    debug!(
        "Discovered {} via {} for BTSP",
        security_provider,
        client.endpoint()
    );

    // Request BTSP tunnel establishment
    let response = client
        .call(
            "btsp.establish_tunnel",
            json!({
                "family_id": family_id,
                "tunnel_type": "local",
                "require_lineage_proof": false
            }),
        )
        .await
        .context("BTSP tunnel establishment failed")?;

    // Extract session ID
    let session_id = response
        .get("session_id")
        .and_then(|s| s.as_str())
        .ok_or_else(|| anyhow::anyhow!("Missing session_id in BTSP response"))?;

    Ok(session_id.to_string())
}

#[cfg(test)]
mod tests {
    #![expect(clippy::unwrap_used, reason = "test assertions")]
    #![expect(clippy::expect_used, reason = "test assertions")]

    use super::*;
    use biomeos_test_utils::MockJsonRpcServer;
    use serde_json::json;

    #[test]
    fn test_capabilities_response_parsing() {
        let response =
            json!({ "capabilities": ["crypto.encrypt", "crypto.decrypt", "genetic.verify"] });
        let capabilities = response
            .get("capabilities")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert_eq!(capabilities.len(), 3);
        assert!(capabilities.contains(&"crypto.encrypt".to_string()));
    }

    #[test]
    fn test_capabilities_response_empty() {
        let response = json!({ "capabilities": [] });
        let capabilities = response
            .get("capabilities")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert!(capabilities.is_empty());
    }

    #[test]
    fn test_capabilities_response_missing() {
        let response = json!({ "status": "ok" });
        let capabilities = response
            .get("capabilities")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert!(capabilities.is_empty());
    }

    #[test]
    fn test_btsp_request_structure() {
        let request = json!({ "family_id": "test-family", "tunnel_type": "local", "require_lineage_proof": false });
        assert_eq!(request["family_id"], "test-family");
        assert_eq!(request["tunnel_type"], "local");
    }

    #[test]
    fn test_btsp_session_id_parsing() {
        let response = json!({ "session_id": "btsp-session-abc123", "established": true });
        let session_id = response
            .get("session_id")
            .and_then(|s| s.as_str())
            .map(String::from);
        assert_eq!(session_id, Some("btsp-session-abc123".to_string()));
    }

    #[test]
    fn test_btsp_session_id_missing() {
        let response = json!({ "error": "tunnel establishment failed" });
        assert!(
            response
                .get("session_id")
                .and_then(|s| s.as_str())
                .is_none()
        );
    }

    /// verify_primal_health with non-existent socket — connection refused
    #[tokio::test]
    async fn test_verify_primal_health_connection_refused() {
        let path = std::path::Path::new("/nonexistent/socket/primal_12345.sock");
        let result = verify_primal_health(path, "test-primal").await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("Failed")
                || err.contains("connect")
                || err.contains("No such file")
                || err.contains("Connection"),
            "Expected connection error, got: {err}"
        );
    }

    /// verify_primal_health_with_discovery with nonexistent primal
    #[tokio::test]
    async fn test_verify_primal_health_with_discovery_failure() {
        let result = verify_primal_health_with_discovery("nonexistent_primal_xyz").await;
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("Failed") || err.contains("discover") || err.contains("not found"));
    }

    /// establish_btsp_tunnel with non-existent beardog socket
    #[tokio::test]
    async fn test_establish_btsp_tunnel_connection_refused() {
        let path = std::path::Path::new("/nonexistent/beardog_12345.sock");
        let result = establish_btsp_tunnel(path, "test-family").await;
        assert!(result.is_err());
    }

    /// establish_btsp_tunnel_with_discovery — fails when beardog not found
    #[tokio::test]
    async fn test_establish_btsp_tunnel_with_discovery_failure() {
        let iso = tempfile::tempdir().expect("tempdir");
        let iso_path = iso.path().to_str().expect("utf8");
        temp_env::async_with_vars(
            [
                ("BIOMEOS_SOCKET_DIR", Some(iso_path)),
                ("XDG_RUNTIME_DIR", Some(iso_path)),
            ],
            async {
                let result = establish_btsp_tunnel_with_discovery("test-family").await;
                assert!(result.is_err());
                let err = result.unwrap_err().to_string();
                assert!(
                    err.contains("Failed") || err.contains("discover") || err.contains("not found")
                );
            },
        )
        .await;
    }

    #[test]
    fn test_capabilities_response_non_string_items_filtered() {
        let response = json!({ "capabilities": ["a", 123, "b", null, "c"] });
        let capabilities = response
            .get("capabilities")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        assert_eq!(capabilities, vec!["a", "b", "c"]);
    }

    #[tokio::test]
    async fn test_verify_primal_health_success_mock_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("primal-mock.sock");
        let _server = MockJsonRpcServer::spawn_echo_success(
            &sock,
            json!({ "capabilities": ["security", "crypto.lineage"] }),
        )
        .await;

        let caps = verify_primal_health(&sock, "mock-p").await.expect("health");
        assert_eq!(caps.len(), 2);
        assert!(caps.iter().any(|c| c == "security"));
    }

    #[tokio::test]
    async fn test_establish_btsp_tunnel_success_mock_socket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("beardog-mock.sock");
        let _server =
            MockJsonRpcServer::spawn_echo_success(&sock, json!({ "session_id": "btsp-unit-1" }))
                .await;

        let sid = establish_btsp_tunnel(&sock, "family-x")
            .await
            .expect("btsp");
        assert_eq!(sid, "btsp-unit-1");
    }

    #[tokio::test]
    async fn test_establish_btsp_tunnel_missing_session_id() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sock = dir.path().join("beardog-mock2.sock");
        let _server =
            MockJsonRpcServer::spawn_echo_success(&sock, json!({ "established": true })).await;

        let err = establish_btsp_tunnel(&sock, "f").await.unwrap_err();
        assert!(err.to_string().contains("session_id") || err.to_string().contains("Missing"));
    }
}
