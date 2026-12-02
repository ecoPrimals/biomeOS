// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Resurrection: restart degraded/dead primals from deployment graph

use anyhow::Result;
use std::collections::HashMap;
use std::time::Duration;
use tracing::{info, warn};

use crate::executor::context::ExecutionContext;
use crate::executor::primal_spawner;
use crate::neural_graph::GraphNode;

use super::{ApoptosisReason, LifecycleManager, LifecycleState};

impl LifecycleManager {
    /// Attempt to resurrect a degraded/dead primal
    pub(crate) async fn attempt_resurrection(&self, name: &str) -> Result<()> {
        let mut primals = self.primals.write().await;
        let primal = primals
            .get_mut(name)
            .ok_or_else(|| anyhow::anyhow!("Primal not found: {name}"))?;

        // Check if resurrection is enabled
        if !primal.resurrection_config.enabled {
            warn!("⚠️ Resurrection disabled for {}", name);
            return Ok(());
        }

        // Get resurrection attempt count
        let attempts = match &primal.state {
            LifecycleState::Degraded {
                resurrection_attempts,
                ..
            } => *resurrection_attempts,
            LifecycleState::Dead { .. } => 0,
            _ => return Ok(()), // Not in a state that needs resurrection
        };

        // Check max attempts
        if attempts >= primal.resurrection_config.max_attempts {
            tracing::error!("💀 {} resurrection exhausted ({} attempts)", name, attempts);
            primal.state = LifecycleState::Apoptosis {
                reason: ApoptosisReason::ResurrectionExhausted,
                started_at: chrono::Utc::now(),
            };
            return Ok(());
        }

        // Calculate backoff delay
        let delay = std::cmp::min(
            primal.resurrection_config.base_delay * 2u32.pow(attempts),
            primal.resurrection_config.max_delay,
        );

        info!(
            "🔄 Resurrecting {} (attempt {}/{}, delay: {:?})",
            name,
            attempts + 1,
            primal.resurrection_config.max_attempts,
            delay
        );

        // Get resurrection context
        let deployment_node = primal.deployment_node.clone();
        let binary_path = primal.binary_path.clone();
        let node_id = primal.node_id.clone();
        let socket_path = primal.socket_path.clone();

        // Update state
        if let LifecycleState::Degraded {
            resurrection_attempts,
            ..
        } = &mut primal.state
        {
            *resurrection_attempts = attempts + 1;
        }

        primal.metrics.resurrection_count += 1;
        primal.metrics.last_resurrection_at = Some(chrono::Utc::now());

        let has_pid = primal.pid.is_some();

        // Drop lock before async operations
        drop(primals);

        // Wait backoff delay
        tokio::time::sleep(delay).await;

        // Kill old process if still running
        let killed = self.kill_primal_process(name).await?;

        // Only remove socket if biomeOS owns this process (has PID) and
        // confirmed the kill. Never unlink a socket biomeOS didn't create.
        if has_pid && killed && socket_path.exists() {
            tokio::fs::remove_file(&socket_path).await.ok();
        }

        // Respawn: prefer deployment node, fall back to binary path
        if let Some(node) = deployment_node {
            self.respawn_primal(name, &node).await?;
        } else if let Some(binary) = binary_path {
            self.respawn_primal_binary(name, &binary, &socket_path, node_id.as_deref())
                .await?;
        } else {
            warn!(
                "⚠️ No deployment node or binary path for {} - cannot resurrect",
                name
            );
        }

        Ok(())
    }

