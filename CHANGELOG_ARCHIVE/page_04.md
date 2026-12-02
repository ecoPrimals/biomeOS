# CHANGELOG ARCHIVE — page 4 of 7

## v3.10 (2026-04-12) — Deep Debt: Smart Refactoring & Capability-Based Evolution

### Smart file refactoring (5 files >800L resolved)
- `btsp_client.rs` (887→701): tests extracted to `btsp_client_tests.rs`
- `topology.rs` (813→487): tests extracted to `topology_tests.rs` (merged with existing coverage)
- `capability.rs` (844→782): heuristic helpers extracted to `capability_heuristics.rs`
- `manifest/storage.rs` (828→split): directory module with `volume.rs`, `secret.rs`, `config.rs`
- `manifest/networking_services.rs` (812→split): directory module with `dns_ipam.rs`, `mesh.rs`, `routing.rs`, `traffic.rs`

### Hardcoding → capability-based evolution
- `beardog_socket_path()` → `security_provider_socket_path()`: resolves via
  `BIOMEOS_SECURITY_PROVIDER` env, no hardcoded primal name in socket lookup
- Legacy `beardog_socket_path()` retained as deprecated alias for backward compat
- `BearDogError` → `SecurityProviderError` in BTSP handshake error types
- Discovery broadcast port: inline `9199` → `network::DEFAULT_BROADCAST_DISCOVERY_PORT`
- Lifecycle mesh probe: `probe_songbird_mesh()` → `probe_mesh_provider()`, resolves
  provider via `BIOMEOS_NETWORK_PROVIDER` env instead of hardcoded Songbird
- HTTP client: `DISCOVERY_PROVIDER` now checks `BIOMEOS_NETWORK_PROVIDER` and uses
  provider-scoped socket env key (`BIOMEOS_DISCOVERY_SOCKET`)
- Lifecycle subsystem detection: tower/node/nest/mesh primals resolved from
  `BIOMEOS_SECURITY_PROVIDER`, `BIOMEOS_NETWORK_PROVIDER`, `BIOMEOS_COMPUTE_PROVIDER`,
  `BIOMEOS_STORAGE_PROVIDER` with canonical fallbacks
- New centralized constant: `timeouts::DEFAULT_IPC_TIMEOUT` (2s)

### Dependency evolution
- `tools/Cargo.toml`: `reqwest` stripped of `rustls-tls` feature (removes ring C/asm
  dependency); local demos don't need TLS
- `biomeos-graph/Cargo.toml`: `criterion` aligned to `workspace = true` (version consistency)

### Idiomatic Rust
- `modification.rs`: `apply_batch()` `.expect()` → proper `match` with recoverable error

7,784 tests, 0 failures. clippy clean. fmt clean.

## v3.09 (2026-04-12) — NUCLEUS Composition: 5 Forwarding Gaps Resolved

### BTSP client-side handshake for socket forwarding (Gap 1)
- `forward_request` now performs BTSP client handshake on family-scoped sockets
- Client handshake delegates all crypto (X25519 keygen, HKDF derive, HMAC challenge)
  to BearDog via JSON-RPC — biomeOS remains pure Rust, no crypto dependencies
- `AtomicClient::call_btsp()` public API for authenticated IPC over Unix sockets
- Graceful fallback to raw JSON-RPC when handshake fails or BearDog unavailable

### Method-prefix mangling fixed (Gap 2)
- `capability.call` no longer re-prefixes multi-segment methods
- `tensor.stats.mean` correctly forwards `stats.mean` to barraCuda (not `tensor.stats.mean`)
- Single-segment operations (`crypto.sha256`) remain unaffected

### Socket discovery for FAMILY_ID/default (Gap 3)
- `get_socket_directories()` now scans `/tmp/biomeos-{FAMILY_ID}` and
  `/tmp/biomeos-default/` in addition to XDG and USER-based paths
- loamSpine, rhizoCrypt, and other primals discoverable in Docker/NUCLEUS deployments

### `ipc.resolve` wired (Gap 4)
- `ipc.resolve` added to Neural API route table as alias for `capability.resolve`
- primalSpring can now use canonical `ipc.resolve` for capability→endpoint resolution

### `graph.list` path resolution in tcp-only mode (Gap 5)
- `graphs_dir` resolved to absolute path at `GraphHandler` construction time
- Prevents relative-path failures when process cwd differs from launch dir

## v3.08 (2026-04-13) — Deep Debt: Zero C Dependencies & Idiomatic Evolution

### gethostname C dependency eliminated
- Replaced `gethostname` crate (libc FFI) with `rustix::system::uname()` (pure Rust)
- Updated in `biomeos-spore`, `biomeos-system`, `biomeos-core`
- **biomeOS now has zero C/FFI dependencies** — fully pure Rust ecosystem
- `cargo tree -i gethostname` returns empty; `deny.toml` bans enforced

### Idiomatic Rust evolution
- `unreachable!()` in `modification.rs` evolved to `.expect()` with `#[expect]` lint
- Bench `.unwrap()` in `graph_pipeline_benches.rs` evolved to `.expect()` with
  descriptive invariant messages
- All production `.expect()` calls (11 total) have descriptive reason strings

### Deep debt audit — confirmed clean (comprehensive)
- **Unsafe code**: 0 actual unsafe (51 `#![forbid(unsafe_code)]` policies)
- **TODO/FIXME/HACK**: 0 anywhere in codebase
- **`todo!()`/`unimplemented!()`**: 0
- **Production mocks**: 0 (all in `biomeos-test-utils` or `#[cfg(test)]`)
- **Hardcoded primal names**: 0 in production (all use `primal_names` constants)
- **Hardcoded ports**: 0 scattered (centralized in `constants::ports`)
- **Production `.unwrap()`**: 0
- **C dependencies**: 0 (`gethostname` was the last, now eliminated)
- **External deps**: All pure Rust; `blake3` uses `features = ["pure"]`

## v3.07 (2026-04-13) — Composition Correctness & Async Modernization

### graph.execute cross-gate validation
- `graph.execute` now **errors** when a node targets a gate that is not registered,
  instead of silently falling through to local execution
- Matches `capability.call` behavior (v3.05): unregistered gates fail explicitly
- `gate = "local"` supported for intentional local execution
- Closes primalSpring audit gap: gate2/Pixel deploy validation

### Songbird mesh state probing
- `composition.health` mesh subsystem now probes Songbird's `mesh.status` IPC
  when Songbird is active, returning peer count, mesh epoch, and partition info
- Falls back gracefully to process-liveness when `mesh.status` is unavailable
- Mesh response is now a structured object (`{status, detail, peer_count, mesh_state}`)
  instead of a flat string

### async-trait modernization (Edition 2024)
- `PrimalOperationExecutor` trait migrated from `#[async_trait]` to native RPITIT
  (`impl Future<Output = ...> + Send`) — zero-cost async, no heap allocation
- `async-trait` removed entirely from `biomeos-types` Cargo.toml (unused)
- `async-trait` moved to dev-dependencies in `biomeos-api` (test-only usage)
- Remaining 71 `#[async_trait]` usages blocked by `dyn Trait` dispatch;
  future migration requires enum dispatch conversion

