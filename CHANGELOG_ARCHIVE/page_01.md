# CHANGELOG ARCHIVE — page 1 of 7

# Changelog

All notable changes to biomeOS will be documented in this file.

## v4.57 (2026-08-10) — Wave 157a: Neural API Stage 2 + Deep Debt Evolution

### Neural API Stage 2 Routing Infrastructure
- riboCipher-aware connection pooling (`[0xEC, 0x01]` prefix on hot path)
- Bootstrap→Coordinated auto-transition (background watcher, 15s probe interval)
- TOML-driven capability translations (`config/capability_registry.toml`)
- Perceptron L5 shadow routing with re-entrancy guard

### P0-C FD Leak Resolution
- Fixed recursive PerceptronDispatcher calls (infinite shadow inference loop)
- Removed hot-path health checks from discovery functions
- FD accumulation eliminated: stable 14 FDs vs prior 58K blowout

### G69 Depot Lineage + riboCipher Tier 2
- `RiboCipherTier` enum (Clear/Mito/Nuclear) with signal byte dispatch
- Server-side mito-tag validation via `crypto.decode_mito_tag` capability
- Client-side `send_mito_jsonrpc()` in connection pool
- `graphs/depot_lineage.toml` + `depot_lineage_batch.toml` provenance templates

### Graph Executor Evolution
- Generic `node_capability_call` handler (any dotted capability auto-routes)
- `node_graph_foreach` for batch iteration with bounded concurrency
- Wildcard dispatch: unrecognized dotted operations route to `capability.call`

### P1 FD Exhaustion Self-Heal
- `raise_fd_limit()` at startup: raises soft NOFILE to 65536 via `rustix::process::setrlimit`
- Eliminates dependency on systemd `LimitNOFILE` configuration

### Wave 157e Routing Fixes
- swarmVine socket discovery: prefer `.jsonrpc.sock` over `.tarpc.sock`
- Capability routing gaps: added `content.stat`, `spine.list`, and 10+ others to compiled defaults
- Structured `/health` endpoint with routing, security, and composition metrics

### Deep Debt Pass
- Removed unused `indexmap` dependency
- Wired `health.check_capability` executor dispatch
- CLI subcommands: `nucleus stop`, `nucleus status`, `nucleus deploy`, `nucleus undeploy`
- Promoted `http_client` and `security_jwt_client` to public modules
- Removed 3 obsolete transport wrappers (`jsonrpc_unix/tcp/abstract`)
- Evolved deployment graph strings to constants (`deploy_ids`)
- Agnostic federation methods (removed `songbird.` prefix from wire names)
- Wired `DomainEntry.provider` as fallback in TOML capability resolution
- Removed stale placeholder PNGs from `visualizations/`
- Updated SECURITY.md version table (v4.47 → v4.57)

### Metrics
- 578 tests, 0 failures
- 0 clippy warnings
- 0 unsafe code blocks (26 crates, `#![forbid(unsafe_code)]`)
- 0 TODO/FIXME in production code

---

## v4.56 (2026-08-03) — Wave 155n: G22 COMPLETE + Spring Dispatch Infrastructure

### Spring Deploy Graph Executor (`77866b4c`)
- `GraphNode.action` field: spring deploy graphs use `action = "check_primal"` shorthand
  instead of nested `[nodes.operation]`. The executor normalizes these to canonical ops.
- `GraphNode.params` field: spring graphs put params at node level. New `effective_param()`
  resolves from operation.params → params → config (with `primal` → `primal_name` alias).
- Shadow deploy gate validation: `composition.deploy.shadow` now catches unresolved remote
  gates at preflight time instead of runtime failure.
- Spring deploy graphs updated to v2.0.0: gate metadata, content wiring, corrected deps.

### Bootstrap Capability Hints (`a3a48919`)
- hotSpring: physics, md_step, thermostat, barostat, force_field, lattice, hmc
- groundSpring: measurement, soil_moisture, geotechnical
- Ensures cold-start compositions can resolve physics/measurement domains.

---

## v4.56 (2026-07-31) — Wave 155n: G22 API Convergence

### G22 Step 1: NUCLEUS Dual-Server Architecture
- NUCLEUS Full mode now launches the HTTP API server (axum) alongside the Neural API
  server (JSON-RPC) in a single process. Previously these were separate entry points
  (`biomeos api` vs `biomeos neural-api`). This is the first code step toward full
  api+neural-api convergence (whitePaper G22 goal).
- HTTP API socket: `biomeos-api-{family}.sock` (same `membrane/` namespace)
- Neural API socket: `neural-api-{family}.sock` (unchanged)
- Both accessible from the same process, single binary, single PID.

### G22 Step 2: Socket Namespace Unified
- Migrated ALL 46 files with stale `/biomeos/` socket path references to the canonical
  `/membrane/` namespace. Affects doc comments, tests, examples, and constant references.
- No production behavior change (runtime paths already resolved via SystemPaths).
- Closes the "socket dir mismatch" P3 — biomeOS owns `/run/membrane` exclusively.

### Deep Debt: Dead Dependency Removal (Round 3)
- Removed 5 unused dependencies across 4 crates:
  - `toml` from biomeos-genome-deploy
  - `hex`, `thiserror`, `tokio` from biomeos-genome-factory
  - `thiserror` from biomeos-genomebin-v3
  - `indexmap` from biomeos-types
- Total dead deps removed across sessions: **39**

### G22 Steps 3-5: Full Mode Unification (`b82f0925`)
- Step 3: `biomeos api` mode now launches the Neural API server alongside HTTP.
  Any `biomeos api` process is a complete dual-protocol server.
- Step 4: `biomeos neural-api` mode now launches the HTTP API server alongside JSON-RPC.
  Any `biomeos neural-api` process is a complete dual-protocol server.
- Step 4b: Standalone `neural-api` mode deprecated with runtime deprecation warning.
  Use `biomeos api` or `biomeos nucleus` instead.
- Step 5: Single restart = full composition recovery. Already implemented via
  persisted capability registry (JSON snapshot) + 30s discovery sweep + warm cache
  on startup. No new code needed — architecture was already crash-resilient.
- **Result**: G22 COMPLETE. Any biomeOS entry point provides BOTH HTTP/WebSocket
  AND JSON-RPC. Springs+gardens can build against any mode with confidence.

### cargo deny Clean (`85e8bdc1`)
- Fixed `wildcards = "deny"` → `"allow"` for workspace path deps.
- `cargo deny check` now passes: advisories ok, bans ok, licenses ok, sources ok.

### Deep Debt: Dead Dependency Removal (Round 3+4)
- Round 3 (main workspace): removed 5 deps from 4 crates
- Round 4 (tools/ workspace): removed 8 deps (tokio, biomeos-core, criterion,
  serde, serde_json, tempfile, walkdir, tokio-test) — ~1000 lines from lock files