    /// Kill primal process. Returns `true` if a process was actually terminated.
    pub(crate) async fn kill_primal_process(&self, name: &str) -> Result<bool> {
        let primals = self.primals.read().await;
        if let Some(primal) = primals.get(name) {
            if let Some(pid) = primal.pid {
                info!("🔪 Killing {} (PID: {})", name, pid);

                #[cfg(unix)]
                {
                    use rustix::process::{Pid, Signal, kill_process, test_kill_process};

                    let pid_i32 = i32::try_from(pid).unwrap_or(-1);
                    if let Some(rustix_pid) = Pid::from_raw(pid_i32) {
                        // Check if process is alive first
                        if test_kill_process(rustix_pid).is_err() {
                            return Ok(true); // Already dead
                        }

                        // Try graceful SIGTERM
                        if kill_process(rustix_pid, Signal::TERM).is_ok() {
                            for _ in 0..50 {
                                tokio::time::sleep(Duration::from_millis(100)).await;
                                if test_kill_process(rustix_pid).is_err() {
                                    return Ok(true);
                                }
                            }

                            warn!("⚠️ {} didn't terminate gracefully, sending SIGKILL", name);
                            let _ = kill_process(rustix_pid, Signal::KILL);
                            return Ok(true);
                        }
                    }
                }

                #[cfg(windows)]
                {
                    // /T takes the child tree with it; without a kill here every
                    // resurrection leaks the previous process.
                    let status = tokio::process::Command::new("taskkill")
                        .args(["/PID", &pid.to_string(), "/T", "/F"])
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .await;
                    return Ok(status.is_ok_and(|s| s.success()));
                }

                #[cfg(not(any(unix, windows)))]
                {
                    let _ = pid;
                }
            }
        }
        Ok(false)
    }

    /// Respawn a NUCLEUS-launched primal from its binary path.
    ///
    /// This mirrors the startup path in `nucleus_procs::start_primal`:
    /// remove old socket, build command, spawn, wait for socket, update PID.
    async fn respawn_primal_binary(
        &self,
        name: &str,
        binary: &std::path::Path,
        socket_path: &std::path::Path,
        node_id: Option<&str>,
    ) -> Result<()> {
        info!("🔄 Respawning {} from binary: {}", name, binary.display());

        let socket_dir = socket_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("/tmp"));

        // Build command: <binary> server --socket <path>
        let mut cmd = tokio::process::Command::new(binary);
        cmd.arg("server")
            .arg("--socket")
            .arg(socket_path)
            .env("FAMILY_ID", &self.family_id)
            .env(
                biomeos_types::defaults::env_vars::socket_env_key(name),
                socket_path,
            )
            .env(
                biomeos_types::env_config::vars::SOCKET_DIR,
                socket_dir.as_os_str(),
            );

        if let Some(nid) = node_id {
            cmd.env("NODE_ID", nid);
        }

        // Redirect output to logs
        let logs_dir = socket_dir.join("logs");
        tokio::fs::create_dir_all(&logs_dir).await.ok();