## v3.06 (2026-04-13) — Deep Debt Resolution & Code Organization

### Test extraction from production files
- Extracted inline `#[cfg(test)]` modules from 8 files >800 LOC to sibling test files
- `lifecycle.rs` (920 → 453), `capability_domains.rs` (812 → 309),
  `engine.rs` (815 → 319), `graph.rs` (826 → 469), `defaults.rs` (810 → 386),
  `network_config.rs` (820 → 432), `neural_spore.rs` (801 → 388),
  `primal_registry/mod.rs` (823 → 486)
- All production files now <835 LOC; no file exceeds 1000 LOC
- Follows established sibling test file pattern (`capability.rs` → `capability_tests.rs`)

### Hardcoding evolved to constants
- `discovery_bootstrap.rs` now uses `primal_names::SONGBIRD` constant instead of
  hardcoded string literal in error help text
- Full audit confirmed: zero hardcoded primal name string literals in production code
  (all 2,819 matches are in test assertions, constant definitions, or doc comments)

### Deep debt audit — confirmed clean
- Zero `unsafe` code in production (all mentions are documentation/comments)
- Zero `TODO`/`FIXME`/`HACK`/`todo!()`/`unimplemented!()` in any .rs file
- Zero `.unwrap()` in production code; all `.expect()` are documented invariants
- Zero production mocks (all 538 mock references in test code only)
- All external dependencies pure Rust; `deny.toml` enforces bans on C stacks
- One acknowledged advisory (RUSTSEC-2025-0141 bincode v1 via tarpc — awaiting upstream)

## v3.05 (2026-04-13) — primalSpring Upstream Gap Resolution

### capability.call gate routing fixed (was silent fallback)
- `capability.call` now errors when a `gate` parameter is specified but the gate
  is not registered, instead of silently falling through to local routing
- `gate: "local"` explicitly routes locally (documented behavior)
- Blocks multi-gate compositions were broken by silent fallback; now caught at call time

### --port honored in api and nucleus modes
- `biomeos api --port N` now binds TCP alongside UDS (was warn-only, ignored)
- `biomeos nucleus --port N [--tcp-only]` flags added, wired through to Neural API
- `biomeos-api` gains `serve_tcp()` for TCP listener binding alongside UDS
- Unblocks mobile/Android deployment where Unix sockets are unavailable

### Neural API co-launched in nucleus full mode
- `biomeos nucleus --mode full` now starts the Neural API server alongside primals
- Previously, only primals were started — biomeOS appeared DOWN to external probes
  because `graph.deploy` and `capability.call` had nothing to connect to
- Neural API inherits `--port`/`--tcp-only` from nucleus CLI for mobile substrates

### Process logging for crash diagnosis
- Primal process stdout/stderr redirected to `{socket_dir}/logs/{primal}.{stdout,stderr}.log`
  instead of `/dev/null`
- Nucleus summary now prints log directory path
- Enables post-mortem diagnosis when primals crash during NUCLEUS startup

### Tests
- 7,784 passing (0 failures)
- `test_call_with_unknown_gate_returns_error` replaces old silent-fallback test
- `test_call_with_local_gate_routes_locally` validates explicit local routing
- Nucleus CLI parse tests updated for new `--port`/`--tcp-only` fields

---

## v3.04 (2026-04-12) — Composition Elevation + Deep Debt Cleanup VII

### Multi-primal graph execution proven end-to-end
- 15 new integration tests in `nucleus_composition_e2e.rs` validating `nucleus_complete.toml` and `gate2_nucleus.toml`
- Level 1: TOML parsing, 5+ primal starts, capability population, dependency integrity
- Level 2: Topological sort correctness, NUCLEUS architectural phase ordering, parallel phases
- Level 3: Synthetic end-to-end execution flow, parallel phase speedup, all-nodes-complete validation
- Level 4: gate2 deploy graph validation (parsing, sort, parallel deployment, primal count)
- Level 5: Critical node failure correctly aborts downstream phases
- `topological_sort` visibility elevated to `pub` for integration test access

### `lifecycle.composition` dashboard enriched
- Per-primal capabilities, health metrics (latency, failures, uptime), state details (started_at, reason)
- Aggregated `capabilities_live` (deduplicated) and `dependency_graph` (edges array)
- `depends_on` and `depended_by` relationship fields per primal

### `composition.health` standard implemented
- New `composition.health` route (+ aliases: `composition.tower_health`, `composition.node_health`, `composition.nest_health`, `composition.nucleus_health`)
- Returns `healthy`, `deploy_graph`, `subsystems` (tower/node/nest/mesh status), `capabilities_count`
- Follows `COMPOSITION_HEALTH_STANDARD.md` from wateringHole

### Hardcoding elimination
- `lifecycle.rs`: Subsystem primal arrays now use `primal_names::BEARDOG`, `primal_names::SONGBIRD`, etc. from `biomeos-types`
- `primal_communication.rs`: BTSP security provider fallback now uses `primal_names::BEARDOG` constant
- Zero hardcoded primal name strings remain in production code

### Dependency governance
- `blake3`: Added `default-features = false` to enforce pure Rust implementation (no C/assembly build)

### Deep debt audit results (all clean)
- Unsafe code: 0 blocks in production
- TODO/FIXME/HACK: 0 in production
- Production mocks: 0 (all mocks isolated to `#[cfg(test)]`)
- `.unwrap()`/`.expect()` in production: 0 (all inside `#[cfg(test)]` modules)
- Files >1000 LOC: 0 (largest: 919 LOC)
- Banned crates in lockfile: 0 (`deny.toml` enforced)
- `extern "C"` / `#[link`: 0 project-authored FFI

### CI fix
- Removed stale `src` path from `ci.yml` file-size check (only `crates` exists at repo root)

### Doc alignment
- All root docs updated to v3.04 / April 12, 2026 / 7,783 tests
- `SECURITY.md` supported versions updated to v3.x
- `DOCUMENTATION.md` handoff index updated through v3.04
- `START_HERE.md`, `QUICK_START.md`, `CONTEXT.md` version/test count synchronized

### Quality gates
- 7,783 tests (0 failures), clippy PASS (0 warnings, pedantic+nursery), fmt PASS, docs PASS

---

## v3.03 (2026-04-11) — Deep Debt Cleanup VI

### Box<dyn Error> → anyhow evolution
- `biomeos-api/handlers/topology.rs`: `build_live_topology()` return type evolved from `Box<dyn std::error::Error + Send + Sync>` to `anyhow::Result`
- `biomeos-boot/init_error.rs`: `HardwareDetection` and `NetworkConfig` error variants evolved from `Box<dyn std::error::Error + Send + Sync>` to `anyhow::Error`
- Updated callers in `init_hardware.rs` and `init_network.rs` (Box::new → .into())

### #[allow(] → #[expect(] bulk migration
- 119 test files migrated from `#[allow(clippy::unwrap_used, clippy::expect_used)]` to `#[expect(..., reason = "test assertions")]`
- Only `biomeos-test-utils/src/lib.rs` retains `#[allow(` — intentionally, as crate-level library `#[expect]` would trigger unfulfilled-expect warnings
- All `#[expect(` attributes include `reason = "..."` documentation