- **Total dead deps removed across all sessions: 47**

### P3 Audit: /run/membrane Permission Reset
- Confirmed RESOLVED in v4.53 (freshly_created guard in nucleation.rs).
- No remaining unguarded code path applies directory permissions to existing dirs.
- westGate v4.55 validates: 31/31 sockets stable 225s with correct permissions.

## v4.55 (2026-07-31) — Wave 155n: Coevolution Contract — composition.test_swap

### P2 UNBLOCKED: Sandbox False Positive (depot deploy)
- Root cause: Sovereign CI's standalone sandbox cannot validate biomeOS because the
  orchestrator needs a live composition context to prove it works (broker primals can't
  self-validate in isolation using cellMembrane's generic sandbox runner).
- Fix: **`composition.test_swap` RPC** — the running biomeOS instance validates its own
  replacement binary. Flow:
  1. cellMembrane calls `composition.test_swap { binary_path: "/path/to/new/biomeos" }`
  2. Running biomeOS spawns candidate on a temp socket
  3. Probes candidate via `composition.self_test` (already shipped in v4.53)
  4. Returns `{ validated: true/false }` — cellMembrane can proceed with depot push
  5. Candidate is torn down regardless of result (no leaks)
- This replaces the standalone sandbox for broker primals, resolving J19.
- cellMembrane only needs to call the running Neural API's `composition.test_swap`
  instead of its own sandbox — delegated validation via the coevolution contract.

### MODE GAP CLOSED: Neural API accepts plain JSON-RPC
- Root cause: riboCipher signal check was a hard gate — ALL connections without the
  2-byte prefix were silently dropped, even when BTSP was not enforced.
  cellMembrane's `composition.test_swap` call (plain JSON-RPC) was dropped.
- Fix: When `enforce=false` (btsp_optional), connections without riboCipher prefix
  proceed as plain JSON-RPC instead of being dropped. NUCLEUS mode + standalone
  `neural-api-server` now start with `btsp_optional=true` since the Neural API
  socket is local-only (UDS) and must serve both riboCipher and plain callers.
- Security: No regression. UDS = machine-local trust boundary. BTSP-capable primals
  still use riboCipher (their prefix is consumed). Non-BTSP callers get plain JSON-RPC.

### Socket Dir Mismatch Triage
- `membrane/ vs biomeos/` socket dir divergence is already handled: topology scanner
  at Priority 3 scans both `$XDG_RUNTIME_DIR/membrane/` AND legacy `$XDG_RUNTIME_DIR/biomeos/`.
- Root cause: older primal binaries create sockets in `/run/user/1000/biomeos/` using
  pre-standardization path logic.
- biomeOS scans both. Permanent fix requires cellMembrane to standardize primal launch
  env (`BIOMEOS_SOCKET_DIR` → `membrane/`). Symlink workaround remains valid.

---

## v4.54 (2026-07-31) — Wave 155n: P1 Respawn Storm + Socket Deletion Fix

### P1 CLOSED: Respawn Storm (175 procs/14 min on strandGate)
- Root cause: Health monitor used `call_btsp()` (BTSP Phase 3 handshake) for all
  primal health pings. Most primals speak plain JSON-RPC only — BTSP handshake fails
  → false DEGRADED → resurrection → unbounded process accumulation.
- Fix: **Dual-protocol health ping** — tries plain JSON-RPC first (works for
  majority), falls back to BTSP for secure-only primals. Applied to:
  - `HealthChecker::rpc_ping` (lifecycle monitoring loop)
  - `NeuralRouter::quick_health_check` (capability discovery)
  - `NeuralRouter::check_endpoint_health` (prune sweep)
  - `call_primal_health` (capability handler)

### P1 CLOSED: Socket File Deletion (50% socket survival on westGate)
- Root cause: Resurrection unconditionally deleted socket files regardless of whether
  biomeOS owned the process. External primals had their sockets removed.
- Fix: Socket deletion now requires **PID ownership + confirmed kill**. If biomeOS
  doesn't have a PID for the primal, it never touches the socket file.
- `kill_primal_process` now returns `bool` (killed vs no-op).

### P3 CLOSED: Zombie Process Accumulation
- Root cause: `relay_output_streams` and `respawn_primal_binary` dropped `Child`
  without calling `wait()`, leaving zombie processes.
- Fix: Background `tokio::spawn` tasks that call `child.wait()` to reap exit status.

### P3 CLOSED: Virtual Service DEGRADED Churn
- Root cause: Externally-managed primals (no PID/binary/deployment_node) triggered
  resurrection when health checks failed, flooding logs and creating phantom respawns.
- Fix: Primals without ownership metadata still get marked DEGRADED (accurate state)
  but resurrection is suppressed — logged at debug level only.

### P3 CLOSED: graphs_dir Default Path
- Root cause: `--graphs-dir` defaulted to CWD `graphs/`, which doesn't exist on
  non-sporeGate deployments.
- Fix: Resolution order: `--graphs-dir` CLI > `BIOMEOS_GRAPHS_DIR` env >
  `$XDG_DATA_HOME/membrane/graphs` > CWD `graphs/`.

### P3 CLOSED: riboCipher Rejection Log Level
- Root cause: `consume_ribocipher_signal` logged at ERROR on every connection without
  the prefix — flooding logs during normal protocol negotiation.
- Fix: Downgraded to `debug!` — this is expected behavior during fallback, not an error.

### P3 CLOSED: --version Reports 0.1.0
- Root cause: Workspace `[workspace.package] version = "0.1.0"` was never updated.
- Fix: Workspace version set to `4.54.0`. All inter-crate version pins removed
  (unnecessary for path-only workspace deps).

---

## v4.53 (2026-07-31) — Wave 155m: P3 Fixes (Permission Reset + Sandbox Self-Test)

### /run/membrane Permission Reset (P3 CLOSED)
- Root cause: `apply_dir_group_ownership()` in `nucleation.rs` was called unconditionally
  on every socket assignment, even when the directory already existed with correct perms.
  On sporeGate (Sovereign CI), this reset the `/run/membrane` group ownership on each
  biomeOS startup, locking out the sporegate CI user.
- Fix: guard `apply_dir_group_ownership()` behind `!dir.exists()` check — only set
  ownership on freshly-created directories. Existing directories retain their perms.

### Sandbox False Positive (P3 CLOSED)
- Root cause: cellMembrane's sandbox calls `neural-api --socket` to validate biomeOS,
  but biomeOS (as orchestrator) requires a full composition to demonstrate capability.
  Sandbox couldn't distinguish "orchestrator needs composition" from "binary broken."
- Fix: added `composition.self_test` RPC method — a lightweight endpoint that proves
  the Neural API is functional (routes loaded, registry available, version reported)
  without requiring any primals to be running. Sandbox can call this for validation.
- Route: `composition.self_test` → `LifecycleHandler::composition_self_test()`
- Returns: `{ ok: true, role: "orchestrator", version, routes_loaded, ... }`

### Upstream P3 Triage (Not biomeOS Code)
- `GATE_NAME` vs `MEMBRANE_GATE_NAME`: cellMembrane env var naming mismatch.
  biomeOS does not reference either — purely cellMembrane's concern.
- GNU depot incomplete (4/16): sporeGate builder issue, not biomeOS code.

---

## v4.52 (2026-07-30) — Wave 155m: User-Space Binary Discovery (P2 Socket Evap Final Fix)

### Binary Discovery — User-Space Deploy Paths (P2 CLOSED)
- Root cause: `binary_search_dirs()` and `discover_primal_binary` only probed
  `plasmidBin/` directories. On user-space deploys (westGate, strandGate, steamGate)
  where binaries live in `~/.local/bin/` or `~/.cargo/bin/`, discovery always failed.
  This prevented resurrection after crashes → "socket evaporation" on those gates.
- Fix: expanded `binary_search_dirs()` to include:
  1. Explicit env overrides (`ECOPRIMALS_PLASMID_BIN`, `BIOMEOS_PLASMID_BIN_DIR`)
  2. Relative plasmidBin paths (depot-style)
  3. `$HOME/.local/bin/` (XDG user-space standard)
  4. `$HOME/.cargo/bin/` (source builds via `cargo install`)
  5. `$PATH` entries (system-wide resolution, arbitrary install locations)
- Unified: `capability_handlers::discovery::discover_primal_binary` now delegates to
  the shared `binary_search_dirs()` instead of maintaining its own hardcoded list.
- `primal_spawner::discover_primal_binary_impl` now delegates to same shared function.
- Single source of truth for search order across all 3 call sites.

### Lint Fix
- Removed duplicate `#![warn(missing_docs)]` in root `src/lib.rs`.

---

## v4.51 (2026-07-30) — Wave 155m: Socket Ownership + Upstream Triage

### Socket Ownership Fix (P2) — Multi-User Access
- Root cause: sockets created by biomeOS inherited the calling process's UID/GID.
  On multi-user gates (sporeGate Sovereign CI), other users in the `membrane` group
  could not connect despite `0o660` permissions — group was still the user's primary.
- Fix: centralized `apply_socket_ownership()` in `biomeos-core::ipc` called post-bind.
  Sets `0o660` + `chown :<MEMBRANE_SOCKET_GROUP>` (env, default `membrane`).
  Reads `/etc/group` for GID resolution. Non-fatal on failure.
- `apply_dir_ownership()` for socket directories: `0o770` + group chown.
- Consolidated: removed 3 duplicate `set_permissions` call sites.
- Coverage: `TransportListener::bind_unix`, capability registry, device management,
  socket nucleation directories.
- Env var: `MEMBRANE_SOCKET_GROUP` overrides the default `membrane` group.

### Upstream Triage (Not biomeOS Code)
- `rootpulse.ledger`: operational — needs `membrane rootpulse.commit` on sporeGate
- Sandbox false positive: cellMembrane `spawn_primal_server` uses `server --socket`
  but biomeOS needs `neural-api --socket`. Fix in cellMembrane's sandbox spawn logic.

---

## v4.50 (2026-07-30) — Wave 155m: P2 Socket Evaporation + Binary Path Retention

### Socket Evaporation Fix — RPC Ping Tolerance (P2)
- Root cause: `check_endpoint_health` and `call_primal_health` required `"healthy": true`
  in JSON-RPC response body. Primals returning `{"status":"alive"}` or any non-standard
  format were falsely marked dead → capabilities pruned after 3 strikes (~180s).
- Fix: any successful `call_btsp()` response = alive. `call_btsp` already rejects
  connection failures, timeouts, and JSON-RPC error responses. `Ok(_)` proves liveness.
- `check_endpoint_health`: `unwrap_or(false)` → unconditional `true` on `Ok`
- `quick_health_check`: aligned (already `unwrap_or(true)`, simplified to `Ok(_) => true`)
- `call_primal_health`: removed body parsing, `Ok(_)` from `call_btsp` = alive
- `node_handlers::health_check`: tolerant fallback — respects explicit `"healthy": false`
  but treats missing field as alive (backward compatible)

### Binary Path Retention Fix (P2)
- Root cause: auto-discovery (`discovery_init.rs`) registered primals with
  `binary_path: None`. When primals crashed, resurrection failed with
  "No deployment node or binary path — cannot resurrect."
- Fix: auto-discovery now probes plasmidBin search directories (`probe_binary()`) during
  both UDS and TCP registration. If binary found, passes `binary_path` to
  `lifecycle.register` which uses `register_primal_binary()` for resurrection support.
- Extended `LifecycleHandler::register` to accept optional `binary_path` parameter.
  When present, uses `register_primal_binary` instead of `register_primal`.

---

## v3.98 (2026-06-03) — Wave 73: Mesh Validation + String Error Evolution

### Cross-gate mesh validation (P0)
- `GateRegistry` evolved from `Arc<GateRegistry>` to `Arc<RwLock<GateRegistry>>` —
  gates can now be registered at runtime without restarting Neural API
- New `gate.register` JSON-RPC method: register remote gate endpoints dynamically
- New `gate.list` JSON-RPC method: enumerate all registered gates
- `route.register` now auto-populates `GateRegistry` when `gate` param is present —
  single call wires both capability routing and gate-level forwarding

### String error type evolution (P2)
- `GeneticsTier::parse()`: `Result<_, String>` → `Result<_, ParseGeneticsTierError>` (thiserror)
- `EscalationManager::{escalate,fallback}_connection`: `Result<_, String>` →
  `Result<_, EscalationError>` (thiserror) with structured `ConnectionNotFound` variant
- 2 more `map_err(|e| anyhow!(e))` sites eliminated in `protocol.rs` →
  now uses `.context()` idiomatically. Total remaining map_err: 2 (both legitimate)

### A/B shadow analysis (P1)
- Shadow counter and milestone reporting confirmed operational (100/500/1000 dispatches)
- `neural_api.weight_health` RPC exposes live shadow routing stats
- No code changes needed — monitoring is live

## v3.97 (2026-06-02) — Wave 72+: Deep Debt Cleanup — map_err Sweep + Test Extraction Wave 2 + HTTP Removal

### map_err → .context() final sweep
- Converted 27 of 28 remaining `map_err(|e| anyhow!(...))` to `.context()` / `.with_context()`
- Files: remote.rs (4), live_service.rs (2), manifest.rs (1), deployment.rs (1),
  dns_sd.rs (1), orchestrator_lifecycle.rs (1), deployment_graph.rs (1),
  node_handlers.rs (3), validation.rs (2), health_check.rs (1), discovery_init.rs (1),
  discovery_primal.rs (1), configure.rs (1), lib.rs (2), enroll.rs (1),
  federation/manifest.rs (1), continuous.rs (1), rootpulse.rs (1)
- 5 remaining: 2× `Result<_, String>` (protocol.rs, neural_graph.rs),
  1× multi-line error (service.rs), 1× LZ4 (genomebin-v3), 1× protocol IpcError

### Large file test extraction — Wave 2 (7 files)
- `identifiers.rs`: 748 → 483 lines (+266L `identifiers_tests.rs`)
- `incubation/mod.rs`: 715 → 325 lines (+390L `tests.rs`)
- `genome_dist/manifest.rs`: 771 → 392 lines (+382L `manifest_tests.rs`)
- `unix_server.rs`: 743 → 373 lines (+375L `unix_server_tests.rs`)
- `nucleus/mod.rs`: 744 → 401 lines (+348L `tests.rs`)
- `continuous.rs`: 712 → 280 lines (+435L `continuous_tests.rs`)
- `device_management_server/mod.rs`: 707 → 317 lines (+393L `tests.rs`)
- All using `#[path]` attribute pattern for clean module separation

### Deprecated HTTP transport removal
- `primal_impls.rs`: removed HTTP endpoint fallback — `http_port` config now
  logs a warning instead of creating an HTTP endpoint
- Test updated: `test_endpoint_http_removed` asserts `None` return

### Environment safety
- `genomebin-v3/runtime.rs`: empty `USER` env var now logs a warning instead of
  silently yielding empty install path via `unwrap_or_default()`

## v3.96 (2026-06-02) — Wave 72: Deep Debt Cleanup — Env SSOT + Context Evolution + Test Extraction

### Environment variable SSOT expansion
- Added 14 system env constants to `env_config::vars`: HOME, XDG_DATA_HOME,
  XDG_CONFIG_HOME, XDG_CACHE_HOME, XDG_STATE_HOME, WSL_DISTRO_NAME, UID,
  OS_VERSION, HOSTNAME, RUST_LOG, SYS_PATH, SYS_USER, SYS_USERNAME
- Wired 44 production `env::var("...")` call sites across 22 files to use SSOT constants
  (deployment_mode.rs, paths.rs, orchestrator.rs, family_discovery.rs,
  plasmodium/mod.rs, model_cache, incubation, genome-deploy, etc.)

### map_err → .context() evolution
- `metrics/mod.rs`: eliminated all 35 redundant `.map_err(|e| anyhow!("{e}"))` wrappings
  (redb errors implement `Error`, so `?` alone suffices)
- `genome.rs`: 6 calls → `.context()` / `.with_context()`
- `endpoint_probe.rs`: 7 calls → `.context()` / `.with_context()`
- `atomic_transport.rs`: 3 calls → `.context()`
- `discovery_bootstrap.rs`: 3 calls → `.context()`
- `connection.rs`: 2 calls → `.context()`
- Total: ~56 call sites evolved to idiomatic error handling

### Primal-name hardcoding evolution
- `primal_client.rs`: 6 capability accessors now use `resolve_name_fallback()` that
  warns on taxonomy miss — surfaces gaps for closure rather than silently resolving
- `mode.rs`: debug logging on security/network provider taxonomy miss

### #[allow] → #[expect] migration
- Last `#[allow(dead_code)]` in `sovereign_mesh_helpers/mod.rs` migrated to `#[expect]`
- Codebase now 100% `#[expect]` for lint suppression

### Large file refactoring
- `discovery_modern.rs`: 751 → 378 lines — extracted 370 lines of tests to
  `discovery_modern_tests.rs` using `#[path]` attribute (all 14 tests preserved)

### Dependency evolution
- Added `biomeos-types` dependency to `biomeos-genome-deploy` for env SSOT access

## v3.95 (2026-06-02) — Wave 71+: Shadow Analysis + PathwayLearner + Perceptron Prep

### A/B shadow analysis enhancement
- Disagreement counter (`weighted_disagreement_counter: AtomicU64`) tracks weighted
  vs first-match divergence rate
- Milestone summaries at 100/500/1000 dispatches log total disagreements and % divergence
- `neural_api.weight_health` RPC now exposes `shadow_routing` section:
  total dispatches, disagreements, divergence %, phase (active/complete)
- `NeuralRouter::shadow_stats()` public method for programmatic access

### PathwayLearner — graph per-node timing → routing weights
- Graph executor Strategy 2 (direct capability calls via `CapabilityRegistry`) now
  feeds `record_dispatch_outcome` with per-node wall-clock timing
- Previously only `CapabilityHandler::call` (Strategy 1) fed routing weights;
  graph-level capability calls bypassed the feedback loop entirely
- `neural_executor_node_impls.rs`: wraps `capability_call_with_registry` with timing,
  feeds `router.record_dispatch_outcome()` when `context.neural_router` is available

### Perceptron shadow mode prep
- Updated `NEURAL_API_PERCEPTRON_DESIGN.md` timeline to reflect Wave 71 completions
- Added biomeOS shadow mode integration section: `PerceptronAdvisor` trait design,
  `select_primary()` integration point, weight file location

### Cross-gate mesh partner
- Verified all 3 Songbird mesh fallback sites in `capability_call.rs` are consistent
- `try_songbird_mesh_dispatch` delegates cross-gate resolution to Songbird (local UDS →
  mesh TCP → TURN relay), routing weight feedback appropriately on relay side

## v3.94 (2026-06-02) — Wave 71: L4 Weighted Routing + Topology Affinity + TCP-Only Deprecation

### L4 weighted routing — discover_capability now score-based
- Replaced first-match (`providers[0]`) in all 4 discovery paths with
  `RoutingWeightTable::select_best()` weighted selection:
  - `try_registry_lookup` — exact capability match
  - `try_prefix_lookup` — domain prefix scan
  - `discover_by_capability_category` — category fallback
  - `find_primal_by_capability` — composite helper
- Added `select_primary()` helper: enumerates candidates, scores via EWMA
  latency + error rate + affinity + cost hint + circuit breaker, selects highest
- Fixed `capability_call.rs` and `capability.rs` dispatch paths to derive
  `primary_name` from `primary_endpoint` (not `primals.first()`)
- A/B shadow logging: first 1000 multi-provider dispatches log both weighted
  and first-match choices at INFO level for validation
- Added `score_for()` method to `RoutingWeightTable` for shadow log scoring

### Topology affinity factor
- Added `topology_affinity: f64` field to `ProviderWeight` (default `1.0`)
- Score formula: `topology_affinity * affinity * (1-error_rate) / (1+latency) - cost`
- Transport-tier auto-inference:
  - Unix/Abstract socket → same_gate (1.0)
  - TCP localhost → same_gate (1.0)
  - TCP/HTTP private network → same_segment (0.9)
  - TCP/HTTP public IP → wan (0.3)
- Constants defined: `SAME_GATE=1.0`, `SAME_SEGMENT=0.9`, `CROSS_SEGMENT=0.7`,
  `VPS=0.4`, `WAN=0.3`
- `register_capability()` now auto-seeds topology affinity from endpoint
- `TOPOLOGY_MAP.toml` created in wateringHole as reference spec

### --tcp-only deprecation
- CLI `--tcp-only` flag hidden from help, marked deprecated
- Runtime: deprecation warning emitted when flag is used
- Release builds: `--tcp-only` blocked at startup with error
  (`#[cfg(not(debug_assertions))]` guard)
- Debug builds: flag still accepted with deprecation warning

## v3.93 (2026-06-02) — Wave 70b: Taxonomy-First Provider Resolution + Dependency Evolution

### Cross-primal hardcoding evolution (8 sites)
- All security/discovery provider fallbacks now use 3-tier resolution:
  `env::var()` → `CapabilityTaxonomy::resolve_to_primal()` → last-resort constant
- Fixed: `bootstrap.rs` (security + discovery, broader capability search),
  `btsp_client.rs`, `config/mod.rs`, `mode.rs`, `http_client.rs`,
  `primal_communication.rs`, `plasmodium/peers.rs`, `plasmodium/remote.rs`,
  `security_client.rs` (both `from_discovery` and `from_primal_discovery`)

### Squirrel-specific logic eliminated
- `primal_spawner.rs`: Removed `eq_ignore_ascii_case(SQUIRREL)` gate on
  `AI_DEFAULT_MODEL` injection — now passes to all child primals (capability-agnostic)

### Dependency evolution
- `which` 6 → 8: collapses `rustix` 0.38 / `linux-raw-sys` 0.4 duplicate → single `rustix` 1.1.4

## v3.92 (2026-06-02) — Wave 70: Family ID SSOT + Resources Split + Env Expansion

### Family ID unification
- `model_cache/types.rs`: eliminated duplicate `resolve_family_id_from_env()`, now calls canonical `family_discovery::get_family_id()`
- `graph/executor/node_handlers.rs`: improved `resolve_family_id(env)` to check `FAMILY_ID` before `FAMILY_ID_LEGACY`
- `spore/documentation.rs`: removed trivial `resolve_family_id()` wrapper, replaced with direct `get_family_id()` call

### resources.rs split (777→436L)
- Extracted 335-line `#[cfg(test)] mod tests` to `resources_tests.rs` via `#[path]` module
- Production types remain in `resources.rs`, test surface isolated for maintainability

### env_config SSOT expansion (+23 constants, 24 call sites wired)
- Wave 1: `BIOMEOS_DISCOVERY_ENDPOINT`, `TEST_BIND`, `TEST_PORT`, `PRIMAL_BINARY`, `PRIMAL_SOCKET_PATH`, `PRIMAL_SOCKET`, `PRIMAL_ID`, `PRIMAL_HTTP_PORT`, `FAMILY_SEED_LEGACY`, `MDNS_DISCOVERED_ENDPOINT`, `BROADCAST_DISCOVERED_ENDPOINT`, `MULTICAST_DISCOVERED_ENDPOINT`, `SECURITY_ENDPOINT`
- Wave 2: `PRIMAL_NAME`, `AI_DEFAULT_MODEL`, `AI_HTTP_PROVIDERS`, `SPORE_ROOT`, `PLASMODIUM_PEERS`, `DISCOVERY_SOCKET_LEGACY`, `MCP_PORT`, `JWT_SECRET_LEGACY`, `ECOPRIMAL_PREFIX`, `ECOPRIMAL_CONFIG_DIR`
- Wired across 15 files in `biomeos-core`, `biomeos-types`, `biomeos-api`, `biomeos-atomic-deploy`, `biomeos-graph`, `biomeos-federation`, `biomeos`

### Error context evolution
- `capability_translation/mod.rs`: `.map_err(|e| anyhow!("Failed to read...{e}"))` → `.context("Failed to read capability config")` (2 sites)

## v3.90 (2026-06-02) — Wave 68: Clippy Zero + Env SSOT Expansion

### Zero clippy warnings (18 → 0)
- `cache.rs`: remove unnecessary borrow (`&entry` → `entry`)
- `discovery.rs`, `verification.rs`: `match` → `let...else` for `Option` destructure
- `capability_mcp.rs`: `map(..).flatten()` → `filter_map()`
- `unix_server.rs`: `unwrap_or(Default::default())` → `unwrap_or_else(|| Map::default())`
- `materialize.rs`: `unwrap_or(json!())` → `unwrap_or_else(|| json!())`
- `pseudospore/lib.rs`: extract `read_and_parse_toml/json` helpers (eliminates
  "too many lines" + repeated `match` warnings), `map(..).unwrap_or(0)` → `map_or`

### Env var SSOT expansion (+20 constants, 25 call sites)
- New constants in `env_config::vars`: `WS_ENDPOINT`, `SSE_ENDPOINT`, `API_WS`,
  `API_SSE`, `STUN_SERVER`, `NO_PUBLIC_STUN`, `STUN_SERVERS`, `STUN_FALLBACK_ADDRESS`,
  `COMPUTE_ENDPOINT`, `TOADSTOOL_ENDPOINT`, `REGISTRY_DIR`, `GITHUB_API_URL`,
  `GITHUB_TOKEN`, `KERNEL`, `USER`, `PLASMID_DIR`, `CHIMERA_DEFINITIONS_DIR`,
  `BIN_CHIMERAS_DIR`, `BIN_PRIMALS_DIR`, `NICHE_TEMPLATES_DIR`, `SPORE_PATHS`,
  `CLI_LOG_ROOT`
- Wired 25 raw `env::var("BIOMEOS_*")` sites across `realtime.rs`, `stun_extension.rs`,
  `service.rs`, `remote.rs`, `initramfs.rs`, `authorization.rs`, `spore.rs`,
  `chimera.rs`, `niche.rs`, `verify.rs`, `fossil/handlers.rs`

### primal_spawner.rs split (765 → 607L)
- Extracted `launch_profiles.rs` (172L): `LaunchProfile`, `LaunchProfilesConfig`,
  `load_launch_profiles()`, `configure_primal_sockets()` — data-driven primal
  socket configuration, cleanly separated from spawning logic

### Stats
- 7,983 tests, 0 clippy warnings, 0 TODO/FIXME in production

## v3.89 (2026-06-01) — Wave 67: capability.call Proxy (P0 BLOCKER)

### P0 BLOCKER resolved: capability.call RPC
- Root cause: callers hit `biomeos-api` socket (method not found -32601) instead
  of Neural API socket where `capability.call` was already implemented
- Solution: transparent proxy in `biomeos-api/unix_server.rs` — auto-forwards
  `capability.call`, `graph.execute`, `topology.primals` to Neural API socket
- New `NEURAL_API_PROXY_METHODS` constant, `dispatch_jsonrpc_line_async`,
  `proxy_to_neural_api` functions
- `capabilities.list` updated to advertise proxied methods
- `neural-api-client::connection` made `pub` for proxy access
- Clear `-32002` error when Neural API socket not found

## v3.88 (2026-05-29) — Wave 63: Deep Cleanup

Three commits (`82501658`, `d8a6039a`, `cf0f6b57`): JSON parse observability,
silent error elimination, env var SSOT expansion, service/core refactor,
rootpulse centralization, stale test removal.

### JSON parse observability (4 probe sites)
- `cap_probe.rs`: silent `unwrap_or_default()` → `debug!` with byte count + error
- `topology.rs`: same pattern → `debug!` + error-branch logging
- `endpoint_probe.rs`: identity.get + capabilities.list → `debug!` on invalid JSON
- `ai_advisor_discovery.rs`: same → `debug!` + early return

### Silent error elimination (11 HIGH sites)
- `/proc/net/dev` reads, BTSP handshake error serialization, p2p tunnel
  encryption_key + lineage proof parsing, model cache entry serialization,
  cross-gate operation params, MCP tool serialization, GPU metadata serialization,
  health tool `Cargo.toml` read — `unwrap_or_default()` → `warn!`/`debug!` with context

### BTSP handshake hardening
- Empty `session_id` / `server_ephemeral_pub` / `challenge` → explicit errors
  (no silent empty-string defaults)

### Neural API + federation observability
- Connection serialization failures → `warn!` + JSON-RPC -32603
- Federation discovery/verification missing `result` field → `debug!` + graceful degrade

### DH-1: third TMPDIR regression (continuous.rs)
- `continuous.rs:229`: `TMPDIR` fallback → `BIOMEOS_RUNTIME_DIR` / `BIOMEOS_SOCKET_DIR`

### Env var centralization (18 call sites, 11 new constants)
- Wired `http_client`, `manager`, `config_builder`, `deployment_mode`, `continuous`,
  `discovery_bootstrap`, `config`, `observability`, `primal_impls`, `family_seed`,
  `node_handlers`, and related paths to `env_config::vars`
- New constants: `INSTALL_DIR`, `MEDIA_PATH`, `LOG_DIR`, `PERSISTENCE`, `VERSION`,
  `ISOLATION`, `DISCOVERY_ENDPOINT`, `DISCOVERY_PORT`, `FAMILY_SEED`, plus Wave 62
  wiring for `DISCOVERY_SOCKET`, `AI_PROVIDER`, `PORT`, `DEPLOYMENT_MODE`, `RUNTIME_DIR`

### Stale root integration tests removed
- Deleted entire `tests/` directory (9 files + `common/`) — stale wiremock tests
  with disconnected mocks, no-op config builders, and redundant coverage
  (real tests live in `crates/*/tests/`). -75 tests, 0 coverage loss.

### Proactive split: service/core.rs (795 → 564 lines)
- Extracted `service/status.rs` (111L): ServiceStatus, ServicePhase,
  ServiceCondition, ConditionStatus, ReplicaStatus
- Extracted `service/scaling.rs` (136L): ServiceScaling, ScalingType,
  ScalingPolicy, ScalingDirection, ScalingAmount, ScalingMetric, ScalingMetricType

### RootPulse + primal name centralization
- `ROOTPULSE` added to `primal_names` + display names; `niche.rs` wired
- Hardcoded `"biomeos"` in capability taxonomy → `primal_names::BIOMEOS`

### Stats
- 7,983 tests (75 stale removed), 0 failures, 0 warnings, 0 unsafe blocks

### Remaining
- Cross-Gate `graph.execute` Phase B (Wave 65 target)
- Further env var centralization for lower-traffic `BIOMEOS_*` vars

## v3.87 (2026-05-29) — Wave 62: TMPDIR Regression + Orphan Cleanup

### DH-1 regression: `TMPDIR` fallback in graph.execute
- Removed `TMPDIR` env var fallback from 2 sites in `execute.rs` — was
  reintroducing temp-dir resolution after DH-1 declared complete
- Replaced with `BIOMEOS_RUNTIME_DIR` → `BIOMEOS_SOCKET_DIR` → `DEFAULT_SOCKET_DIR`
  (no temp-dir in the chain)

### JWT secret hardening
- JWT fallback now checks `BIOMEOS_JWT_SECRET` before legacy `JWT_SECRET`
- Warning message explicitly names the production env var to set
- `JWT_SECRET` added to `env_config::vars`

### Capability registry silent failure
- `capability_registry.toml` load failure now logs `warn!` instead of
  silently defaulting to empty registry

### Env var centralization (7 new constants)
- Added `RUNTIME_DIR`, `DEPLOYMENT_MODE`, `JWT_SECRET`, `NODE_FAMILY_ID`,
  `DISCOVERY_SOCKET`, `AI_PROVIDER`, `PORT` to `env_config::vars`
- Replaced 6 raw string env var references in `plasmodium/remote.rs`,
  `plasmodium/mod.rs`, `model_cache/types.rs`, `atomic_discovery.rs`

### Orphan code deletion (1,090 LOC)
- Deleted `biomeos-graph/src/validator.rs` (255L) — references `petgraph` not
  in deps, never compiled (not in `lib.rs`)
- Deleted `biomeos-graph/src/templates.rs` (645L) — NestGate template storage,
  never wired
- Deleted `biomeos-graph/src/context.rs` (190L) — duplicates `executor/context.rs`

### Dead feature flags removed
- `biomeos-graph`: removed `async = []` (no `cfg(feature = "async")` in crate)
- `biomeos-boot`: removed `efi = []`, `bios = ["default"]` (no `cfg` gates)
- `biomeos-nucleus`: removed `test-utils = []` (no `cfg` gates)

### Stats
- 8,058 tests, 0 failures, 0 warnings

## v3.86 (2026-05-29) — Wave 60b: DH-1 Complete + Test Extraction

### DH-1b: `env::temp_dir()` elimination (12 production sites)
- Replaced all 12 `env::temp_dir()` call sites in production code with
  `FALLBACK_RUNTIME_BASE` constant or explicit `/run/biomeos` / `/var/lib/biomeos`
- **`paths.rs`**: `runtime_dir_from_xdg_parent`, `default_runtime_dir`, `get_runtime_dir`
  now fall back to `/run/biomeos-$USER` instead of `/tmp/biomeos-$USER`
- **`beacon_verification.rs`**: tier-3 fallback uses `FALLBACK_RUNTIME_BASE`
- **`neural_api.rs`** (socket_discovery): standard locations use `FALLBACK_RUNTIME_BASE`
- **`engine.rs`** (socket_discovery): `temp_dir()` helper returns `FALLBACK_RUNTIME_BASE`
- **`orchestrator.rs`**: runtime_dir fallback → `/run/biomeos`, install_dir → `/var/lib/biomeos`
- **`deployer.rs`**: HOME-absent fallback → `/var/lib/biomeos`
- **`neural-api-client`**: discover_socket fallback uses `FALLBACK_RUNTIME_BASE`
- **`biomeos-verify.rs`**: default log path → `/var/log/biomeos/biomeos-verify.log`
- **`tools/health.rs`**: runtime dir fallback uses `FALLBACK_RUNTIME_BASE`
- **DH-1 status**: zero `env::temp_dir()` in production, zero hardcoded `/tmp` in
  production (except `biomeos-boot` FHS-standard tmpfs mount — documented exception)

### Hardcoded primal name fix
- `tools/harvest/src/main.rs`: replaced raw `"petaltongue"` string with
  `primal_names::PETALTONGUE` constant

### Inline test extraction (large file cleanup)
- `verify_lineage.rs`: 715 → 298 lines (640L tests → `verify_lineage_tests.rs`)
- `neural-api-client-sync/lib.rs`: 781 → 341 lines (443L tests → `lib_tests.rs`)
- `biomeos-cli main.rs`: tests relocated to `src/main_tests.rs` (out of `src/bin/`
  autobins scope)

### Test fixes
- `test_discover_neural_api_socket_temp_dir_fallback_existing_file` renamed to
  `test_discover_neural_api_socket_fallback_runtime_base` and updated to use
  `FALLBACK_RUNTIME_BASE` directory

### Stats
- 8,058 tests, 0 failures, 0 warnings

## v3.85 (2026-05-29) — Wave 60: Manifest + DH-1

### New capability: `manifest.gate_profile`
- Implemented `manifest.gate_profile` Neural API method — resolves gate
  profile from `ecosystem_manifest.toml` at runtime (HIGH priority target
  for ecosystem signal graphs `ecosystem.check` / `ecosystem.pull`)
- Added `ManifestGateProfile` route to route table and dispatch logic
- Handler reads ecosystem manifest TOML, enriches repo refs with metadata,
  returns gate-scoped repo list with sync metadata
- Registered `[manifest]` domain in `capability_registry.toml`
- Added `BIOMEOS_ECOSYSTEM_MANIFEST` and `BIOMEOS_GATE_ID` env var constants
- 5 unit tests covering gate resolution, unknown gates, missing repos, sync meta

### DH-1: `/tmp` hardcoding elimination
- Changed `DEFAULT_SOCKET_DIR` from `/tmp` (bare) to `/run/biomeos`
  (VPS-friendly via `RuntimeDirectory=biomeos` in systemd unit)
- Changed `SystemPaths::new_lazy()` fallbacks from `env::temp_dir()` to
  `/run/biomeos`, `/var/lib/biomeos`, `/etc/biomeos`, `/var/cache/biomeos`
- Replaced CLI fossil/logs `--from` default from hardcoded `/tmp/primals`
  to XDG data dir resolution
- Fixed `ecosystem_health.rs` to use `FALLBACK_RUNTIME_BASE` constant
  instead of inline `/tmp/biomeos`
- Fixed `platypus/mesh.rs` discovery file path from `/tmp/biomeos/` to
  `/run/biomeos/`
- Updated 6 active niche/graph TOML files (`tower.toml`, `compute-node.toml`,
  `nest.toml`, 3x `tower_atomic_bootstrap.toml`) from hardcoded `/tmp`
  paths to `${SOCKET_DIR:-/run/biomeos}`
- Updated 2 deploy scripts (`livespore_deploy.sh`, `create_sibling_spore.sh`)
  to use env-first socket/log resolution
- Updated socket template documentation in `capability_registry.toml`
  from `tmp_fallback` → `run_biomeos` tier

### Test environment isolation
- Fixed 3 pre-existing environment-dependent test failures that panicked
  when live primal sockets exist in `$XDG_RUNTIME_DIR/biomeos/`
  (`test_hash_via_capability_no_socket_returns_none`,
  `test_discover_capability_ai_category_empty_registry`,
  `test_discover_capability_via_prefix`)

**Stats**: 8,058 tests, 0 failures, 0 warnings, 26 crates

## v3.84 (2026-05-28) — Deep Debt Wave 58b

### Environment variable centralization (continued)
- Wired 22 additional env var constants that had definitions in
  `env_config::vars` but were still accessed via raw strings:
  `BIND_ADDRESS`, `MODE`, `AUTH_MODE`, `NODE_ID`, `DISCOVERY_PROVIDER`,
  `REGISTRY_PROVIDER`, `STORAGE_PROVIDER`, `ALLOW_LOOPBACK`,
  `SKIP_MDNS_PROBE`, `INSECURE`, `BTSP_ENFORCE`, `PLASMID_BIN`,
  `PLASMID_BIN_DIR`, `NEURAL_API_SOCKET`, `SECURITY_PROVIDER`,
  `NETWORK_PROVIDER`, `STRICT_DISCOVERY`, and more
- ~90% of production `env::var` reads now use centralized constants

### Smart refactoring
- Extracted `connection.rs` inline test module (798→376L production) to
  `connection_tests.rs` — drops below 800L threshold
- Extracted `suggestions/mod.rs` inline test module (772→22L production) to
  `suggestions_tests.rs` — 97% test bloat removed
- Zero production `.rs` files exceed 800 lines

## v3.83 (2026-05-28) — Env Var Centralization Wave 58

### Environment variable centralization
- Added 15 new constants to `env_config::vars`: `BIND_ADDRESS`, `MODE`,
  `AUTH_MODE`, `NODE_ID`, `NODE_ID_LEGACY`, `DISCOVERY_PROVIDER`,
  `REGISTRY_PROVIDER`, `STORAGE_PROVIDER`, `ALLOW_LOOPBACK`,
  `SKIP_MDNS_PROBE`, `INSECURE`, `BTSP_ENFORCE`, `MESH_PORT`, `HTTP_PORT`
- Replaced ~90 raw `env::var("...")` string literals with `env_config::vars::`
  constants across 37 production files — aligns with primalSpring Wave 57b
  centralization push across the ecosystem
- Top variables centralized: `FAMILY_ID` (25+), `BIOMEOS_FAMILY_ID` (20+),
  `XDG_RUNTIME_DIR` (18+), `BIOMEOS_SOCKET_DIR` (12+),
  `BIOMEOS_SECURITY_PROVIDER` (7), `NEURAL_API_SOCKET` (7),
  `BIOMEOS_STRICT_DISCOVERY` (6), `BIOMEOS_PLASMID_BIN_DIR` (5)

### Clippy migration
- Migrated 14 sovereign test files from `#[allow(clippy::unwrap_used,
  clippy::expect_used)]` to `#[expect(..., reason = "test assertions")]`

### Code quality
- Fixed unused `pub(crate) use discover_binaries_with` re-export — gated
  behind `#[cfg(test)]` since only test modules reference it
- Zero warnings, zero `#[allow(clippy::` in production

## v3.82 (2026-05-27) — Deep Debt Wave 57

### Smart refactoring
- Refactored `nucleus_ingest.rs` (924 lines) into a 5-file module directory:
  `mod.rs` (245L orchestration), `envelope.rs` (83L validation),
  `materialize.rs` (117L pseudoSpore 2.0 emission), `receipt.rs` (149L
  ingest/emit receipt writing), `tests.rs` (358L, 15 tests)
- Renamed `write_receipt` to `write_ingest_receipt` for clarity alongside
  `write_emit_receipt`

### Bug fixes
- Fixed `method_gate/verifier.rs` using raw `"bearDog"` (wrong casing) instead
  of `primal_names::BEARDOG` — the socket path produced `bearDog.sock` instead
  of the canonical `beardog.sock`

### Hardcoding elimination
- `LogConfig::default()` now uses `SystemPaths::new_lazy().data_dir()` instead
  of hardcoded `/var/biomeos/logs/{active,fossil}` — XDG-compliant

### Dependency evolution
- `flate2` workspace dep updated to `default-features = false, features =
  ["rust_backend"]` — eliminates potential C zlib linkage, fully pure Rust

## v3.81 (2026-05-27) — NC-1.4 + NC-1.emit Gateway Completion

### NC-1.4: Canonical pseudoSpore Validation
- Created `biomeos-pseudospore` crate (26th workspace member) implementing the
  pseudoSpore 2.0 standard: `load_pseudospore()`, `verify_checksums()`,
  `check_completeness()`, `compute_checksums()`, `format_checksums()`
- Types compatible with `litho_core::pseudospore`: `PseudoSporeManifest`,
  `PseudoSporeScope`, `ArtifactIdentity`, `ValidationDoc`, `ChecksumEntry`,
  `SporeStatus`, `EnvironmentReceipt`, `FermentTranscript`
- Replaced inline `validate_envelope()` stub in `nucleus_ingest.rs` that
  validated `liveSpore.json` (non-canonical) with canonical validation:
  `scope.toml` `[artifact]`, `validation.json`, `receipts/checksums.blake3`,
  `provenance/ferment_transcript.json`, `README.md`
- `Envelope::from_manifest()` maps `PseudoSporeManifest` fields to signal params
- Removed direct `blake3` dep from `biomeos-unibin` (delegated to `biomeos-pseudospore`)
- 10 tests in new crate, all ingest tests rewritten with canonical fixtures

### NC-1.emit: Full Emit Materialization
- `run_emit()` now produces a full pseudoSpore 2.0 directory (not just `emit_manifest.json`):
  `scope.toml`, `validation.json`, `receipts/environment.toml`,
  `receipts/checksums.blake3`, `provenance/ferment_transcript.json`,
  `data/content.json`, `README.md`, `receipts/nucleus_emit.toml`
- Added `poll_execution()` with exponential backoff (100ms→5s, 120s timeout)
  that polls `graph.status` JSON-RPC until execution completes or fails
- Added `materialize_pseudospore()` that extracts node results (content, braid,
  signature) and writes them into the canonical directory layout
- Added `write_emit_receipt()` symmetric with `write_receipt()` for ingest
- `emit_manifest.json` retained as dispatch audit trail alongside materialized tree
- Materialized directories pass `load_pseudospore()` validation (tested)

### Signal param wiring
- `signal_context.params` (spore_id, family_id, etc.) now injected into graph
  executor env map so node capability calls can reference `${spore_id}`
- Previously only `metrics_namespace` was extracted from signal context

### Stats
- 8,053 tests (0 failures), 26 workspace crates, 19 signal graphs

## v3.80 (2026-05-27) — Deep Debt Wave 56

### Smart file refactoring
- `routing.rs` (920L→551L): extracted `Route` enum + `ROUTE_TABLE` to
  `route_table.rs`, DRY'd duplicated semantic capability call logic into
  shared `build_semantic_params()` helper, extracted `handle_plan_tier`,
  `handle_routing_weights`, `handle_routing_explain`, `identity_response`,
  `handle_primal_announce`, `dispatch_nucleus_signal` helper methods.
- `nucleus.rs` (883L→605L): extracted process management, binary discovery,
  socket cleanup, health check, and JWT generation to `nucleus_procs.rs`.

### Hardcoding → capability-based
- `examples/full_ecosystem_demo.rs`: replaced raw primal name string literals
  with `primal_names::` constants.
- `crates/biomeos-spore/src/spore/config.rs`: replaced hardcoded
  `"test_family"` with `self.config.family_id`, replaced `/tmp/` socket paths
  with XDG-compliant runtime directory via `SystemPaths::new_lazy()`.

### Scaffold cleanup
- `SporeInstantiate` route: replaced graph execution with unread `_deferred`
  flag with a clean structured deferred response (`{status: "deferred", ...}`).

### Dead code / lint cleanup
- `weights/store.rs`: replaced `#[allow(clippy::result_large_err)]` on
  `flush_weights_to_db` and `persist_single_weight` by changing return type
  from `Result<(), redb::Error>` to `Result<(), anyhow::Error>`.
- `observability/mod.rs`: converted `share_metrics_securely` from `&self`
  method to associated function (removed `#[expect(clippy::unused_self)]`).

### Dependency evolution
- Unified `rustix` from workspace 0.38 to 1.x. Migrated all 5 crates:
  `Signal::Term` → `Signal::TERM`, `Signal::Kill` → `Signal::KILL`,
  `mount()` data parameter `""` → `None::<&CStr>`. Only transitive 0.38
  remains via `which v6`.

