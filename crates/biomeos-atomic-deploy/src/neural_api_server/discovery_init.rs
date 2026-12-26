// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Auto-discovery of running primals and capability registration on startup / rescan.

use anyhow::Context;
use tracing::{debug, info, warn};

use super::NeuralApiServer;

/// Probe a TCP endpoint for capabilities via JSON-RPC `capabilities.list`.
pub(crate) async fn probe_tcp_capabilities_public(addr: &str) -> Vec<String> {
    probe_tcp_capabilities(addr, None).await
}

/// Probe with an optional riboCipher signal prefix (`[tier, version]`).
/// Signal-enforcing primals (e.g. toadstool) reject unsignalled connections;
/// family-internal probes may prepend the CLEAR tier signal.
pub(crate) async fn probe_tcp_capabilities_signaled(addr: &str, signal: [u8; 2]) -> Vec<String> {
    probe_tcp_capabilities(addr, Some(signal)).await
}

async fn probe_tcp_capabilities(addr: &str, signal: Option<[u8; 2]>) -> Vec<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::time::timeout;

    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "capabilities.list",
        "params": {},
        "id": 1
    });

    let Ok(Ok(mut stream)) = timeout(
        biomeos_types::constants::timeouts::BOOTSTRAP_SETTLE_DELAY,
        TcpStream::connect(addr),
    )
    .await
    else {
        return vec![];
    };

    let mut payload: Vec<u8> = Vec::new();
    if let Some(sig) = signal {
        payload.extend_from_slice(&sig);
    }
    payload.extend_from_slice(format!("{}\n", request).as_bytes());
    if stream.write_all(&payload).await.is_err() {
        return vec![];
    }

    let mut buf = vec![0u8; 8192];
    let Ok(Ok(n)) = timeout(
        biomeos_types::constants::timeouts::DEFAULT_IPC_TIMEOUT,
        stream.read(&mut buf),
    )
    .await
    else {
        return vec![];
    };

    let Ok(resp) = serde_json::from_slice::<serde_json::Value>(&buf[..n]) else {
        return vec![];
    };

    parse_capabilities_response(&resp)
}

/// Parse a capabilities.list response. Primals shape their capability lists
/// differently: `result.capabilities`, `result.domains`, `result.methods`,
/// or `result` as a bare array are all accepted.
fn parse_capabilities_response(resp: &serde_json::Value) -> Vec<String> {
    let Some(result) = resp.get("result") else {
        return vec![];
    };
    for key in ["capabilities", "domains", "methods"] {
        if let Some(arr) = result.get(key).and_then(|c| c.as_array()) {
            let caps: Vec<String> = arr
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect();
            if !caps.is_empty() {
                return caps;
            }
        }
    }
    result
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// Map pid -> listening TCP ports from `netstat -ano -p tcp`.
#[cfg(windows)]
async fn win_listening_ports_by_pid() -> std::collections::HashMap<u32, Vec<u16>> {
    use std::collections::HashMap;
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut map: HashMap<u32, Vec<u16>> = HashMap::new();
    let Ok(out) = tokio::process::Command::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await
    else {
        return map;
    };
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // "  TCP    127.0.0.1:53122    0.0.0.0:0    LISTENING    34384"
        if cols.len() >= 5 && cols[0].eq_ignore_ascii_case("TCP") && cols[3] == "LISTENING" {
            if let Some(port) = cols[1].rsplit(':').next().and_then(|p| p.parse::<u16>().ok()) {
                if let Ok(pid) = cols[4].parse::<u32>() {
                    map.entry(pid).or_default().push(port);
                }
            }
        }
    }
    map
}

/// True when `pid` is alive and its image name starts with `primal`.
/// Windows reuses pids across reboots, so the image check is mandatory.
#[cfg(windows)]
async fn win_pid_alive_as(pid: u32, primal: &str) -> bool {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Ok(out) = tokio::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .await
    else {
        return false;
    };
    let line = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    line.contains(&format!("\"{pid}\""))
        && line.starts_with(&format!("\"{}", primal.to_lowercase()))
}