### Hot-path clone reduction
- `dispatch()` in Neural API routing evolved from `id: &Value` (3 clones) to `id: Value` (zero clones)
- Eliminates one `Value::clone()` on every successful JSON-RPC request — the most common code path
- All 50+ dispatch call sites updated to pass owned `id`
- Error paths use move semantics instead of clone (mutually exclusive branches)

### Quality gates
- 7,749 tests (0 failures), clippy PASS (0 warnings, pedantic+nursery), fmt PASS

---

## v3.02 (2026-04-11) — primalSpring Portability Debt Audit Response

### capability.resolve monitoring (biomeOS BM-* monitoring gap)
- `capability.resolve` now records `RoutingMetrics` on every call (success and failure)
- Metrics include capability, latency, routed-through primals, and error messages
- Springs consuming `capability.resolve` now appear in `capability.metrics` responses
- Upgraded from `debug!` to `info!` on successful resolution for operational visibility

### inference.register_provider wire method (Squirrel gap — RESOLVED)
- New `inference.register_provider` JSON-RPC method: springs (e.g. neuralSpring) register as inference backends
- Provider registry tracks name, endpoint, capabilities, health, and registration timestamp
- Re-registration replaces existing entry (idempotent)
- Registration also wires through `capability.register` for standard capability discovery

### Canonical inference.* namespace expansion (Squirrel + neuralSpring gap — RESOLVED)
- `inference.complete` — route completion requests to best registered provider
- `inference.embed` — route embedding requests to best registered provider
- `inference.models` — list models across all providers
- `inference.providers` — list registered inference providers with health status
- All methods fall back to capability-layer discovery when no dedicated provider is registered
- 5 new routes in Neural API ROUTE_TABLE (7 total `inference.*` methods)

### Tests
- 8 new `capability.resolve` handler tests (missing params, domain alias, metrics logging, failure metrics)
- 2 new `capability.resolve` routing tests (success path, missing capability error)
- 6 new `inference.register_provider` handler tests (success, custom capabilities, missing fields, replacement, provider listing)
- 7 new inference routing tests (`register_provider`, `providers`, `complete`, `embed`, `models`, missing params)

### Quality gates
- 7,749 tests (0 failures), clippy PASS, fmt PASS, doc PASS

---

## v3.01 (2026-04-11) — primalSpring Gap Resolution + Deep Debt Overstep V

### primalSpring cross-spring gap resolution (6 items)
- `capability.resolve` single-step routing: new handler returns best provider endpoint for a capability (IPC DNS resolution)
- `lifecycle.composition` for live dashboards: returns active/degraded/dead primals with health ratio
- Deploy-time `consumed_capabilities` validation: graph loader verifies all consumed capabilities are satisfiable before launch
- `discovery.find_by_capability` canonical alias added to Neural API routing table
- Canonical `inference.*` namespace documented in `wateringHole/SEMANTIC_METHOD_NAMING_STANDARD.md` (§7)
- `deny.toml` spring compliance guidance added to `SPRING_COMPOSITION_PATTERNS.md` (§12) and `SPRING_AUDIT_PROMPT.md`

### Hardcoding → XDG-compliant / capability-based
- `neural-api-server` + `neural-deploy`: `/tmp/neural-api-*.sock` → `SystemPaths::neural_api_socket()` (XDG-compliant)
- `neural-deploy` monitor hints: `/tmp/primals/*.log` → `SystemPaths::default_runtime_dir()`
- `genome-deploy/deployer.rs`: `PathBuf::from("/tmp")` → `std::env::temp_dir()`
- `biomeos-verify`: `/tmp/biomeos-verify.log` → `std::env::temp_dir().join(...)`
- `neural-deploy`: hardcoded `"nat0"` family → `family_discovery::get_family_id()`
- `verify.rs`: hardcoded `"nat0"` → runtime `family_discovery::get_family_id()`
- `enroll.rs`: removed `alias = "beardog-socket"` (primal-specific CLI alias)
- `model_cache.rs`: "Use Songbird to fetch" → "Use mesh discovery to fetch"
- `dns_sd.rs`: `8.8.8.8` Google DNS → RFC 5737 `192.0.2.1` (sovereignty-compliant)

### API evolution
- `BiomeOSStandardAPI` trait: `Box<dyn std::error::Error + Send + Sync>` → `anyhow::Result<T>`
- `RendezvousState::new()`: removed deprecated `_deprecated_socket: &str` parameter
- `ApiConfig`: removed `port_deprecated` field; HTTP port warning moved to `run()` entry point
- `SystemPaths::default_runtime_dir()` + `neural_api_socket()`: new public API for XDG path computation

### Zero-copy / allocation
- `local_entropy.rs`: `Bytes::from(rand::random::<[u8; 32]>().to_vec())` → `Bytes::copy_from_slice(&...)`

### Lint modernization
- `api.rs` test module: `#![allow(clippy::unwrap_used)]` → `#![expect(..., reason = "test assertions")]`

### Flaky test fix
- `test_detect_ecosystem_coordinated_when_two_primals_respond`: mock server refactored to handle concurrent connections via `tokio::join!`

### Quality gates
- 7,726 tests (0 failures), clippy PASS, fmt PASS, doc PASS, `cargo deny check` PASS

---

## v3.00 (2026-04-09) — Deep Debt Cleanup IV: Dependency Evolution, Native Async Traits, Doc Ground Truth

### Dependency cleanup
- Removed unused `itertools` from `biomeos-core` (resolved 0.10/0.12 duplication)
- Removed unused `async-trait` from `biomeos-niche`, `biomeos-chimera`, `biomeos-test-utils`

### Async trait migration
- `BiomeOSStandardAPI` and `UniversalPrimalService` migrated from `#[async_trait]` to native `async fn in trait` (Edition 2024)
- Added `#[expect(async_fn_in_trait)]` with documented rationale (no `dyn Trait` usage)

### Hardcoding evolution
- `topology.rs` `get_socket_directories()`: hardcoded `/tmp/biomeos-{USER}` → `fallback_runtime_dir()` + `FALLBACK_RUNTIME_BASE`

### Code cleanup
- Deleted orphan `biomeos-graph/src/nucleus_executor.rs` (288 LOC, not compiled, stale imports)

### License harmonization
- `LICENSE-ORC`: `AGPL-3.0-only` → `AGPL-3.0-or-later` (now consistent with LICENSE, Cargo.toml, SPDX headers)
- `CURRENT_STATUS.md` Standards Compliance: `AGPL-3.0-only` → scyBorg Triple-Copyleft
- `docs/SPRING_NICHE_DEPLOYMENT_GUIDE.md`: `AGPL-3.0-only` → `AGPL-3.0-or-later`