        let stdout_stdio = std::fs::File::create(logs_dir.join(format!("{name}.stdout.log")))
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null());
        let stderr_stdio = std::fs::File::create(logs_dir.join(format!("{name}.stderr.log")))
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null());

        cmd.stdout(stdout_stdio)
            .stderr(stderr_stdio)
            .stdin(std::process::Stdio::null());

        let mut child = cmd.spawn()?;
        let pid = child.id();

        // Write PID file
        if let Some(p) = pid {
            let pid_path = socket_dir.join(format!("{name}-{}.pid", self.family_id));
            tokio::fs::write(&pid_path, p.to_string()).await.ok();
        }

        // Wait for socket to appear (up to 10s)
        for _ in 0..100 {
            if socket_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        // Update managed primal state
        let mut primals = self.primals.write().await;
        if let Some(primal) = primals.get_mut(name) {
            primal.pid = pid;
            primal.state = LifecycleState::Incubating {
                started_at: chrono::Utc::now(),
                timeout_ms: 30000,
            };
            primal.metrics.health_failures = 0;
        }

        // Reap child in background to prevent zombie accumulation
        let reap_name = name.to_string();
        tokio::spawn(async move {
            match child.wait().await {
                Ok(status) if !status.success() => {
                    warn!("[{reap_name}] exited with {status}");
                }
                Err(e) => {
                    tracing::debug!("[{reap_name}] wait failed: {e}");
                }
                _ => {}
            }
        });

        info!("✅ {} respawned from binary (PID: {:?})", name, pid);

        Ok(())
    }

    /// Respawn a primal from its deployment node
    async fn respawn_primal(&self, name: &str, node: &GraphNode) -> Result<()> {
        info!("🌱 Respawning {} from deployment node", name);

        // Create execution context
        let mut env = HashMap::new();
        env.insert("FAMILY_ID".to_string(), self.family_id.clone());

        let context = ExecutionContext::new(env).with_nucleation(self.nucleation.clone());

        // Get operation mode
        let mode = node
            .operation
            .as_ref()
            .and_then(|op| op.params.get("mode"))
            .and_then(|v| v.as_str())
            .unwrap_or("server");

        let (child, tcp_port) =
            primal_spawner::spawn_primal_process(name, mode, &context, node).await?;

        let pid = child.id();

        // Wait for the primal to be ready, then register capabilities
        let socket_path = context.get_socket_path(name).await;
        if let Some(port) = tcp_port {
            let _ = primal_spawner::wait_for_tcp_port(port, 300).await;
        } else {
            let _ = primal_spawner::wait_for_socket(&socket_path, 300).await;
        }
        if let Some(ref router) = context.neural_router {
            let socket = std::path::PathBuf::from(&socket_path);
            router
                .register_spawned_primal(name, Some(&socket), tcp_port)
                .await;
        }

        let mut primals = self.primals.write().await;
        if let Some(primal) = primals.get_mut(name) {
            primal.pid = pid;
            primal.state = LifecycleState::Incubating {
                started_at: chrono::Utc::now(),
                timeout_ms: 30000,
            };
            primal.metrics.health_failures = 0;
        }

        // Relay output streams
        primal_spawner::relay_output_streams(child, name.to_string());

        info!("✅ {} respawned (PID: {:?})", name, pid);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle_manager::{
        HealthConfig, ManagedPrimal, PrimalMetrics, ResurrectionConfig,
    };
    use std::path::PathBuf;
    use std::time::Duration;

    fn test_managed_primal(name: &str, state: LifecycleState) -> ManagedPrimal {
        ManagedPrimal {
            name: name.to_string(),
            family_id: "test-family".to_string(),
            socket_path: PathBuf::from(format!("/tmp/test-{name}.sock")),
            pid: None,
            state,
            deployment_node: None,
            binary_path: None,
            node_id: None,
            depends_on: vec![],
            depended_by: vec![],
            boot_order_index: None,
            health_config: HealthConfig::default(),
            resurrection_config: ResurrectionConfig::default(),
            metrics: PrimalMetrics::default(),
        }
    }

    #[tokio::test]
    async fn test_attempt_resurrection_nonexistent_primal() {
        let manager = LifecycleManager::new("test-family");
        let result = manager.attempt_resurrection("nonexistent").await;
        assert!(result.is_err(), "Expected error for nonexistent primal");
        assert!(
            result.unwrap_err().to_string().contains("not found"),
            "Error should mention primal not found"
        );
    }

    #[tokio::test]
    async fn test_attempt_resurrection_disabled() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            let mut primal = test_managed_primal(
                "disabled-primal",
                LifecycleState::Degraded {
                    since: chrono::Utc::now(),
                    reason: "test".to_string(),
                    resurrection_attempts: 0,
                },
            );
            primal.resurrection_config.enabled = false;
            primals.insert("disabled-primal".to_string(), primal);
        }

        let result = manager.attempt_resurrection("disabled-primal").await;
        result.expect("should succeed (no-op when disabled)");

        let status = manager.get_status().await;
        assert!(
            matches!(
                status.get("disabled-primal"),
                Some(LifecycleState::Degraded { .. })
            ),
            "State should remain Degraded when resurrection disabled"
        );
    }

    #[tokio::test]
    async fn test_attempt_resurrection_skips_non_degraded() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            primals.insert(
                "active-primal".to_string(),
                test_managed_primal(
                    "active-primal",
                    LifecycleState::Active {
                        since: chrono::Utc::now(),
                        last_health_check: chrono::Utc::now(),
                    },
                ),
            );
            primals.insert(
                "incubating-primal".to_string(),
                test_managed_primal(
                    "incubating-primal",
                    LifecycleState::Incubating {
                        started_at: chrono::Utc::now(),
                        timeout_ms: 30000,
                    },
                ),
            );
        }

        for name in &["active-primal", "incubating-primal"] {
            let result = manager.attempt_resurrection(name).await;
            result.expect("should succeed (no-op for non-degraded)");
        }
    }

    #[tokio::test]
    async fn test_attempt_resurrection_max_attempts_exhausted() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            let mut primal = test_managed_primal(
                "exhausted-primal",
                LifecycleState::Degraded {
                    since: chrono::Utc::now(),
                    reason: "test".to_string(),
                    resurrection_attempts: 5,
                },
            );
            primal.resurrection_config.max_attempts = 5;
            primals.insert("exhausted-primal".to_string(), primal);
        }

        let result = manager.attempt_resurrection("exhausted-primal").await;
        result.expect("should succeed (transitions to Apoptosis)");

        let status = manager.get_status().await;
        assert!(
            matches!(
                status.get("exhausted-primal"),
                Some(LifecycleState::Apoptosis {
                    reason: ApoptosisReason::ResurrectionExhausted,
                    ..
                })
            ),
            "Should transition to Apoptosis when max attempts exhausted"
        );
    }

    #[tokio::test]
    async fn test_attempt_resurrection_no_deployment_node() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            let mut primal = test_managed_primal(
                "no-node-primal",
                LifecycleState::Degraded {
                    since: chrono::Utc::now(),
                    reason: "test".to_string(),
                    resurrection_attempts: 0,
                },
            );
            primal.resurrection_config.base_delay = Duration::from_millis(1);
            primal.resurrection_config.max_delay = Duration::from_millis(10);
            primals.insert("no-node-primal".to_string(), primal);
        }

        let result = manager.attempt_resurrection("no-node-primal").await;
        result.expect("should succeed (warns but no failure)");

        let info = manager.get_primal_info("no-node-primal").await.unwrap();
        assert_eq!(
            info.metrics.resurrection_count, 1,
            "Should increment resurrection count even when no deployment node"
        );
    }

    #[tokio::test]
    async fn test_attempt_resurrection_with_binary_path() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            let mut primal = test_managed_primal(
                "binary-primal",
                LifecycleState::Degraded {
                    since: chrono::Utc::now(),
                    reason: "test crash".to_string(),
                    resurrection_attempts: 0,
                },
            );
            primal.resurrection_config.base_delay = Duration::from_millis(1);
            primal.resurrection_config.max_delay = Duration::from_millis(10);
            // Set a binary path (sleep is always available)
            primal.binary_path = Some(PathBuf::from("/bin/sleep"));
            primal.node_id = Some("test-node".to_string());
            primals.insert("binary-primal".to_string(), primal);
        }

        let result = manager.attempt_resurrection("binary-primal").await;
        // Will attempt to spawn `/bin/sleep server --socket <path>`, which will
        // fail quickly (sleep doesn't accept those args) — but the resurrection
        // infrastructure should handle it without panicking.
        result.expect("resurrection should not panic on spawn failure or quick exit");

        let info = manager.get_primal_info("binary-primal").await.unwrap();
        assert_eq!(
            info.metrics.resurrection_count, 1,
            "Should increment resurrection count for binary resurrection attempt"
        );
    }

    #[tokio::test]
    async fn test_kill_primal_process_no_primal() {
        let manager = LifecycleManager::new("test-family");
        let result = manager.kill_primal_process("nonexistent").await;
        result.expect("should succeed (no-op)");
    }

    #[tokio::test]
    async fn test_kill_primal_process_no_pid() {
        let manager = LifecycleManager::new("test-family");
        {
            let mut primals = manager.primals.write().await;
            primals.insert(
                "no-pid-primal".to_string(),
                test_managed_primal(
                    "no-pid-primal",
                    LifecycleState::Degraded {
                        since: chrono::Utc::now(),
                        reason: "test".to_string(),
                        resurrection_attempts: 0,
                    },
                ),
            );
        }

        let result = manager.kill_primal_process("no-pid-primal").await;
        result.expect("should succeed (no-op when no pid)");
    }

    #[test]
    fn test_backoff_delay_calculation() {
        let base = Duration::from_secs(2);
        let max = Duration::from_secs(60);

        assert_eq!(
            std::cmp::min(base * 2u32.pow(0), max),
            Duration::from_secs(2)
        );
        assert_eq!(
            std::cmp::min(base * 2u32.pow(1), max),
            Duration::from_secs(4)
        );
        assert_eq!(
            std::cmp::min(base * 2u32.pow(2), max),
            Duration::from_secs(8)
        );
        assert_eq!(
            std::cmp::min(base * 2u32.pow(10), max),
            Duration::from_secs(60)
        );
    }
}
