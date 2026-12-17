// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Germination: primal registration and deployment graph storage

use anyhow::Result;
use std::path::PathBuf;
use tracing::info;

use crate::neural_graph::{Graph, GraphNode};

use super::{
    HealthConfig, LifecycleManager, LifecycleState, ManagedPrimal, PrimalMetrics,
    ResurrectionConfig,
};

impl LifecycleManager {
    /// A second announce for the same process is a refresh.
    /// A different pid is a new process and goes through incubation.
    async fn same_live_process(&self, name: &str, socket_path: &std::path::Path, pid: Option<u32>) -> bool {
        let Some(pid) = pid else {
            return false;
        };
        let primals = self.primals.read().await;
        primals.get(name).is_some_and(|existing| {
            existing.pid == Some(pid) && existing.socket_path == socket_path
        })
    }

    /// Register a primal for lifecycle management
    ///
    /// Called after germination to track the primal
    pub async fn register_primal(
        &self,
        name: impl Into<String>,
        socket_path: PathBuf,
        pid: Option<u32>,
        deployment_node: Option<GraphNode>,
    ) -> Result<()> {
        let name = name.into();
        if self.same_live_process(&name, &socket_path, pid).await {
            info!("↻ {name} re-announced the same pid and socket; state kept");
            return Ok(());
        }
        let depends_on = deployment_node
            .as_ref()
            .map(|n| n.depends_on.clone())
            .unwrap_or_default();

        let primal = ManagedPrimal {
            name: name.clone(),
            family_id: self.family_id.clone(),
            socket_path,
            pid,
            state: LifecycleState::Incubating {
                started_at: chrono::Utc::now(),
                timeout_ms: 30000,
            },
            deployment_node,
            binary_path: None,
            node_id: None,
            depends_on,
            depended_by: Vec::new(),
            boot_order_index: None,
            health_config: HealthConfig::default(),
            resurrection_config: ResurrectionConfig::default(),
            metrics: PrimalMetrics::default(),
        };

        {
            let mut primals = self.primals.write().await;
            primals.insert(name.clone(), primal);
            info!("🌱 Registered primal: {} (incubating)", name);
        } // Release write lock before calling update_dependency_graph

        // Update dependency graph (requires its own write lock)
        self.update_dependency_graph().await;

        Ok(())
    }

    /// Register a primal launched directly by NUCLEUS (binary path, no deployment graph).
    ///
    /// Unlike [`register_primal`], this stores the binary path and socket
    /// directory so the resurrection path can respawn the process without
    /// a `GraphNode`.
    pub async fn register_primal_binary(
        &self,
        name: impl Into<String>,
        socket_path: PathBuf,
        pid: Option<u32>,
        binary_path: PathBuf,
        node_id: impl Into<String>,
    ) -> Result<()> {
        let name = name.into();
        if self.same_live_process(&name, &socket_path, pid).await {
            info!("↻ {name} re-announced the same pid and socket; state kept");
            return Ok(());
        }

        let primal = ManagedPrimal {
            name: name.clone(),
            family_id: self.family_id.clone(),
            socket_path,
            pid,
            state: LifecycleState::Incubating {
                started_at: chrono::Utc::now(),
                timeout_ms: 30000,
            },
            deployment_node: None,
            binary_path: Some(binary_path),
            node_id: Some(node_id.into()),
            depends_on: Vec::new(),
            depended_by: Vec::new(),
            boot_order_index: None,
            health_config: HealthConfig::default(),
            resurrection_config: ResurrectionConfig::default(),
            metrics: PrimalMetrics::default(),
        };

        {
            let mut primals = self.primals.write().await;
            primals.insert(name.clone(), primal);
            info!("🌱 Registered primal: {} (binary-launch, supervised)", name);
        }

        self.update_dependency_graph().await;

        Ok(())
    }

    /// Set the JSON-RPC health check method for a primal
    ///
    /// Some primals use capability-namespaced health (e.g., `"health.status"`)
    /// instead of plain `"health"`. Call this after `register_primal` to override.
    pub async fn set_health_method(&self, name: &str, method: impl Into<String>) {
        let mut primals = self.primals.write().await;
        if let Some(primal) = primals.get_mut(name) {
            primal.health_config.health_method = method.into();
        }
    }

    /// Set boot_order_index for a managed primal (cellMembrane boot_order integration).
    ///
    /// Used by NUCLEUS local startup to record the position in cellMembrane's
    /// authoritative boot sequence. Shutdown reverses this order.
    pub async fn set_boot_order_index(&self, name: &str, index: u32) {
        let mut primals = self.primals.write().await;
        if let Some(primal) = primals.get_mut(name) {
            primal.boot_order_index = Some(index);
        }
    }

    /// Store deployment graph for resurrection
    pub async fn store_deployment_graph(&self, graph_id: impl Into<String>, graph: Graph) {
        let graph_id = graph_id.into();
        let mut graphs = self.deployment_graphs.write().await;
        graphs.insert(graph_id.clone(), graph);
        info!(
            "📋 Stored deployment graph: {} (for resurrection)",
            graph_id
        );
    }
}