### Root doc cleanup
- All root docs updated: version 2.99→3.00, date Apr 8→Apr 9, tests 7,695→7,724
- `specs/README.md` last-updated date April 1→April 9
- `specs/NEURAL_API_ROUTING_SPECIFICATION.md`: removed broken links to nonexistent specs, status updated from "Active Development" to "Implemented"
- `DOCUMENTATION.md` handoff section updated with April 2026 handoffs (v2.90–v3.00)

### Quality gates
- 7,724 tests (0 failures), clippy PASS, fmt PASS, doc PASS

---

## v2.99 (2026-04-08) — Deep Debt Overstep Cleanup III: Smart Refactors, Lint Hardening, Idiomatic Rust

### Smart refactors (3 large files)
| File | Before | After | Extracted Modules |
|------|--------|-------|-------------------|
| `biomeos-boot/src/rootfs/builder.rs` | 846 LOC | 12 LOC | `builder/types.rs`, `builder/image.rs`, `builder/install.rs`, `builder/configure.rs`, `builder_tests/{mod,dns,install}.rs` |
| `biomeos-graph/src/ai_advisor.rs` | 836 LOC | 53 LOC | `ai_advisor_core.rs`, `ai_advisor_discovery.rs`, `ai_advisor_local.rs`, `ai_advisor_types.rs`, `ai_advisor_tests.rs` |
| `biomeos-boot/src/bootable.rs` | 833 LOC | 24 LOC | `bootable/builder.rs`, `bootable/copy.rs`, `bootable/grub.rs`, `bootable/iso.rs`, `bootable/types.rs`, `bootable_tests.rs` |

### Lint hardening
- All remaining `#[allow(` attributes (4 total) migrated to `#[expect(` with documented reasons
- `cfg_attr(not(test), expect(...))` pattern used for test-conditional dead code
- `modification.rs` Clippy fixes: `pattern.clone()` → `*pattern` (Copy type), `expect()` → `unwrap_or_else(|| unreachable!())`
- `ai_advisor_core.rs`: `.map().unwrap_or(false)` → `.is_some_and()`
- `ai_advisor_local.rs`: unused `self` arguments acknowledged
- `ai_advisor_tests.rs`: `"".to_string()` → `String::new()`

### Comprehensive audit (clean)
- **Unsafe code**: 0 blocks/functions in production (verified)
- **Mocks in production**: 0 (all behind `#[cfg(test)]`)
- **TODO/FIXME/HACK**: 0
- **Hardcoded primal names**: 0 in production (all use `primal_names::*` constants; test fixtures acceptable)
- **External C deps**: Only transitive `linux-raw-sys` + `netlink-sys` (kernel interfaces, acceptable)
- **Commented-out code**: 5 lines in 2 files — intentional BEFORE/AFTER doc examples (kept)

### Tests
- **7,695** tests passing (0 failures)
- Zero clippy warnings

---

## v2.98 (2026-04-08) — GAP-MATRIX-11: BTSP Insecure Guard + Security Posture Wiring

### GAP-MATRIX-11 (Medium) — Socket naming alignment live-wired
- `validate_insecure_guard()` wired into **all 3 server startup paths**: `biomeos` main, `neural-api-server` binary, `NeuralApiServer::serve()` lifecycle
- `log_security_posture()` wired into all startup paths — operators see production/development/standalone mode on boot
- `tower` binary also wired with guard + posture logging
- `forwarding.rs` BTSP detection enhanced: logs security mode context (production warn when handshake not yet wired, development skip, authenticated pass)
- 5 new btsp_client tests: domain-stem family-scoped detection, extract from domain-stem, edge cases, guard smoke test, security mode variant, posture no-panic

### Tests
- **7,669** tests passing (0 failures)
- Zero clippy warnings

---

## v2.97 (2026-04-08) — Deep Debt Overstep Cleanup II: Safety Hardening, Smart Refactors, Agnostic Names

### Safety hardening
- `#![forbid(unsafe_code)]` added to **all 20+ binary entry points** (neural-api-server, neural-deploy, biomeos-rootfs, init, mkboot, verify-lineage, tower, biomeos-deploy, biomeos-verify, device_management_server, gaming-mesh, p2p-secure, harvest, all_demos, comprehensive_ecosystem_demo, ecosystem_health, integration_test_runner, songbird_universal_ui_demo, test_coverage)
- `biomeos/src/main.rs` conditional `cfg_attr(not(test), forbid(...))` upgraded to unconditional `#![forbid(unsafe_code)]`
- 6 submodule `#![deny(unsafe_code)]` attributes upgraded to `#![forbid(unsafe_code)]` for consistency

### Hardcoding → primal_names constants
- `niche.rs`: 8 template IDs (airspring, wetspring, neuralspring, hotspring, groundspring, healthspring, ludospring, petaltongue) and 8 deploy routing match arms → `primal_names::` constants

### Smart refactors (3 large files)
| File | Before | After | Extracted Modules |
|------|--------|-------|-------------------|
| `genome-deploy/src/lib.rs` | 860 LOC | 35 LOC | `types.rs`, `deployer.rs`, `tests/{mod,types_tests,deployer_tests,helpers}.rs` |
| `primal_orchestrator/orchestrator.rs` | 836 LOC | 36 LOC | `orchestrator_lifecycle.rs`, `orchestrator_health.rs`, `dependency_resolution.rs`, `orchestrator_tests.rs` |
| `neural_router/discovery.rs` | 843 LOC | 94 LOC | `discovery_registry.rs`, `discovery_primal.rs`, `discovery_composite.rs`, `discovery_tests.rs` |

### Dependency cleanup
- `biomeos-spore` self-referencing dev-dep: added explicit `version = "0.1.0"` to satisfy `cargo deny`
- blake3 `cc` build-dep verified: `pure` feature means no C compilation; `cc` crate is build-tool only

### Tests
- All tests passing (0 failures)
- Zero clippy warnings

---

## v2.96 (2026-04-08) — GAP-02 + GAP-09: Deploy Parser Unification & Wire Method Correction

### GAP-02 (Medium) — Deploy path unified for both graph formats
- `biomeos deploy` now tries `GraphLoader` (DeploymentGraph `[[graph.nodes]]`) first, falls back to `neural_graph::Graph` (`[[nodes]]`)
- `tower_atomic_bootstrap.toml` now loadable via `biomeos deploy --validate`
- 2 new tests: `test_run_neural_graph_format`, `test_run_neural_graph_dry_run`

### GAP-09 (Low) — Capability translation wire methods corrected
- Attribution domain translations in `defaults.rs` now emit wire methods matching sweetGrass v0.7.5 API
- `braid.create` → wire `braid.create` (was incorrectly mapping to `provenance.create_braid`)
- `braid.get` → wire `braid.get` (was incorrectly mapping to `provenance.get_braid`)
- Aligned with `config/capability_registry.toml` [translations.attribution] as source of truth

### Test stability
- `NeuralRouter::lazy_rescan_attempted` promoted to `pub(crate)` for test isolation
- 2 environment-dependent tests now disable lazy socket rescan to prevent interference from running primals
- Fixes flaky `test_discover_by_category_empty_registry_security` and `test_semantic_fallback_routes_through_capability_call`

### Tests
- **7,660** tests passing (0 failures)
- Zero clippy warnings

---