impl NeuralApiServer {
    /// Scan for running primals and register their capabilities.
    ///
    /// **UDS mode** (default): scans `$XDG_RUNTIME_DIR/membrane/` for `.sock` files,
    /// probes each via `capabilities.list`, and registers Unix endpoints.
    ///
    /// **TCP-only mode**: probes well-known TCP ports (9900+) for primals that were
    /// spawned with `--port` by the graph executor. Registers TCP endpoints.
    ///
    /// This is the sovereign auto-discovery path: no startup ordering dependency.
    pub(crate) async fn discover_and_register_primals(&self) {
        let mut total_caps = 0usize;
        let mut total_primals = 0usize;

        if self.tcp_only {
            use biomeos_types::constants::ports::{TCP_SPAWN_BASE, TCP_SPAWN_SCAN_RANGE};

            let host: std::sync::Arc<str> =
                std::env::var(biomeos_types::env_config::vars::BIND_ADDRESS)
                    .unwrap_or_else(|_| {
                        biomeos_types::constants::endpoints::DEFAULT_LOCALHOST.to_string()
                    })
                    .into();

            for port in TCP_SPAWN_BASE..(TCP_SPAWN_BASE + TCP_SPAWN_SCAN_RANGE) {
                let addr = format!("{}:{}", host, port);
                let capabilities = probe_tcp_capabilities(&addr, None).await;
                if capabilities.is_empty() {
                    continue;
                }

                let primal_name = capabilities
                    .first()
                    .map(|c| c.split('.').next().unwrap_or("unknown"))
                    .unwrap_or("unknown")
                    .to_string();

                let endpoint = biomeos_core::TransportEndpoint::TcpSocket {
                    host: host.clone(),
                    port,
                };

                for cap in &capabilities {
                    if let Err(e) = self
                        .router
                        .register_capability(cap, &primal_name, endpoint.clone(), "tcp-discovery")
                        .await
                    {
                        warn!("   Failed to register {}.{}: {}", primal_name, cap, e);
                    }
                }

                // Resolve binary path for resurrection support
                let binary_path = {
                    let search_dirs = crate::handlers::spring_status::binary_search_dirs();
                    let (found, path_val) =
                        crate::handlers::spring_status::probe_binary(&primal_name, &search_dirs);
                    if found { Some(path_val) } else { None }
                };

                // Register with LifecycleManager for health monitoring + resurrection
                let mut lifecycle_params = serde_json::json!({
                    "name": primal_name,
                    "socket_path": format!("tcp://{}:{}", &host, port),
                });
                if let Some(ref bp) = binary_path {
                    lifecycle_params["binary_path"] = bp.clone();
                }
                if let Err(e) = self
                    .lifecycle_handler
                    .register(&Some(lifecycle_params))
                    .await
                {
                    debug!("   Lifecycle registration skipped for {}: {e}", primal_name);
                }

                info!(
                    "   🔍 Discovered {} — {} capabilities via TCP :{port}",
                    primal_name,
                    capabilities.len(),
                );
                total_caps += capabilities.len();
                total_primals += 1;
            }
        } else if cfg!(windows) {
            // Windows substrate: primals never create .sock files, so the UDS
            // directory scan below finds nothing. Discover live primals from
            // launcher-written pid files + netstat port mapping instead.
            let (caps, primals) = self.discover_windows_pid_ports().await;
            total_caps = caps;
            total_primals = primals;
        } else {
            // UDS mode: scan socket directories
            let socket_dirs = crate::handlers::TopologyHandler::get_socket_directories();

            for socket_dir in &socket_dirs {
                let entries = match std::fs::read_dir(socket_dir) {
                    Ok(e) => e,
                    Err(_) => continue,
                };

                for entry in entries.flatten() {
                    let path = entry.path();
                    let filename = match path.file_name().and_then(|n| n.to_str()) {
                        Some(f) => f.to_string(),
                        None => continue,
                    };

                    if !filename.ends_with(".sock") {
                        continue;
                    }

                    if path == self.socket_path {
                        continue;
                    }

                    let primal_name = match filename.strip_suffix(".sock") {
                        Some(base) => base.split('-').next().unwrap_or(base).to_string(),
                        None => continue,
                    };

                    let socket_str = path.to_string_lossy().to_string();
                    let capabilities = self.probe_primal_capabilities(&socket_str).await;

                    if capabilities.is_empty() {
                        debug!("   {} — no capabilities (not responsive?)", primal_name);
                        continue;
                    }

                    for cap in &capabilities {
                        if let Err(e) = self
                            .router
                            .register_capability_unix(cap, &primal_name, &path, "auto-discovery")
                            .await
                        {
                            warn!("   Failed to register {}.{}: {}", primal_name, cap, e);
                        }
                    }

                    // Resolve binary path for resurrection support
                    let binary_path = {
                        let search_dirs = crate::handlers::spring_status::binary_search_dirs();
                        let (found, path_val) = crate::handlers::spring_status::probe_binary(
                            &primal_name,
                            &search_dirs,
                        );
                        if found { Some(path_val) } else { None }
                    };

                    // Register with LifecycleManager for health monitoring + resurrection
                    let mut lifecycle_params = serde_json::json!({
                        "name": primal_name,
                        "socket_path": socket_str,
                    });
                    if let Some(ref bp) = binary_path {
                        lifecycle_params["binary_path"] = bp.clone();
                    }
                    if let Err(e) = self
                        .lifecycle_handler
                        .register(&Some(lifecycle_params))
                        .await
                    {
                        debug!("   Lifecycle registration skipped for {}: {e}", primal_name);
                    }

                    info!(
                        "   🔍 Discovered {} — {} capabilities via {}",
                        primal_name,
                        capabilities.len(),
                        socket_str,
                    );
                    total_caps += capabilities.len();
                    total_primals += 1;
                }
            }
        }

        // Discovery reruns every 30s; only a change in what it found is news.
        static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);
        let changed = LAST.swap(total_primals, std::sync::atomic::Ordering::Relaxed) != total_primals;
        if !changed {
            debug!("🔍 Auto-discovery: unchanged ({total_primals} primals, {total_caps} capabilities)");
        } else if total_primals > 0 {
            info!(
                "✅ Auto-discovery registered {} capabilities from {} primals",
                total_caps, total_primals
            );
        } else {
            info!("🔍 Auto-discovery: no running primals found (they will register dynamically)");
        }
    }

    /// Windows discovery: launcher-written pid files -> liveness check ->
    /// netstat listening-port map -> `capabilities.list` probe (with a
    /// riboCipher CLEAR-signal retry for signal-enforcing primals) ->
    /// register TCP endpoints. Returns `(capabilities, primals)`.
    #[cfg(windows)]
    async fn discover_windows_pid_ports(&self) -> (usize, usize) {
        let family_suffix = format!("-{}.pid", self.family_id);
        let mut pid_files: Vec<(String, u32)> = Vec::new();

        for socket_dir in crate::handlers::TopologyHandler::get_socket_directories() {
            let Ok(entries) = std::fs::read_dir(&socket_dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let filename = match entry.file_name().into_string() {
                    Ok(f) => f,
                    Err(_) => continue,
                };
                let Some(base) = filename.strip_suffix(&family_suffix) else {
                    continue;
                };
                // The coordinator discovers itself; its capabilities are
                // registered by the Neural API startup path.
                if base == "biomeos" {
                    continue;
                }
                if let Ok(content) = std::fs::read_to_string(entry.path()) {
                    if let Ok(pid) = content.trim().parse::<u32>() {
                        pid_files.push((base.to_string(), pid));
                    }
                }
            }
        }

        if pid_files.is_empty() {
            return (0, 0);
        }

        // pid -> listening TCP ports (self-validating: dead pids own no ports)
        let ports_by_pid = win_listening_ports_by_pid().await;

        let host: std::sync::Arc<str> =
            std::env::var(biomeos_types::env_config::vars::BIND_ADDRESS)
                .unwrap_or_else(|_| {
                    biomeos_types::constants::endpoints::DEFAULT_LOCALHOST.to_string()
                })
                .into();

        let mut total_caps = 0usize;
        let mut total_primals = 0usize;

        for (primal_name, pid) in pid_files {
            // Windows reuses pids; the image name must match the primal.
            if !win_pid_alive_as(pid, &primal_name).await {
                continue;
            }
            let Some(ports) = ports_by_pid.get(&pid) else {
                debug!(
                    "   {primal_name}: pid {pid} alive but no TCP ports (pipe-only substrate)"
                );
                continue;
            };
            let mut sorted = ports.clone();
            sorted.sort_unstable();

            let mut discovered = false;
            for port in sorted {
                let addr = format!("{}:{}", &*host, port);
                let mut capabilities = probe_tcp_capabilities(&addr, None).await;
                if capabilities.is_empty() {
                    // Retry with the riboCipher CLEAR signal for primals that
                    // enforce transport signaling (Wave 113).
                    capabilities = probe_tcp_capabilities_signaled(
                        &addr,
                        [biomeos_types::constants::ribocipher::SIGNAL_CLEAR, 0x01],
                    )
                    .await;
                }
                if capabilities.is_empty() {
                    continue;
                }

                let endpoint = biomeos_core::TransportEndpoint::TcpSocket {
                    host: host.clone(),
                    port,
                };
                for cap in &capabilities {
                    if let Err(e) = self
                        .router
                        .register_capability(
                            cap,
                            &primal_name,
                            endpoint.clone(),
                            "windows-discovery",
                        )
                        .await
                    {
                        warn!("   Failed to register {}.{}: {}", primal_name, cap, e);
                    }
                }

                // Lifecycle registration for health monitoring + resurrection
                let lifecycle_params = serde_json::json!({
                    "name": primal_name,
                    "socket_path": format!("tcp://{}:{}", &*host, port),
                });
                if let Err(e) = self
                    .lifecycle_handler
                    .register(&Some(lifecycle_params))
                    .await
                {
                    debug!("   Lifecycle registration skipped for {primal_name}: {e}");
                }

                info!(
                    "   🔍 Discovered {} — {} capabilities via tcp://{}:{} (pid {pid})",
                    primal_name,
                    capabilities.len(),
                    &*host,
                    port
                );
                total_caps += capabilities.len();
                total_primals += 1;
                discovered = true;
                break; // first responsive port wins
            }
            if !discovered {
                debug!("   {primal_name}: pid {pid} — no responsive capabilities.list port");
            }
        }

        (total_caps, total_primals)
    }

    /// Probe a primal's UDS socket for its capabilities via `capabilities.list`.
    ///
    /// Delegates to `probe_primal_capabilities_standalone` (shared with lazy
    /// rescan). Returns an empty vec on connection failure (non-fatal).
    pub(crate) async fn probe_primal_capabilities(&self, socket_path: &str) -> Vec<String> {
        crate::neural_router::probe_primal_capabilities_standalone(socket_path).await
    }

    /// Pre-register capabilities from graph node definitions into the router.
    ///
    /// Scans all parseable graphs in `graphs_dir`, extracts node capabilities
    /// and primal names, computes expected socket paths using the family ID and
    /// standard socket directory, and registers them in the `NeuralRouter`.
    ///
    /// This populates the route table at startup so that `capability.call` can
    /// resolve primals even before live socket discovery runs. When primals come
    /// online, `discover_and_register_primals()` or `capability.register` will
    /// update the endpoints with confirmed addresses.
    pub(crate) async fn register_capabilities_from_graphs(&self) {
        let mut total_caps = 0usize;
        let mut total_nodes = 0usize;

        let graph_dirs = [&self.graphs_dir];
        for dir in &graph_dirs {
            let entries = match std::fs::read_dir(dir) {
                Ok(e) => e,
                Err(_) => continue,
            };

            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("toml") {
                    continue;
                }
                let graph = match crate::neural_graph::Graph::from_toml_file(&path) {
                    Ok(g) => g,
                    Err(_) => continue,
                };

                for node in &graph.nodes {
                    let primal_name = if let Some(ref sel) = node.primal {
                        if let Some(ref name) = sel.by_name {
                            name.clone()
                        } else if let Some(ref cap) = sel.by_capability {
                            // Resolve the capability domain to the canonical
                            // provider primal (capability_domains.rs). Using the
                            // raw domain as the primal name registers phantom
                            // primals ("gossip", "security", ...) whose socket
                            // paths never exist on Windows.
                            crate::capability_domains::capability_to_provider(cap)
                                .unwrap_or_else(|| cap.clone())
                        } else {
                            continue;
                        }
                    } else {
                        continue;
                    };

                    if node.capabilities.is_empty() && node.capabilities_provided.is_none() {
                        continue;
                    }

                    let socket_path = std::path::PathBuf::from(
                        crate::capability_translation::resolve_primal_socket(
                            &primal_name,
                            &self.family_id,
                        ),
                    );

                    let mut registered = 0usize;

                    for cap in &node.capabilities {
                        if let Err(e) = self
                            .router
                            .register_capability_unix(
                                cap,
                                &primal_name,
                                &socket_path,
                                "graph-bootstrap",
                            )
                            .await
                        {
                            debug!("   Graph pre-register {}.{}: {}", primal_name, cap, e);
                        } else {
                            registered += 1;
                        }
                    }

                    if let Some(ref provided) = node.capabilities_provided {
                        for cap in provided.keys() {
                            if let Err(e) = self
                                .router
                                .register_capability_unix(
                                    cap,
                                    &primal_name,
                                    &socket_path,
                                    "graph-bootstrap",
                                )
                                .await
                            {
                                debug!("   Graph pre-register {}.{}: {}", primal_name, cap, e);
                            } else {
                                registered += 1;
                            }
                        }
                    }

                    if registered > 0 {
                        total_caps += registered;
                        total_nodes += 1;
                        debug!(
                            "   📋 Graph pre-registered {} — {} capabilities ({})",
                            primal_name,
                            registered,
                            socket_path.display(),
                        );
                    }
                }
            }
        }

        if total_nodes > 0 {
            info!(
                "📋 Graph bootstrap: pre-registered {} capabilities from {} graph nodes",
                total_caps, total_nodes
            );
        } else {
            debug!("📋 Graph bootstrap: no graph nodes with capabilities found");
        }
    }

    /// Re-scan socket directories and register any newly-appeared primals.
    ///
    /// JSON-RPC method: `topology.rescan`
    ///
    /// Use case: deploy biomeOS into an existing system with running primals,
    /// or trigger re-discovery after new primals start. This is the on-demand
    /// complement to startup auto-discovery (Option 1) and `capability.register`
    /// (Option 2). All three paths converge at the same `NeuralRouter`.
    /// Derive the `coordination` purpose key from the security provider and cache it.
    ///
    /// Called once during startup after primals are discovered. If the security
    /// provider is unreachable the key stays `None` — graph signing degrades
    /// gracefully to unsigned mode rather than blocking the server.
    pub(crate) async fn derive_coordination_key(&self) {
        use biomeos_core::atomic_client::AtomicClient;

        let providers = self.router.get_capability_providers("crypto.sign").await;
        let Some(providers) = providers else {
            debug!("crypto.sign not routable — skipping coordination key derivation");
            return;
        };
        let Some(provider) = providers.first() else {
            debug!("crypto.sign has no providers — skipping coordination key derivation");
            return;
        };

        let socket_path = match &provider.endpoint {
            biomeos_core::TransportEndpoint::UnixSocket { path } => path.clone(),
            _ => {
                debug!("crypto.sign provider is not UDS — skipping coordination key derivation");
                return;
            }
        };

        let client = AtomicClient::unix(&socket_path)
            .with_timeout(biomeos_types::constants::timeouts::BTSP_CALL_TIMEOUT);
        let result = client
            .call_btsp(
                "crypto.derive_public_key",
                serde_json::json!({"purpose": "coordination"}),
            )
            .await
            .context("crypto.derive_public_key call failed");

        match result {
            Ok(resp) => {
                if let Some(pubkey) = resp.get("public_key").and_then(|v| v.as_str()) {
                    let mut key = self.coordination_pubkey.write().await;
                    *key = Some(pubkey.to_string());
                    info!(
                        "Coordination purpose key cached: {}…",
                        &pubkey[..std::cmp::min(16, pubkey.len())]
                    );
                } else {
                    warn!("crypto.derive_public_key response missing 'public_key' field");
                }
            }
            Err(e) => {
                warn!(
                    "Failed to derive coordination key: {e} — graph signing will require manual key"
                );
            }
        }
    }

    /// Auto-announce discovered primals whose translations exist in the
    /// TOML registry but whose method registrations are missing or stale.
    ///
    /// After auto-discovery registers capability *domains*, this method
    /// bridges the gap for primals that expose *methods* (e.g. sweetGrass
    /// with `braid.verify`, `braid.create`, etc.) by synthesizing the
    /// equivalent of `primal.announce` from the TOML translation registry.
    ///
    /// This eliminates the "sweetGrass needs manual re-announce after biomeOS
    /// restart" problem — methods are populated from the TOML as soon as the
    /// primal's socket is discovered.
    pub(crate) async fn auto_announce_from_translations(&self) {
        let capabilities = self.router.list_capabilities().await;

        // Phase 1: collect (primal_name, socket) pairs from discovered capabilities
        let mut primal_sockets: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();

        for providers in capabilities.values() {
            for provider in providers {
                let primal_name: &str = &provider.primal_name;
                if primal_sockets.contains_key(primal_name) {
                    continue;
                }
                let socket_str = match &provider.endpoint {
                    biomeos_core::TransportEndpoint::UnixSocket { path } => {
                        path.to_string_lossy().to_string()
                    }
                    biomeos_core::TransportEndpoint::TcpSocket { host, port } => {
                        format!("tcp://{}:{}", host, port)
                    }
                    _ => continue,
                };
                primal_sockets.insert(primal_name.to_string(), socket_str);
            }
        }

        if primal_sockets.is_empty() {
            return;
        }

        // Phase 2: for each discovered primal, check TOML translations and update sockets
        let mut announced = 0usize;

        for (primal_name, socket_str) in &primal_sockets {
            let mut reg = self.translation_registry.write().await;
            let toml_methods = reg.provider_capabilities(primal_name);
            if toml_methods.is_empty() {
                continue;
            }

            let sample_method = toml_methods.first().cloned().unwrap_or_default();
            let needs_update = reg
                .get_translation(&sample_method)
                .is_none_or(|t| t.socket.is_empty() || t.socket != *socket_str);

            if !needs_update {
                continue;
            }

            let mut methods_registered = 0usize;
            let methods: Vec<String> = toml_methods;

            // Collect existing actual_method names before mutating
            let method_map: Vec<(String, String)> = methods
                .iter()
                .map(|m| {
                    let actual = reg
                        .get_translation(m)
                        .map(|t| t.actual_method.clone())
                        .unwrap_or_else(|| m.clone());
                    (m.clone(), actual)
                })
                .collect();

            for (method, actual_method) in &method_map {
                let use_ribocipher = method
                    .split_once('.')
                    .map(|(domain, _)| reg.domain_requires_ribocipher(domain))
                    .unwrap_or(false);

                reg.register_translation_full(
                    method,
                    primal_name,
                    actual_method,
                    socket_str,
                    None,
                    use_ribocipher,
                );
                methods_registered += 1;
            }

            if methods_registered > 0 {
                info!(
                    "🔄 Auto-announced {} — {} methods, socket: {}",
                    primal_name, methods_registered, socket_str,
                );
                announced += 1;
            }
        }

        if announced > 0 {
            info!(
                "✅ Auto-announce: updated {} provider(s) from TOML translations",
                announced
            );
        }
    }

    pub(crate) async fn rescan_primals(&self) -> anyhow::Result<serde_json::Value> {
        let before = self.router.list_capabilities().await.len();
        self.discover_and_register_primals().await;
        self.router.reset_lazy_rescan();
        let after = self.router.list_capabilities().await.len();
        let new_caps = after.saturating_sub(before);
        Ok(serde_json::json!({
            "rescanned": true,
            "new_capabilities_registered": new_caps,
            "total_capabilities": after,
        }))
    }
}

#[cfg(test)]
#[path = "discovery_init_tests.rs"]
mod tests;