## v2.95 (2026-04-08) — Deep Debt Overstep Cleanup: Safety, Agnostic, Refactors, Dependencies

### Safety evolution
- `std::mem::forget(dir)` in `pathway_learner.rs` → safe TempDir ownership (return tuple)
- `#[forbid(unsafe_code)]` added to `biomeos-cli/src/bin/main.rs` binary crate root

### Hardcoding → capability-based / SSOT
- `enroll.rs:232` raw `"beardog"` literal → `primal_names::BEARDOG` constant
- `templates.rs:341` raw `"nestgate"` literal → `primal_names::NESTGATE` constant

### Mock isolation
- `biomeos-spore/test_support` gated behind `#[cfg(any(test, feature = "test-support"))]`
- Self-referencing dev-dep enables feature for integration tests only

### Stub evolution → real implementations
- `get_disk_serial()`: reads `/sys/block/*/serial` on Linux with device-model hash fallback
- `get_cpu_hash()`: non-Linux fallback derives hash from `ARCH+OS` instead of returning `"unknown-cpu"`
- MAC address: non-Linux fallback derives stable pseudo-MAC from hostname hash

### Dead code evolution
- `parse_constraints`/`parse_retry_policy` wired into `parse_node()` pipeline
- New `constraints: Option<NodeConstraints>` field on `PrimalNode` (serde-optional, backward compatible)
- `allow(dead_code)` suppressions removed from parser
- `allow(clippy::derive_partial_eq_without_eq)` → `expect(...)` with reason on `Operation`
- Unnecessary `allow`/`expect` removed from `PrimalNode` and `PrimalGraph`

### Smart refactors (3 large files)
- `server_lifecycle.rs` **859 → 101** LOC: extracted `bootstrap.rs`, `discovery_init.rs`, `listeners.rs`, `translation_startup.rs`
- `pathway_learner.rs` **857 → 217** LOC: extracted `pathway_analysis.rs`, `pathway_learner_tests.rs`
- `atomic_client.rs` **843 → 487** LOC: extracted `atomic_transport.rs`, `atomic_rpc.rs`, `atomic_discovery.rs`

### Dependency evolution
- `tar` default-features disabled → eliminates `xattr` crate and `rustix` 1.x duplicate
- Direct `getrandom` 0.2 dep removed from workspace; `biomeos-spore` uses `rand::random` for CSPRNG

### Tests
- **7,658** tests passing (0 failures)
- Zero clippy warnings

---

## v2.94 (2026-04-07) — GAP-MATRIX Second Wave: Error Propagation + Self-Discovery + Graph Unification

### GAP-MATRIX-07b: Proxy error propagation
- `forward_request()` now uses `try_call()` and preserves `IpcError::JsonRpcError` without `.context()` wrapping
- `dispatch()` extracts the original JSON-RPC error code via `downcast_ref::<IpcError>()` — callers can distinguish -32601 (primal rejected) from -32603 (internal/connection error)

### GAP-MATRIX-08: Self-discovery pollution
- `NeuralRouter` gains `self_socket_path` field, set at startup via `set_self_socket_path()`
- `lazy_rescan_sockets()` now excludes the Neural API's own socket, matching the initial-scan filter in `server_lifecycle.rs`

### GAP-MATRIX-02b: graph.list DeploymentGraph fallback
- `graph.list` now falls back to `biomeos_graph::GraphLoader::from_file()` when the `neural_graph::Graph` parser fails
- Bootstrap and deployment-format TOMLs always appear in graph listings

### Tests
- **4** new tests (dispatch error code propagation, self-socket exclusion, DeploymentGraph fallback listing, generic error fallback)
- **7,658** tests passing (0 failures)

---

## v2.91 (2026-04-06) — Large-File Refactors + Test Growth + Dep Audit

### Refactors
- Four large files smart-refactored: topology **869 → 433**, rendezvous **862 → 321**, verify **859 → 500**, orchestrator **855 → 427**

### Tests and quality
- **27** new tests (storage, networking, topology, capability, lifecycle)
- All **25** duplicate dependency roots confirmed transitive
- **7,638** tests passing

---

## v2.90 (2026-04-06) — Neural API Semantic Fallback + Provenance + Routing Tests

### Neural API and capabilities
- Neural API semantic method fallback: any `domain.operation` routes through `capability.call`
- **32** provenance trio capability translations (dag/commit/attribution domains)
- Composition health canonical namespace with **9** translations
- `birdsong.decrypt` / `encrypt` legacy aliases

### Tests
- **5** new routing tests

---

## v2.89 (2026-04-06) — Workspace Dep Governance + Test Refactors + Coverage

### Workspace and metadata
- Workspace dependency pins **22 → 2** (remaining pins are intentional version mismatches only); all dependencies centralized via `workspace = true`
- `biomeos-ui` workspace metadata aligned with the rest of the workspace

### Large-file refactors (tests extracted/merged)
- `socket_providers.rs` **884 → 484** lines (tests extracted)
- `protocol.rs` **878 → 448** lines (tests merged)

### Tests and quality
- Targeted tests added for five previously untested files: `health.rs`, `service/core.rs`, `definition.rs`, `ai_advisor.rs`, `fractal.rs`
- Library `eprintln!` audit: **3** occurrences verified acceptable
- **7,607** tests, **0** failures, **0** ignored (fully concurrent)

---

## v2.88 (2026-04-05) — Federation Tests + License + MSRV + Workspace Deps

### Tests
- Fixed **4** `vm_federation` test failures (reserved documentation addresses **192.0.2.x → 192.168.x**)

### Licensing and toolchain
- License **AGPL-3.0-only → AGPL-3.0-or-later** (scyBorg triple-copyleft)
- **`rust-version` 1.87** added to the workspace `Cargo.toml`

### Dependencies
- ~**150** local dependency pins migrated to **`workspace = true`**

---

## v2.87 (2026-04-03) — Deep Debt Evolution: Deprecated APIs Removed + Refactors + Tracing

### Deprecated discovery API removal
- Removed deprecated methods from `UniversalBiomeOSManager` (`discover_registry`, `discover_network_scan`, `discover_from_registry`, `discover_via_multicast`, `discover_orchestration_services`, `discover_multicast`); all callers migrated to `discover()`, `discover_via_dns()`, and `discover_by_capability()`
- `PrimalDiscoveryService` stubs removed; CLI discovery modes updated; zero `#[deprecated]` markers in the codebase

### Tests and large-file refactors
- 30+ new tests across protocol handlers, topology, manifest/storage, networking services, and atomic client
- `dns_sd.rs` refactored with tests extracted to `dns_sd_tests.rs`
- `tower_orchestration.rs` refactored with tests extracted to `tower_orchestration_tests.rs`

### Observability and documentation
- CLI monitor handlers: `eprintln!` → `tracing` (`warn!` / structured logging)
- Broken intra-doc links fixed (e.g. `primal_client.rs` cross-references)

### Verified
- Coverage: 90.08% line / 90.85% function / 89.89% region (llvm-cov workspace)
- Quality gates: zero TODO/FIXME, zero `unsafe` in production, zero deprecated APIs, capability-based discovery compliant
- Test suite wall time ~93s (down from ~141s in v2.85 wave)

---

## v2.86 (2026-04-03) — Capability-Based Discovery Compliance

- Full migration per `CAPABILITY_BASED_DISCOVERY_STANDARD.md` v1.2.0 — method namespaces, identity-based discovery helpers, and primal-named clients/fields evolved to capability-domain discovery (`discover_provider_socket`, `SecurityProviderClient`, `security_client.rs`, `security_jwt_client.rs`, etc.)
- Post-migration audit: no primal-named discovery functions or socket fields in routing code; taxonomy and env configuration remain the supported surfaces

---

## v2.85 (2026-04-02) — Build/Test Performance

- Test suite wall time **141s → ~93s** (~34% faster)
- All test sleeps eliminated (`pending()`, `tokio::time::advance`, readiness signals, `yield_now()`)
- Dependencies trimmed (`thiserror` 2.x alignment, `rand` 0.9, removal of unused crates); production retry/backoff made configurable where needed
- Additional `#[ignore]` tests unlocked for concurrent execution; suite remains fully concurrent (zero `serial_test`)

---

## v2.84 (2026-04-02) — Deep Debt Evolution: Coverage + Large-File Refactors

- **500+ new tests** pushing the workspace past **90%+ coverage** targets on line/function/region metrics
- **7 large files** smart-refactored (deployment_mode, networking split, model cache, sovereignty_guardian, live_discovery, neural agents, continuous graph) with tests colocated in `*_tests.rs` modules
- Hardcoding evolved: loopback discovery behind `BIOMEOS_ALLOW_LOOPBACK_DISCOVERY`, URL patterns use `{HOST}:{PORT}` placeholders; production mocks audit clean

---

## v2.83 (2026-04-02) — primalSpring Audit Response

- `cargo clippy -D warnings` clean across workspace (deprecated call sites in tests addressed, examples migrated to `discover()`)
- Narrative "DEEP DEBT" audit comments cleaned (primalSpring alignment)
- **`redb` policy** documented: retained for graph-local metrics with explicit rationale; `deny.toml` advisories documented where upstream blocks removal

---

## v2.82 (2026-04-01) — Deep Debt Evolution: Capability-Based Discovery + Smart Refactoring

### Coverage Push (Wave 1)
- Coverage improved from 88.95% to 89.11% lines, 90.10% functions
- `model_cache.rs` consolidated: ~170 LOC of untestable duplicate code eliminated by delegating `run()` to `run_with_config()` variants
- New tests for `plasmodium.rs` (rich gate/compute/GPU formatting), `nucleus_tests2.rs` (7 new tests), `neural_api.rs` (3 config tests)

### Smart File Refactoring (Wave 2)
- `ai_advisor.rs` 956 → 769 lines (tests → `ai_advisor_tests.rs`)
- `engine_tests2.rs` 935 → 707 lines (tier-2 integration → `engine_tests3.rs` 248 lines)
- `routing.rs` 921 → 421 lines (tests → `routing_tests.rs` 499 lines)
- `paths.rs` 912 → 598 lines (tests → `paths_tests.rs` 319 lines)

### Unsafe Code Elimination (Wave 3)
- Removed unused `env_helpers.rs` containing 2 `unsafe` blocks (`set_var`/`remove_var`)
- Upgraded `biomeos-test-utils` from `#![deny(unsafe_code)]` to `#![forbid(unsafe_code)]`

### Capability-Based Evolution (Wave 4)
- `enroll.rs`: `--beardog-socket` → `--security-provider-socket` (with backward-compat alias), socket names resolved via `CapabilityTaxonomy::resolve_to_primal("encryption")` instead of hardcoded `BEARDOG`
- `verify_lineage.rs`: `beardog` variable → `security_client` (capability-agnostic naming)
- `spore.rs`: Hardcoded `"primals/beardog"`, `"primals/songbird"` → dynamic `CORE_PRIMALS` iteration
- `PrimalDiscoveryService`: 5 stub methods marked `#[deprecated]` with migration guidance
- `UniversalBiomeOSManager::discover()`: Wired to real `SocketDiscovery` 5-tier protocol (was returning empty `Vec`)
- `live_service.rs`: Discovery loop simplified from 3 deprecated calls to single `discover()` invocation

### Dependency Governance (Wave 5)
- `tower` 0.4 → 0.5 workspace alignment in `biomeos-api`
- `tokio` explicit version → workspace dep in `biomeos-graph`
- `build.rs` date shell-out (`/usr/bin/date`) → pure Rust `SystemTime` UTC formatting

---

## v2.81 (2026-03-31) — Fully Concurrent Testing + BM-04/05 Wiring + TCP-only + Gate Routing

### `#[serial]` Elimination — Fully Concurrent Test Suite
- Systematically refactored all environment-variable-reading production functions with parameterized `_with`/`_in`/`from_env_values` variants
- All tests inject configuration directly — zero `std::env::set_var`/`remove_var` mutations in test code
- Removed `serial_test` dependency from all `Cargo.toml` files
- Removed all `TestEnvGuard`/`set_test_env`/`remove_test_env` usage from consumer crates
- 7,212 tests pass fully concurrent at `RUST_TEST_THREADS=16`

### BM-04: Capability Registration Timing (RESOLVED)
- `topology.rescan` JSON-RPC method wired and dispatched
- Lazy rescan on first `capability.call` miss via `discover_capability()` → `lazy_rescan_sockets()`
- `rescan_primals()` resets lazy flag for subsequent misses

### BM-05: Probe Response Format (RESOLVED)
- `extract_capabilities_from_response()` in `cap_probe.rs` handles 5 wire formats (A: flat string array, B: object array, C: method_info, D: semantic_mappings, E: provided_capabilities)
- Unrecognized formats logged at `warn!` level (not `debug!`)
- Probe timeout centralized to `timeouts::PROBE_TIMEOUT` constant

### TCP-only API Mode (CLI wired)
- `biomeos neural-api --port PORT` enables TCP alongside UDS
- `biomeos neural-api --port PORT --tcp-only` skips UDS entirely (mobile/SELinux substrates)
- `NeuralApiServer::with_tcp_port()` and `with_tcp_only()` builder methods
- `serve()` uses `tokio::select!` across UDS and TCP listeners

### Cross-Gate `capability.call` Routing (RESOLVED)
- `CapabilityHandler` and `InferenceHandler` now share the same `Arc<GateRegistry>`
- `capability.call` with `gate` parameter forwards to remote biomeOS instance
- `GateRegistry::resolve()` maps gate names to transport endpoints

### `mem::forget` Elimination
- `primal_adapter/types.rs`: Child process stored in `PrimalAdapter` struct
- `primal_launcher.rs`: `PrimalInstance` holds `tokio::process::Child`
- `neural_executor.rs`: Spawned tasks tracked via `JoinHandle` in `ExecutionContext`
- `rootfs/builder.rs`: `NbdGuard` stored in `RootFsBuilder` with explicit detach

### Hardcoded Evolution
- `CORE_PRIMALS` iteration replaced with dynamic socket directory scanning (`local_gate.rs`, `checks_primal.rs`)
- Hardcoded spring names in `capability_domains.rs` replaced with `primal_names` constants
- `is_known_primal` gate removed — registration driven solely by capability probe
- `SQUIRREL` AI fallback removed — capability-based AI provider discovery
- UID "1000" fallback removed from 4 sites — proper resolution via env/`/proc/self`/graceful skip

### Production Stubs Completed
- `start_monitoring()` uncommented and wired in `live_service.rs`
- Interactive mode in `execute_command_integration` returns explicit error

### Verified
- `cargo clippy --all-targets --all-features -- -D warnings`: 0 warnings
- `cargo fmt --all -- --check`: clean
- `cargo test --all`: 7,212 passed, 0 failures
- SPDX license headers: 100% coverage on all `.rs` files

## v2.80 (2026-03-30) — Deep Debt Completion + Dependency Governance + Smart Refactoring

### Path Centralization (Hardcoded → SystemPaths)
- `beacon_genetics/capability.rs`: Replaced manual XDG/UID/temp fallback in `NeuralApiCapabilityCaller::default_socket()` and `DirectBeardogCaller::default_socket()` with `SystemPaths::new_lazy().primal_socket()`
- `primal-sdk/discovery.rs`: Replaced 5-tier socket resolution (incl. `/proc/self` UID and Android paths) with `SystemPaths::new_lazy().runtime_dir()` + `BIOMEOS_SOCKET_DIR` override
- `model_cache/cache.rs`: Replaced hardcoded `$HOME/.biomeos/model-cache` with `SystemPaths::new_lazy().cache_dir().join("models")` — XDG-compliant

### Smart Refactoring
- **`graph.rs` (953 LOC) → 4 focused modules**: `graph/mod.rs` (types, CRUD, status), `graph/execute.rs` (sequential execution, capability registration), `graph/continuous.rs` (session lifecycle), `graph/pipeline.rs` (streaming execution)
- Cohesive files (`sovereignty_guardian.rs` 898 LOC, `continuous.rs` 845 LOC) left as-is — smart refactoring, not mechanical splitting
- All files under 1000 LOC (largest: 970, a test file)

### Dependency Governance
- **11 unused workspace deps removed**: `tower-http`, `bincode`, `tungstenite`, `tokio-tungstenite`, `dotenvy`, `temp-env`, `mdbook`, `validator`, `num_cpus`, `env_logger`, `regex`
- **hostname consolidated**: `hostname` crate (0.3 + 0.4) fully replaced by `gethostname` (0.5) via workspace dep — single hostname resolution crate
- **Code duplication eliminated**: `discover_primal_endpoint()` (40 LOC duplicate of `AtomicClient::discover()`) → 3-line delegation

### Doctest Fixes
- Fixed `.await` on synchronous functions in doctests: `primal_adapter/mod.rs`, `biomeos-ui/src/lib.rs`

### Verified
- 0 test failures across entire workspace
- `cargo fmt --check` clean
- `cargo clippy --workspace --all-targets` 0 errors
- `cargo audit` 0 vulnerabilities (3 transitive unmaintained warnings — upstream only)
- `hostname` crate fully eliminated from dependency tree

## v2.79 (2026-03-30) — ludoSpring V35 Gap Resolution + Deep Debt Evolution

### P0: Primal Auto-Discovery (ludoSpring V35 blocker)
- **Auto-discovery at startup**: biomeOS scans `$XDG_RUNTIME_DIR/biomeos/` for Unix sockets, probes each via `capabilities.list` JSON-RPC, registers discovered capabilities with the Neural Router
- **`topology.rescan`**: On-demand re-discovery method for existing-system adaptation — deploy biomeOS into a running environment and rescan
- **Three convergent registration paths**: startup auto-discovery, `capability.register`/`route.register` (manual/programmatic), `topology.rescan` (on-demand). All converge at the same `NeuralRouter`

### P2: Nucleus vs. Runtime Graph Separation
- **Nucleus graphs**: Built-in graphs (bootstrap, health, routing) in `graphs/` directory — compiled into the deployment
- **Runtime graphs**: Consumer-deployed compositions via `graph.save` API → `runtime_graphs/` directory
- **`resolve_graph_path`**: All graph operations (`execute`, `get`, `list`, `start_continuous`, `execute_pipeline`, `suggest_optimizations`) search runtime first, then nucleus
- **`graph.list`**: Returns tier metadata (`"runtime"` vs `"nucleus"`) for each graph

### P2: Continuous Executor Wiring
- **Real capability routing**: Node executor extracts `capability` from `GraphNode`, resolves domain via `NeuralRouter::get_capability_providers`, forwards JSON-RPC request via `router.forward_request`
- **Graceful degradation**: Optional nodes (`!node.required`) marked `"degraded"` on failure; required nodes propagate errors. Nodes without capability marked `"passthrough"`, without provider marked `"skipped"`

### P3: Health Endpoints (SEMANTIC_METHOD_NAMING_STANDARD compliance)
- **`health.check`**: Detailed status including mode, capability count, family ID, version
- **`health.liveness`**: Minimal probe confirming process is alive
- **`health.readiness`**: Bootstrap-aware readiness (checks capability registration)

### Deep Debt Evolution
- **`unused_async` cleanup**: 66→24 warnings — converted unnecessarily-async functions to sync across all workspace crates (`UniversalBiomeOSManager`, `PrimalDiscoveryService`, `MetricsCollector`, boot/deploy/federation helpers)
- **`#[allow()]` → `#[expect()]`**: All instances migrated with documented `reason` attributes per Rust 2024 idiom
- **disk.rs placeholder evolved**: Non-Linux fallback now uses `rustix::fs::statvfs` for real disk metrics (pure Rust, works on macOS/BSD)
- **Silent error evolved**: `unwrap_or_default()` on `/proc/mounts` → proper `BiomeError::internal_error` propagation
- **Clippy pedantic auto-fix**: `doc_markdown`, `must_use_candidate`, `format!` string, `unnecessary_struct_repetition` — bulk-fixed across workspace (1804→1127 warnings)

### Verified
- 0 `TODO`/`FIXME`/`HACK`/`XXX` in production code
- 0 `todo!()`/`unimplemented!()` macros
- 0 production mocks (all mock/stub references in test code only)
- All hardcoded primal names in `primal_names.rs` constants or test assertions
- All ports env-driven with defaults
- Pure Rust dependency stack (rustix, etcetera, ureq — 0 C dependencies)
- Unsafe code: 2 instances in test-utils only (Rust 2024 `set_var` requirement, mutex-protected)
- All files under 1000 LOC

## v2.78 (2026-03-29) — Blocking Debt Resolved + AI Routing Evolution + Smart Refactoring

### Blocking Debt Resolved (all 4)
- **B-1 Graph rollback**: Real checkpoint/restore with reverse topological lifecycle.stop + capability.unregister — replaces former no-op
- **B-2 DNS discovery**: mDNS/DNS-SD (RFC 6762) over `_biomeos._tcp.local` with SRV/TXT parsing, health probes, and LAN fallback
- **B-3 Remote primal acquisition**: GitHub releases (curl subprocess) + HTTP downloads (hyper pure Rust) + SHA256 verification + XDG cache
- **B-4 Federation manifest deployment**: YAML manifest parsing, topology validation (acyclic trust graph), per-gate JSON-RPC `federation.configure` + `federation.join`

### Evolved
- **AI module**: Removed embedded intent classifier / recommendation engine (565→395 lines). AI capabilities now route to Squirrel via `capability.discover { domain: "ai" }` at runtime — biomeOS deployable with ecoBins alone, users tag in AI primal on demand
- **capability.discover**: Accepts both `capability` and `domain` parameter names for primalSpring cross-transport compatibility
- **Health check (S-2)**: Deploy-graph health path evolved from socket-existence to real JSON-RPC `health.liveness` probes with 3s timeout
- **Harvest tool (S-3)**: GitHub acquisition implemented — curl + asset matching + SHA256 checksum + manifest provenance
- **capabilities.list**: Added canonical route alias alongside `capability.list` per SEMANTIC_METHOD_NAMING_STANDARD
- **boot/init.rs network config**: Replaced placeholder with loopback verification; network management delegated to Songbird
- **blake3 ecoBin compliance**: Platypus chimera evolved to `blake3 { features = ["pure"] }` — zero C code paths
- **All `Future:` comments**: Evolved to either real implementations or documented architectural delegation

### Refactored
- **discovery.rs** (1128→467 lines): Extracted `dns_sd` module into `discovery/dns_sd.rs` (663 lines)
- **primal_registry/mod.rs** (1150→823 lines): Extracted remote acquisition into `primal_registry/remote.rs` (337 lines)
- Zero files over 1000 LOC in workspace

### Removed
- **tokio-process 0.2**: Dead dependency (listed but never imported) removed from biomeos-deploy
- **Embedded AI types**: `AIRecommendation`, `Priority`, `QueryIntent`, `AIAction`, `AIResponse` — AI policy belongs in Squirrel, not biomeOS
- **GeneticAccessKey String alias**: Consolidated to single struct definition in types.rs

### Added
- `SECURITY.md`: Vulnerability disclosure policy, supported versions, security design principles
- `unsafe_code = "deny"` at workspace level (overridable by `#[expect]` in test-only env helpers)

### Metrics
- **7,204 tests**, 0 failures, 134 ignored, 0 Clippy warnings, 0 files >1000 LOC, 0 blocking debt

## v2.77 (2026-03-28) — Deep Audit + DI Evolution + Cleanup

### Evolved
- **CapabilityRegistry DI**: New `with_socket_path()` constructor enables explicit socket injection. All 10 socket-based tests in `capability_registry_tests2` evolved from `XDG_RUNTIME_DIR` env-var mutation to DI — eliminates parallel test race conditions permanently.
- **Infallible error handling**: `biomeos-federation` `Capability::from_str` / `from_tags` evolved from `.expect("infallible")` to `match never {}` exhaustive pattern.
- **Hardcoded primal names**: `trust.rs`, `beardog.rs`, `primal_spawner.rs`, `orchestrator.rs` — string literals replaced with `primal_names::*` constants.

### Removed
- Commented-out legacy code in `universal_biomeos_manager/{ai,runtime,service}.rs` — ToadStool `ClientRegistry` blocks removed (git history preserves intent).

### Fixed
- Stale `exclude = ["validation"]` in root `Cargo.toml` → accurate `["tools", "tools/harvest"]`.
- `deployments/basement-hpc/README.md`: hardcoded home-directory paths → `$BIOMEOS_REPO`.

### Added
- Doc-tests on `identifiers.rs`, `error/core.rs`, `paths.rs`, `config/mod.rs`, `transport.rs`, `atomic_client.rs`, `capability.rs`.

### Metrics
- **7,209 tests**, 0 failures, 135 ignored, 0 Clippy warnings

## v2.76 (2026-03-28) — Deep Debt: Engine Refactor + Convention-Based Socket Env

### Refactored
- **socket_discovery/engine.rs** (916→423+497 lines): Extracted transport probes, filesystem discovery, manifest/registry sources, and transport verification into `engine_probes.rs`. Public API orchestration stays in `engine.rs`.
- **nucleus.rs**: Evolved hardcoded per-primal `.env("BEARDOG_SOCKET", ...)` / `.env("TOADSTOOL_SOCKET", ...)` / `.env("SQUIRREL_SOCKET", ...)` to convention-based `socket_env_key()`. Every primal now gets its self-socket env key via the same derivation rule.
- **trust.rs, http_client.rs, beardog.rs**: Replaced literal `"BEARDOG_SOCKET"` / `"SONGBIRD_SOCKET"` env var reads with `socket_env_key()` calls.

### Removed
- Unused workspace dependencies `rfd` (native file dialogs, C deps) and `image` (unused by any member crate).

### Improved
- **biomeos-test-utils**: Documented `#![allow(clippy::expect_used, clippy::unwrap_used)]` with reason — `#![expect]` not applicable since non-test surface has zero unwrap/expect calls.

### Metrics
- **7,202 tests**, 0 failures, 0 Clippy warnings

## v2.75 (2026-03-28) — Cross-Gate Federation Graphs + Inference Scheduling

### Cross-gate deployment graphs
- New `graphs/cross_gate_tower.toml`: first real cross-gate deployment graph exercising `gate = "gate2"`, `[graph.env]` gate endpoints, `route.register` batch registration, and `forward_to_remote_gate()` validation
- New `graphs/cross_gate_pixel.toml`: ARM64 Pixel cross-gate Tower deployment with abstract socket + TCP transport, `route.register` for mobile capabilities
- 3 new integration tests: `cross_gate_tower_toml_parses_and_wires_registry`, `cross_gate_tower_toml_route_register_nodes`, `cross_gate_pixel_toml_parses_and_wires_registry`

### Inference scheduling (model orchestration)
- New `handlers/inference.rs`: `InferenceHandler` with VRAM-aware GPU gate scheduling
- `inference.schedule` JSON-RPC method: accepts model + prompt, probes gates for `compute.capabilities`, selects best gate by VRAM, forwards `ai.query` via `capability.call`
- `inference.gates` JSON-RPC method: lists all registered gates with GPU capabilities and availability
- VRAM estimation heuristics: model name parsing (70b→40GB, 7b→6GB, etc.) + size hints (large/small/mini)
- `GateRegistry::gate_names()` added for gate enumeration
- 7 new tests (VRAM estimation, gate listing, construction, prompt validation)
- Wired into `NeuralApiServer` routing table: `inference.schedule`, `inference.gates`

### Stale reference cleanup
- `nucleus.rs`: `docs/handoffs/` → `wateringHole/handoffs/` (2 code comments)
- `specs/EVOLUTION_ROADMAP.md`, `specs/MESH_IPC_METHODS_SPEC.md`: updated handoff paths
- CHANGELOG fossil references preserved (historical record)

### Metrics
- Tests: 7,192 → **7,202** (+10 new: 3 cross-gate graph parsing, 7 inference handler)

