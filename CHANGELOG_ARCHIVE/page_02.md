# CHANGELOG ARCHIVE — page 2 of 7

## v3.79 (2026-05-27) — Wave 55 Gateway Completion

### Signal graph sync (primalSpring conventions)
- `nest_ingest_spore.toml`: `dag_session` and `ledger_entry` set to
  `required = false` — graceful degradation when provenance trio unavailable.
- Added `[graph.bonding_policy]` block (`bond_type = "Ionic"`,
  `trust_model = "MethodGate"`) per primalSpring `btsp_enforced` security model.
- Added `pseudospore_version = "2.0"` and `era = "stadial"` to
  `[graph.metadata]`.
- `store_content` node capabilities extended with `storage.store` alongside
  `content.put` (both are valid NestGate entry points).
- `attribution_braid` `by_capability` changed from `"commit"` to
  `"attribution"` (aligns with primalSpring fragment definition).

### Content path passed to signal dispatch
- `Envelope` struct gains `pseudospore_dir: PathBuf`.
- `to_params()` now includes `"source_dir"` so NestGate's `store_content`
  node can access the actual artifact files during signal execution.
- `config/signal_tools.toml` updated with `source_dir` parameter.

### Emit pipeline via signal graph (NC-1.2)
- New `graphs/signals/nest_emit_spore.toml`: 3-node sequential pipeline
  (retrieve_content → resolve_braid → sign_emission). Signal tier: `nest`.
- `routing.rs` `NucleusEmitSpore` changed from direct `capability.call` to
  `signal.dispatch` with `nest.emit_spore` graph (mirrors ingest pattern).
- `run_emit()` in CLI now dispatches via `signal.dispatch` instead of
  direct `nucleus.emit_spore` JSON-RPC method.
- `config/signal_tools.toml`: added `nest.emit_spore` tool definition.
- Signal graph count: 19 (up from 18).

### Receipt shape alignment
- `write_receipt()` now uses `extract_receipt_field()` with multi-path
  fallback: tries `/receipt/{field}`, then `/execution/nodes/{node}/result/{field}`,
  then defaults to `"pending"`.
- Receipt now records `execution_id` from the signal dispatch response
  so callers can poll for async completion.
- Aligned with actual `signal.dispatch` response envelope:
  `{ signal, graph_id, execution: { execution_id, ... } }`.

### NC-1.4 blocker documented
- `pseudospore-core` crate does not exist anywhere in the monorepo.
  Canonical API is `litho_core::pseudospore::PseudoSporeManifest` at
  `gardens/lithoSpore/crates/litho-core/src/pseudospore.rs`.
- Module and function doc comments updated to document the blocker and
  the actual API surface (`load_pseudospore`, `verify_checksums`).

### Tests
- 3 new receipt tests (execution envelope, receipt envelope, field priority).
- Signal dispatch test count assertions updated 18→19.
- Test count: 8,038 (up from 8,036). 0 failures, 0 clippy warnings.

## v3.78 (2026-05-27) — Deep Debt Cleanup

### Hardcoded primal names eliminated
- `capability_translation/socket.rs`: `DOMAIN_PRIMAL_BOOTSTRAP` table and
  `dual_socket_primals()` now use `primal_names::{TOADSTOOL, NESTGATE, BEARDOG,
  SONGBIRD, SKUNKBAT}` constants instead of string literals.
- `neural_router/composition.rs`: `from_provider()` match arms and all 7
  canonical `CompositionPattern` registrations now use `primal_names::` constants.
  Removed primal-name domain aliases (`"toadstool"`, `"squirrel"`) from
  `classify()` — the `from_provider()` fallthrough handles them correctly.

### Large file refactoring
- `method_gate/mod.rs` (961→328 lines): 59 tests extracted to `tests.rs`.
- `constants/mod.rs` (852→540 lines): 35 tests extracted to `tests.rs`.

### Live discovery REST routes
- Wired 3 new endpoints in `biomeos-api`:
  - `GET /api/v1/discovery/primals` — scan all sockets, return reachable primals
  - `GET /api/v1/discovery/capability/:domain` — filter by capability domain
  - `GET /api/v1/discovery/type/:primal_type` — filter by primary type
- Removed module-level `#![expect(dead_code)]` and resolved the TODO in
  `live_discovery.rs`.

### Deferred items (upstream blocked)
- `SporeInstantiate` in `routing.rs`: scaffold correctly forwards to graph
  executor with `_deferred` flag — blocked on lithoSpore Tier 3 VM provisioning.
- Multicast I/O in `discovery_bootstrap.rs`: deferred until cross-gate
  deployments require it.

## v3.77 (2026-05-27) — NUCLEUS Spore Gateway (NC-1.1, NC-1.2)

### NUCLEUS ingest/emit subcommands (Wave 55 critical blocker)
- **`biomeos nucleus ingest <pseudospore-dir>`**: New subcommand orchestrating
  the 6-step NUCLEUS spore ingest pipeline via `nest_ingest_spore` signal graph:
  validate envelope → store (NestGate) → DAG session (rhizoCrypt) → ledger entry
  (loamSpine) → attribution braid (sweetGrass) → sign receipt (BearDog).
  Writes `receipts/nucleus_ingest.toml` with all trio IDs.
- **`biomeos nucleus emit <spore-id>`**: Reverse of ingest — retrieve from
  NestGate, package envelope, sign braid. Writes `emit_manifest.json`.
- `Mode::Nucleus` refactored from flat args to `NucleusCommand { Start, Ingest,
  Emit }` subcommand tree. `biomeos nucleus start` preserves the existing
  NUCLEUS orchestrator behavior. Follows the RootPulse subcommand pattern.
- Envelope validation: `liveSpore.json` schema check, `scope.toml` extraction,
  BLAKE3 data manifest verification. NC-1.4 blocker: canonical API is
  `litho_core::pseudospore` (not a standalone crate yet). Local stub in use.

### Neural API wiring (NC-1.2)
- `nucleus.ingest_spore` / `nucleus.ingest` routes added to route table,
  dispatching through `signal.dispatch` → `nest_ingest_spore` signal graph.
- `nucleus.emit_spore` / `nucleus.emit` routes added, forwarding through
  `capability.call` to NestGate `storage.retrieve`.
- Method count: 462 (up from 460).

### Signal graph
- New `graphs/signals/nest_ingest_spore.toml`: 6-node sequential pipeline
  (validate_envelope → store_content → dag_session → ledger_entry →
  attribution_braid → sign_receipt). Signal tier: `nest`.
- `config/signal_tools.toml`: added `nest.ingest_spore` tool definition with
  parameters (scope_id, data_file_count, checksums, manifest) and returns.
- Signal graph count: 18 (up from 17).

### Tests
- 7 new envelope validation unit tests (missing dir, missing manifest, valid
  envelope, scope.toml, BLAKE3 mismatch, params serialization, receipt writing).
- 3 new CLI parser tests (nucleus start, ingest, emit subcommands).
- Signal dispatch test count assertions updated 17→18.
- Test count: 8,036 (up from 8,026). 0 failures, 0 clippy warnings.

## v3.76 (2026-05-26) — UniBin Naming: `biomeos-cli` binary → `biome`

### Binary rename (Wave 52 upstream ask)
- `crates/biomeos-cli/Cargo.toml` `[[bin]]` name changed from `biomeos-cli` to
  `biome`. The crate name stays `biomeos-cli` (Rust module name unchanged).
- This eliminates pipeline aliasing in primalSpring's plasmidBin harvest:
  `biomeos` (the primal binary from UniBin) is the sole artifact; `biome` is
  the management CLI helper that is NOT shipped as a release asset.
- Clap `#[command(name)]` updated to `biome`.
- `biomeos-spore` manifest `created_by` string: `biomeos-cli` → `biomeos`.
- UniBin binary `biomeos` (from `crates/biomeos/`) is unchanged — it remains
  the canonical primal binary per UniBin standard.
- Test count: 8,026 (0 failures), clippy: 0 warnings.

## v3.75 (2026-05-25) — Wave 49 Ecosystem Tightening + Cross-Gate Routing

### Wave 49 doc tightening
- Binary discovery order: `plasmidBin/` (canonical) listed first, `target/release/`
  marked as dev fallback across README, QUICK_START, scripts/README.
- `plasmidBin/MANIFEST.md`: removed stale `cp target/release/...` instructions.
  Harvest tool is the canonical path per post-primordial mandate.
- Root doc refresh: version stamps synced to v3.75 across all 8 docs, dates to
  May 25, graph count reconciled to 43, specs count to 22, deny.toml ban list
  to 16, test count to 8,026.
- `START_HERE.md` header was badly stale (v3.73 / 4,303 tests) — synced to v3.75.
- `EVOLUTION_ROADMAP.md` §5 metrics updated from v3.23 to v3.75 (TODO 0→1 tracked,
  deny bans 15→16, tests 7,859→8,026, plasmidBin discovery added).
- `EVOLUTION_ROADMAP.md` §10: cross-gate dispatch via Songbird checked off (v3.75).
- NestGate "Upstream boolean fix" removed — evolved as of Bypass 3.
- `chimeras/README.md`: removed non-existent `mycorrhiza/` and `tardigrade/` dirs.
- Removed unused `examples/universal_ui_config*.yaml` (HTTP localhost model, zero refs).
- `specs/NUCLEUS_ATOMIC_COMPOSITION.md`: replaced references to removed shell scripts
  with current `biomeos nucleus start` commands.
- `crates/biomeos-boot/src/initramfs.rs`: removed reference to non-existent
  `scripts/prepare-kernel.sh` in error message.

### Cross-gate routing: Songbird mesh dispatch (v3.75 code, 2026-05-24)

### capability.call → Songbird mesh dispatch (Wave 211 integration)
- `try_relay_dispatch()` replaced with `try_songbird_mesh_dispatch()` — uses
  Songbird's unified `capability.call { capability, operation, params, routing: "any" }`
  instead of the legacy 2-step `relay.allocate` + custom forward protocol.
  Songbird handles local UDS dispatch + remote mesh TCP + TURN relay fallback
  transparently.
- Mesh fallback added to both the translation path and direct discovery path:
  when `discover_capability()` finds no local provider, biomeOS now tries
  Songbird mesh dispatch before returning an error. This enables multi-gate
  NUCLEUS compositions where primals on remote gates are reached via Songbird's
  mesh peer network.
- Inner result unwrapping: Songbird wraps responses as `{ provider, gate, result }`;
  biomeOS extracts the inner `result` for transparent consumer experience.
- Routing trace records `songbird_mesh` as provider when mesh dispatch is used.

### Routing contract updated
- `specs/CAPABILITY_CALL_ROUTING_CONTRACT.md` documents the Songbird mesh
  dispatch tier including the `{ capability, operation, params, routing }` wire
  contract and response unwrapping semantics.

### Test count: 1315

## v3.74 (2026-05-24) — Wave 47 Audit: Shadow Deploy Membrane Gate

### `composition.deploy.shadow` membrane validation
- Shadow deploy (dry-run) now validates membrane-model graphs with the same
  `validate_membrane_graph()` gate used by live deploy. Previously membrane
  violations were only caught on `composition.deploy` / `graph.execute` but
  not on the shadow path, meaning `composition.deploy.shadow` would report
  `valid: true` for graphs that live deploy would reject.
- `validate_membrane_graph()` visibility elevated to `pub(super)` so both
  `execute.rs` and `validation.rs` can call it.
- 1 new test: `shadow_deploy_membrane_graph_flags_compute_violations`.

### Test count: 1315 (+1 from v3.73)

## v3.73 (2026-05-24) — Deep Debt: Capability-Based Discovery + weights/ Refactor

### Composition handlers evolved to capability-domain discovery
- `composition.status` pipelines now detect content/compute readiness by
  capability domain (`storage.`, `dag.`, `compute.`, etc.) instead of
  hardcoded primal names (`nestgate`, `rhizocrypt`, `toadstool`).
- `composition.health` subsystem detection uses capability domains
  (TOWER_DOMAINS, NODE_DOMAINS, NEST_DOMAINS, MESH_DOMAINS) instead of
  env-var primal name fallbacks. Mesh provider discovered by `discovery.*`/`relay.*`
  capability rather than `BIOMEOS_NETWORK_PROVIDER`.

### `weights.rs` (879L) → `weights/` submodule directory
- `weights/scoring.rs` — `ProviderWeight`, EWMA, circuit breaker, score function
- `weights/store.rs` — `RoutingWeightTable`, redb persistence, provider selection
- `weights/utilization.rs` — `CapabilityUtilizationTracker`, method-level tracking
- `weights/mod.rs` — re-exports + all 22 tests preserved
- Production files all under 300 lines.

### Port helpers renamed to capability-oriented
- `security_port()` / `security_port_from()` replace `beardog_port()` / `beardog_port_from()`
- `relay_port()` / `relay_port_from()` replace `songbird_port()` / `songbird_port_from()`
- Backward-compatible `#[doc(hidden)]` aliases retained.

### Socket alias table evolved
- `DOMAIN_PRIMAL_BOOTSTRAP` replaces `DOMAIN_SOCKET_ALIASES` — maps capability
  domains to default primal names (bootstrap-only, superseded by `primal.announce`).
- Bidirectional lookup: domain → primal for socket resolution.

### Test count: 1314

## v3.72 (2026-05-24) — Wave 47: Normalize health.check to "alive"

### health.check status normalization
- `health.check` now returns `"status": "alive"` instead of `"status": "healthy"`,
  aligning with `health.liveness`, the DEPLOYMENT_BEHAVIOR_STANDARD, and all
  other primals. Health sweeps checking `jq -r .status == "alive"` now pass
  uniformly across both `health.liveness` and `health.check` on the API socket.
- Consumer-side tolerance (`neural_executor_node_impls.rs`) retained: accepts
  "alive", "healthy", or "ok" from external primals for defense-in-depth.

### Test count: 1314

## v3.71 (2026-05-23) — Wave 46: Membrane Composition Live Execution

### `composition_model = "membrane"` live execution path
- `composition.deploy(graph)` now enforces membrane-specific constraints when
  a graph declares `composition_model = "membrane"`:
  - Validates all nodes belong to membrane-appropriate domains (orchestration,
    security, crypto, discovery, defense, content, network, relay,
    communication, presence, graph).
  - Rejects compute/nest-storage/meta-tier primals with actionable error messages.
- `validate_membrane_graph()` — domain-level node validation for membrane topology.
- 3 new tests: graph parse + validation pass, compute node rejection, full
  `membrane_deploy.toml` E2E parse.

### `membrane_tower` composition pattern
- Registered in `CompositionPatternRegistry::with_canonical_patterns()` (7th pattern).
- Declares: biomeos → beardog → songbird → skunkbat → nestgate pipeline with
  crypto/relay/defense/content method surface.
- Backed by `graphs/membrane_deploy.toml`.

### `graphs/membrane_deploy.toml` — biomeOS-local membrane graph
- 5-node sequential graph: biomeOS orchestration → BearDog (crypto/BTSP) →
  Songbird (relay/discovery) → SkunkBat (defense) → NestGate (cache-only content).
- Declares `secure_by_default = true`, BTSP enforced, UDS-only transport.
- Channel architecture: Signal (UDS), Relay (BTSP tunnel), Surface (TLS).

### Test count: 1314 (+3 from v3.70)

## v3.70 (2026-05-23) — Wave 45: Weight Health + Attestation + Persistent Startup

### `neural_api.weight_health` introspection endpoint
- New RPC returning convergence diagnostics: healthy flag, persistence status,
  convergence stats (converging vs cold providers), and open circuit details.
- Registered as `neural_api.weight_health` and `weight_health` aliases.

### Attestation verification via BearDog
- `primal.announce` now delegates Ed25519 attestation verification to BearDog
  via IPC (`auth.verify_ionic`), replacing the previous stub that only checked
  for field presence. Gracefully degrades when BearDog is unavailable.

### Persistent weights wired at startup
- `NeuralApiServer` now uses `NeuralRouter::with_persistent_weights()` when
  `SystemPaths` resolves, storing routing weights in
  `$XDG_DATA_HOME/biomeos/routing_weights.redb`. Previously the persistent
  constructor existed but was never called — weights were lost on restart.

### Test count: 1311

## v3.69 (2026-05-22) — Wave 42: Persistent Weights + Utilization Tracking

### Persistent routing weights (`neural_router/weights.rs`)
- `RoutingWeightTable::open(path)` — redb-backed persistence. Weights are loaded
  from disk on startup and flushed after every mutation (record_outcome,
  set_affinity, set_cost_hint). Eliminates cold-start on restarts.
- `NeuralRouter::with_persistent_weights()` constructor for persistent mode.
- `flush()`, `is_persistent()`, `with_db()` methods on `RoutingWeightTable`.
- 2 new persistence tests (survives_reload, flush_writes_all).

### Capability utilization tracking (`neural_router/weights.rs`)
- `CapabilityUtilizationTracker` — records every `capability.call` method invocation.
  `hot_methods(n)` returns top-N by call count. `cold_methods(threshold)` returns
  methods below a call threshold. `summary()` returns aggregate statistics.
- Instrumented in `capability_call.rs` — every dispatch records utilization before
  routing decisions.
- New RPC: `neural_api.utilization` — returns hot methods, summary stats, and
  tracked method count.
- 5 new utilization tests.

### Test count: 1311 (+8 from v3.67)

## v3.68 (2026-05-22) — Upstream merge: composition intelligence + adaptive routing weights

Merged upstream `v3.67` composition and routing weight changes into canonical
form. No functional delta beyond v3.67 — commit `7e81088e` is the merge point.

### Test count: 1303

## v3.67 (2026-05-22) — Wave 40: Adaptive Routing Weights (Neural API Layer 4)

### Routing weight system (`neural_router/weights.rs`)
- `RoutingWeightTable` — per-provider routing weights with EWMA latency, error
  rate, affinity hints, cost hints, and circuit breaker. `select_best()` scores
  candidates and returns optimal provider.
- `ProviderWeight` scoring: `affinity * reliability * latency_factor - cost_penalty`
  with exploration bonus for cold providers (< 5 observations).
- Circuit breaker: 5 consecutive failures → open, 30s cooldown → half-open probe.
  Success resets immediately.
- 14 new unit tests for weight system.

### Adaptive dispatch feedback loop (`capability_call.rs`)
- Every `capability.call` forward now records `(capability, provider, success, latency)`
  into the routing weight table via `record_dispatch_outcome()`. Translation and
  direct-route paths both instrumented.
- Weights accumulate automatically — no configuration needed. Over time, faster and
  more reliable providers are preferred.

### `primal.announce` evolution (`announce.rs`)
- `PrimalAnnouncement` now accepts `cost_hints` and `latency_estimates` fields.
  Primals self-report expected costs and latencies per capability domain.
- Cost hints feed `set_provider_cost_hint()` for the weight table.
- Latency estimates set provider affinity to 0.6 (cooperating primals preferred).

### New RPC methods
- `neural_api.routing_weights` — returns full weight table snapshot + summary.
- `neural_api.route_explain` — explains routing decision for a method: which
  providers exist, what translations apply, what weights score each candidate,
  and which would be selected. Supports `{ "method": "crypto.hash" }` or
  `{ "capability": "crypto", "operation": "hash" }` formats.

### Composition intelligence (`neural_router/composition.rs`)
- `CompositionTier` enum — runtime tier classification (Tower/Node/Nest/Nucleus/
  Meta/Orchestration/Standalone). `classify()` maps any domain + provider to its
  tier. Abstracted from primalSpring's exploratory `neural_routing` module.
- `CompositionPatternRegistry` — named method sequences forming emergent systems.
  Canonical patterns: rootpulse_commit, tower_atomic_bootstrap, nest_store,
  tower_publish, meta_observe, ionic_bond_lifecycle. Extensible at runtime.
- `plan_tier()` — returns required primals, domains, and available patterns for
  deploying a specific tier.
- New RPC: `neural_api.composition_patterns`, `neural_api.plan_tier`.
- 13 new unit tests.

### Tests
- 1303 lib tests passing (was ~1276, +14 weight + 13 composition).

---

## v3.66 (2026-05-22) — Wave 38: nest.sync Cross-Gate Wiring + CG-8 Songbird Relay

### nest.sync live orchestration (Wave 38 Item 1)
- `nest_sync.toml`: Added `[graph.env]` with `remote_gate` placeholder and
  `gate = "remote_gate"` on `fetch_dag_slice` node. Only the remote DAG fetch
  targets the remote gate; nodes 2-6 (verify, store, braid, commit, attribute)
  execute locally.
- Signal dispatch (`signal.rs`): `remote_gate` from caller params now injected
  into graph execution env so `GateRegistry` picks it up and forwards the
  fetch node to the remote NUCLEUS.
- Graph executor (`execute.rs`): Caller-provided `env` in `execute_params` now
  merged into graph env (overrides TOML defaults). Extracted before spawn
  boundary for lifetime safety.
- Signal dispatch test updated to assert cross-gate wiring: `fetch_dag_slice`
  has `gate = "remote_gate"`, other nodes have no gate, `graph.env` declares
  `remote_gate`.

### CG-8: capability.call → songbird relay fallback (Wave 38 Item 2)
- `capability_call.rs`: When `gate` param targets an unregistered gate,
  `try_relay_dispatch()` attempts Songbird relay-mediated forwarding via
  `relay.allocate` before failing. This is the composition layer for
  multi-gate mesh — enables NAT-traversed cross-gate dispatch.
- Tiered fallback: registered gate (direct) → Songbird relay → error.
- Error message updated to distinguish "not registered and relay fallback
  unavailable" from hard registration failures.
- New test `test_call_with_unknown_gate_mentions_relay` validates fallback
  error path.

### Handoff
- `BIOMEOS_V366_WAVE38_CROSS_GATE_RELAY_MAY22_2026.md`

## v3.65 (2026-05-20) — primal.list Wave 20 Schema Alignment

### primal.list schema conformance (Wave 31 / primalSpring s_schema_standard)
- Entry-level schema aligned with primalSpring Wave 20 canonical spec:
  `name` (required), `socket` (required), `status` (required), `pid` (optional),
  `capabilities` (optional), `version` (optional).
- Previous fields (`primal_type`, `socket_path`, `health`, `id`, `resource_usage`)
  retained for backward compatibility.
- PID surfacing: `read_pid_file()` reads `{primal}-{family_id}.pid` files
  (written since v3.62) and includes `pid` in each entry.
- biomeos-api self-report stub updated to emit Wave 20 fields.
- Topology tests updated to assert Wave 20 canonical fields alongside legacy.

### Handoff
- `BIOMEOS_V365_WAVE31_SCHEMA_ALIGNMENT_MAY20_2026.md`

## v3.64 (2026-05-19) — Cross-Spring Provenance Exchange (WS-2)

### WS-2: `nest.sync` — cross-spring RootPulse data exchange
- New signal graph `nest_sync.toml`: 6-node sequential pipeline for
  cross-spring braid subset pull with provenance continuity through the trio.
  Pipeline: `fetch_dag_slice` (rhizoCrypt) → `verify_proof` (rhizoCrypt) →
  `store_content` (nestGate) → `sync_braid` (sweetGrass) → `commit_sync`
  (loamSpine) → `attribute_sync` (sweetGrass).
- `braid.sync` capability registered in `capability_registry.toml`
  (`provenance.sync_braid` → sweetGrass `braid.sync`).
- `nest.sync` schema registered in `signal_tools.toml` with `remote_gate`,
  `session_id`, `spine_id`, `content_filter` parameters.
- `nest.sync` added to route table as first-class `SemanticCapabilityCall`.
- Signal graph count: 16 → 17; nest tier: 3 → 4 signals.
- New test: `nest_sync_graph_has_cross_spring_pipeline` — validates 6-node
  structure, binary assignments, and `cross_gate` fragment metadata.

### Handoff
- `BIOMEOS_V364_WS2_CROSS_SPRING_SYNC_MAY19_2026.md`

## v3.63 (2026-05-19) — Signal Route Promotion (R5) + R7 Deferral

### R5: nest.store as first-class signal dispatch target
- All 16 signal methods (`nest.store`, `tower.publish`, `braid.complete`, etc.)
  registered as explicit route table entries (`SemanticCapabilityCall`).
- Callers can invoke `nest.store` directly as a JSON-RPC method name without
  `signal.dispatch` or `capability.call` indirection.
- Infrastructure was already complete (graph, tier, schema, interception);
  gap was route table discoverability.
- 3 new signal dispatch tests: nest pipeline validation, path resolution for
  all nest signals, and schema↔graph cross-validation.

### R7: spore.instantiate deferred-to-stadial
- Handler now includes `_deferred` context field indicating lithoSpore Tier 3
  dependency. Graph structural definition remains; operation handlers produce
  skip responses until lithoSpore implements backing.

### Handoff
- `BIOMEOS_V363_UPSTREAM_GAPS_RESOLVED_MAY19_2026.md` — full resolution
  documentation for primalSpring upstream gap sweep.

## v3.62 (2026-05-18) — Stale Socket Cleanup (R9)

### Startup stale socket scan
- Added `cleanup_stale_sockets()` — on NUCLEUS startup, scans `$XDG_RUNTIME_DIR/biomeos/`
  and removes any `.sock` files without a listening process (connect-probe). Also removes
  orphaned `.pid` files whose companion `.sock` is gone. Called before `detect_ecosystem`.
- Resolves wetSpring production observation: 50+ stale biomeOS sockets + 100+ stale
  songbird sockets causing 21 failed connections per Barrick clone run (~2s wasted).

### PID files alongside sockets
- Each primal now gets a `{name}-{family}.pid` file written alongside its socket
  after spawn. Consumers can use `kill(pid, 0)` for instant liveness checks without
  100ms connect-probe overhead.

### Shutdown socket cleanup
- NUCLEUS shutdown now explicitly removes socket + PID files for all primals it launched,
  preventing accumulation after Ctrl+C or lifecycle manager shutdown.

### Pre-existing compliance (verified, no changes needed)
- All socket creation paths already implement `remove_file()` before `bind()`:
  `unix_server.rs`, `listeners.rs`, `device_management_server`, `primal_launcher.rs`,
  `tarpc_transport.rs`, `nucleus.rs` `start_primal()`.

## v3.61 (2026-05-18) — Evolution Debt Cleanup

### Clippy zero-warning
- Applied `cargo clippy --fix` across workspace: resolved all `map_unwrap_or`
  warnings in `biomeos-genome-factory`, `biomeos-boot`, `biomeos-genome-deploy`,
  `biomeos-api`, `biomeos-cli`, and `biomeos-unibin`. Zero clippy warnings.

### ResourceEnvelope enforcement (JH-2 completion)
- `to_forwarding_value()` now includes `method_allowlist` alongside cpu/mem/timeout_ms.
- Added orchestrator-side pre-dispatch guard: rejects `capability.call` when
  `args.mem_bytes` or `args.cpu_cores` exceed the ionic token's resource envelope.
- Downstream forwarding of full envelope preserved for ToadStool enforcement.

### composition.status pipeline readiness
- `composition.status` response now includes `pipelines.content` and
  `pipelines.compute` objects reporting per-subsystem readiness derived from
  primal health (nestgate, rhizocrypt, loamspine, sweetgrass, toadstool,
  coralreef, barracuda).

### --mode full expanded to 12 primals (+ biomeOS orchestrator = 13)
- `NucleusMode::Full` now launches all ecosystem primals: bearDog, songBird,
  skunkBat, toadStool, coralReef, barraCuda, nestGate, rhizoCrypt, loamSpine,
  sweetGrass, squirrel, petalTongue.
- Added `NucleusMode::Core` for legacy 5-primal compatibility.
- Tower mode now includes skunkBat; Node includes GPU primals; Nest includes
  provenance trio.

### spore.instantiate wired
- `spore.instantiate` added as dedicated Neural API route. Delegates to
  graph execution via `livespore_create` graph (lithoSpore ask R7).

### Method naming deprecation
- Bare `"list"` and `"identity"` route entries annotated with deprecation
  comments; canonical `primal.list` and `identity.get` remain preferred.

### File size compliance
- Extracted `composition.rs` from `lifecycle.rs` (831→652 lines).
- Extracted `enrichment.rs` from `routing.rs` (814→780 lines).
- All production `.rs` files now under 800 lines.

## v3.60 (2026-05-17) — Stadial Gate Readiness + Braid Signal Tier

### Braid signal tier (wetSpring upstream ask)
- Added `braid` as 5th atomic signal tier in signal dispatch table.
- Created `braid_partial_update.toml` signal graph: propagates partial Merkle
  root from sealed DAG nodes to downstream consumers (lithoSpore via RootPulse).
- Created `braid_complete.toml` signal graph: seals final braid from completed
  DAG session and propagates to downstream, replacing manual git-push workflow.
- Updated `signal_tools.toml` with braid tool schemas for Squirrel ingestion.
- Signal graphs: 14 → 16 across 5 tiers (tower/node/nest/meta/braid).

### Wire standard compliance
- `capabilities.list` now includes top-level `"primal": "biomeos"` field per
  `CAPABILITY_WIRE_STANDARD`.
- `identity.get` wired as first-class Neural API route (was only on unix_server).
  Returns canonical identity response with `is_orchestrator`, capabilities, transport.

### Stability tier annotations
- Added `config/stability_tiers.toml`: every registered method classified as
  `stable`, `maturing`, `experimental`, or `internal`.

### Version scheme documentation
- Documented dual version scheme in README: workspace semver (`0.1.0`) vs
  release train (`v3.60`). `is_orchestrator = true` confirmed unique to biomeOS.

### Stadial gate checklist
- Updated `EVOLUTION_ROADMAP.md` with Section 10: full stadial readiness audit,
  degradation behavior, and downstream pairing documentation.

---

## v3.59 (2026-05-15) — Deep Debt Refactoring + Membrane Composition Model

### Smart module refactoring (production files >800L → 0)
- `method_gate.rs` (1319L → 4 modules): Split into `classify.rs` (access levels),
  `ionic.rs` (token parsing/scope matching), `verifier.rs` (TokenVerifier trait),
  `mod.rs` (gate logic). Extracted repeated enforcement branching into `mode_gate()`
  and `validate_claims()` helpers.
- `graph/mod.rs` (830L → 578L): Extracted `shadow_deploy` and `verify_graph`
  to `validation.rs` submodule.
- `lifecycle.rs` (886L → 831L): Extracted binary probing and state formatting
  helpers to `spring_status.rs`.

### Dead code removal
- Removed orphaned `biomeos-graph/src/neural_executor.rs` (720L duplicate not
  wired into module tree; live executor is `executor/core.rs`).

### Capability-based socket resolution
- Evolved `capability_translation/socket.rs` hardcoded `"toadstool"`/`"nestgate"`
  match to data-driven `DOMAIN_SOCKET_ALIASES` table with `dual_socket_primals()`.

### Env safety
- Fixed `std::env::remove_var` in test `fault_injector.rs` — now saves/restores
  original env values with explicit `unsafe` blocks and safety documentation.

### Federation diagnostics
- Evolved federation manifest health check from generic "completed on N/M" to
  structured diagnostics distinguishing healthy/unimplemented/unreachable gates.

### Membrane composition model (v3.58)
- Added `CompositionModel` enum (`Nucleated` / `Membrane`) to `GraphMetadata`.
- `composition.deploy(graph)` now recognizes `composition_model = "membrane"`.
- `neural_to_deployment` preserves `genetics_tier` and `composition_model`.
- `shadow_deploy` reports `composition_model` in validation output.

### Signal-tier announce protocol (v3.57)
- `primal.announce` atomic registration with `signal_tiers` in payload.
- Signal-tier interception in `capability.call` is conditional and safe.
- Neural API composition collapse layer for signal graph dispatch.

### Rust 1.95 clippy cleanup (v3.58)
- Fixed `duration_suboptimal_units`, `map_unwrap_or`, `unnecessary_sort_by`,
  `doc_link_with_quotes`, `field_reassign_with_default`, missing docs.

### Deep debt audit results
- 0 `unsafe` blocks in production (workspace `deny`, per-crate `forbid`)
- 0 production mocks/stubs/TODOs/FIXMEs
- 0 `unwrap()` in production code paths (all in tests)
- 0 C/FFI dependencies (except `rtnetlink` → `netlink-sys`, documented)
- All `primal_names` usage is env-var-first with const fallback
- `capability_domains.rs` two-tier design (TOML primary, compiled-in fallback)

### Metrics
- 7,915 tests passing (0 failures)
- Clippy clean (pedantic+nursery, -D warnings)
- 0 production files >800 LOC

## v3.50 (2026-05-09) — Gate-Aware Token Forwarding + primalSpring Contract Alignment

### Gate-aware `capability.call` forwarding (exp111)
- `_bearer_token` is now propagated through all capability routing paths:
  semantic fallback, `Route::CapabilityCall`, and `Route::SemanticCapabilityCall`.
- `enrich_with_envelope()` renamed to `enrich_for_forwarding()` — injects both
  `_resource_envelope` and `_bearer_token` from `CallerContext`.
- `CapabilityHandler::call()` now injects `_bearer_token` into forwarded `args`
  alongside `_resource_envelope`, enabling downstream primals in enforced mode
  to perform their own MethodGate authorization check.
- Previously, the v3.47 token-leak fix stripped `_bearer_token` from forwarded
  args but didn't re-inject it, causing `-32001 PERMISSION_DENIED` rejections
  on downstream primals running with `BIOMEOS_AUTH_MODE=enforced`.

### `composition.reload` contract alignment (exp109)
- Response now includes `"status": "reloaded"` and `"topology_version": N`
  fields matching primalSpring's `CompositionContext::reload()` expectations.
- `LifecycleHandler` gains a monotonic `topology_version` counter (AtomicU64),
  incremented on register and reload operations.
- `lifecycle.register` response also includes `topology_version`.

### `auth.check` primalSpring contract alignment
- Response now includes all primalSpring-expected fields:
  `verified` (bool), `enforcement` (alias for `mode`), `scopes` (alias for
  `scope`), and `expires_in` (seconds until token expiry).
- Backward-compatible: existing `mode`, `scope`, `expired` fields preserved.

### `TokenVerifier` trait (primalSpring pattern adoption)
- New `TokenVerifier` trait in `biomeos-core::method_gate` for abstracting
  token verification. Production uses `LocalClaimsVerifier` (parse-only),
  tests use `NoopVerifier` (behind `#[cfg(any(test, feature = "test-helpers"))]`).
- `biomeos-core` gains `test-helpers` feature for `NoopVerifier` access.
- `LocalClaimsVerifier`, `TokenVerifier` re-exported from `biomeos-core`.

### Codebase health
- 7,924 lib + bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.49 (2026-05-08) — Test Helpers Gated from Production Builds (Priority 4 Code Quality)

### Test helper isolation (Priority 4 — mock helpers separated from production code)
- `presets::testing()` — gated behind `#[cfg(test)]`. Was shipping in production
  builds despite being called only from unit tests.
- `BiomeOSConfigBuilder::for_testing()` — gated behind `#[cfg(test)]`. Zero
  production callers.
- `UniversalBiomeOSManager::clear_all_primals()` — gated behind `#[cfg(test)]`.
  Previously exposed as public API with "useful for testing" doc.
- `SecureNucleusDiscovery::inject_primal_for_testing()` — gated behind
  `#[cfg(any(test, feature = "test-helpers"))]`. Used by integration tests,
  so `biomeos-federation` gains a `test-helpers` feature with self-referencing
  `[dev-dependencies]` to enable it for integration test compilation.
  `#[doc(hidden)]` replaced by the compile-time gate.

### Misleading doc comments fixed
- `SocketDiscovery::with_xdg_override()` / `with_temp_dir_override()` — docs
  updated from "for testing" to accurate "containers, sandboxes, P2P coordination"
  framing. These methods are used in production by `p2p_coordination`.
- `SystemPaths::new_with_xdg_overrides()` — same doc fix.
- `discover_via_multicast_with()` — "simulated discovery" comment replaced with
  accurate description of env-hint resolution and deferred multicast I/O.

### Codebase health
- 7,919 lib + bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.48 (2026-05-08) — cpu/timeout_ms Dispatch Enforcement (JH-2 Remainder)

### Resource envelope dispatch enforcement (JH-2 remainder — joint with ToadStool)
- `ResourceEnvelope` extended with `timeout_ms: Option<u64>` field.
  Scoped tokens can now carry a dispatch timeout cap (e.g. `timeout_ms: 5000`).
- `IonicTokenClaims::dispatch_timeout_ms()` — extracts the timeout cap from the envelope.
- `ResourceEnvelope::to_forwarding_value()` — serializes `mem`, `cpu`, `timeout_ms`
  for injection into forwarded params as `_resource_envelope`.
- `NeuralRouter::forward_request_with_timeout()` — new forwarding variant that
  accepts an optional `Duration` cap. Effective timeout is `min(system_default, cap)`.
- `CapabilityHandler::call()` now:
  - Extracts `_resource_envelope.timeout_ms` from enriched params.
  - Uses `forward_request_with_timeout()` at all 4 forwarding points (cross-gate,
    Tower Atomic relay, translated, and direct routing).
  - Injects `_resource_envelope` into forwarded `args` so downstream primals
    (e.g. ToadStool) can enforce `cpu`/`mem`/`timeout_ms` at their dispatch level.
- `routing.rs` enrichment:
  - `enrich_with_envelope()` helper injects `_resource_envelope` into capability
    call params when caller has an ionic token with resource constraints.
  - Applied to `Route::CapabilityCall`, semantic fallback, and `Route::SemanticCapabilityCall`.
  - `_bearer_token` stripped from `SemanticCapabilityCall` args (same fix as semantic fallback).
- `auth.check` introspection now returns full `resource_envelope` details:
  `{ mem, cpu, timeout_ms, method_allowlist_count }`.
- 8 new unit tests covering `dispatch_timeout_ms()`, `to_forwarding_value()`,
  `resource_allowed()` with CPU, and enriched `auth.check` response.

### Codebase health
- 7,919 lib + bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.47 (2026-05-08) — Resource Envelope Enforcement (JH-2) + Composition Hot-Reload (JH-3)

### Token-carried resource envelope (JH-2 HIGH — now unblocked by BearDog JH-1)
- Ionic token claims parsed locally from bearer tokens:
  - `IonicTokenClaims` — decoded payload with `iss`, `sub`, `scope`, `iat`, `exp`, `jti`.
  - `ResourceEnvelope` — `mem` (bytes), `cpu` (cores), `method_allowlist`.
  - `scope_covers_method()` — primalSpring-standard glob matching (`*`, `prefix.*`, exact).
  - Base64 decoding with standard/no-pad/URL-safe fallbacks.
- `CallerContext` now carries parsed `claims: Option<IonicTokenClaims>`.
  `with_bearer_token()` auto-parses ionic format tokens.
- `MethodGate::check()` enhanced for enforced mode:
  - Token expiry checked (reject expired tokens).
  - Scope coverage verified (reject tokens whose scope doesn't cover the method).
  - Resource envelope `method_allowlist` enforced (reject methods not in allowlist).
  - All checks log-only in permissive mode, reject with `-32001` in enforced mode.
- `auth.check` introspection enriched: returns `subject`, `scope`, `expired`,
  `has_resource_envelope` when an ionic token is present.
- `_bearer_token` stripped from semantic-fallback args before forwarding to primals
  (prevents token leakage through `capability.call` semantic routing).
- 40 unit tests (14 new) covering scope matching, token parsing, resource envelope
  checks, expiry, allowlist enforcement, and enriched introspection.

### Composition hot-reload (JH-3 MEDIUM)
- New `composition.reload` JSON-RPC method in the Neural API route table.
- Accepts `{ "name": "primal_name", "socket_path": "/optional/new.sock" }`.
- Flow: verify registered → apoptosis → brief drain pause → re-register → health check.
- Returns `{ reloaded, name, socket_path, healthy }`.
- Enables per-primal swap without tearing down the full NUCLEUS stack.

### Codebase health
- 7,911 lib + bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.46 (2026-05-07) — MethodGate Pre-Dispatch Authorization (JH-0)

### MethodGate pattern adoption (JH-0 ecosystem standard)
- New `biomeos-core::method_gate` module with full gate implementation:
  - `MethodGate` — pre-dispatch authorization check, reads `BIOMEOS_AUTH_MODE` env var.
  - `CallerContext` — bearer token, peer credentials, connection origin.
  - `classify_method()` — Public/Protected classification for all methods.
  - `EnforcementMode` — `Permissive` (default, log-only) / `Enforced` (reject with -32001).
  - `PeerCredentials`, `ConnectionOrigin` — structured caller identity.
- Gate wired into `NeuralApiServer::handle_request()` in `routing.rs`:
  - Every RPC call passes through `method_gate.check()` before the dispatch table.
  - Bearer tokens extracted from `_bearer_token` field in request params.
  - Protected methods rejected with `-32001 PERMISSION_DENIED` in enforced mode.
- Three new `auth.*` introspection methods registered:
  - `auth.check` — returns `{ authenticated, mode }`.
  - `auth.mode` — returns current enforcement mode.
  - `auth.peer_info` — returns connection origin, token presence, peer UID/PID.
- Error code constructors added to `biomeos-types::JsonRpcError`:
  - `permission_denied(method)` → `-32001` with method in data payload.
  - `unauthorized(reason)` → `-32000`.
- 26 new unit tests for the gate module covering classification, enforcement,
  auth introspection, and token handling.

### Codebase health
- 7,897 lib + bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.45 (2026-05-07) — RootPulse Graph Method Alignment + Standalone Executor (RP-1 through RP-5)

### RootPulse graph method/param alignment (RP-1 HIGH, RP-2 HIGH)
- All 6 graph files updated to match primalSpring `capability_registry.toml`:
  - `crypto.sign`: param `data` → `message`, removed stale `did` param.
  - `commit.session` → `session.commit` with correct params (`spine_id`, `session_id`,
    `session_hash`, `committer`).
  - `provenance.create_braid` → `braid.create` with correct params (`data_hash`, `source`,
    `description`, `mime_type`, `size`).
  - `dag.dehydrate` → `dag.dehydration.trigger`.
  - `dag`/`get_merkle_root` → `dag.merkle.root`.
  - `entry`/`get_tip` → `entry.get`.
  - `crypto`/`verify_ed25519` → `crypto.verify`.
- All graphs now document required input variables with types.
- All graphs document `${SPINE_ID}` as a required prerequisite (RP-2).

### Standalone graph executor (RP-4 MEDIUM)
- New CLI: `biomeos graph execute <graph_id_or_path> --param KEY=VALUE [--dry-run]`.
- Accepts a graph ID (e.g. `rootpulse_commit`) or a TOML file path.
- Sends `graph.execute` JSON-RPC to the Neural API server.
- `--dry-run` shows what would be sent without executing.
- 2 new CLI parse tests.

### Type and lifecycle documentation (RP-3, RP-5 MEDIUM)
- Graph headers document variable types (string, integer) and prerequisites.
- Phase comments document method owner, canonical param names, and wire contract
  notes (e.g. "BearDog signs the dehydration merkle root, not the LoamSpine entry").

### Codebase health
- 6,842 lib tests + 474 bin tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.44 (2026-05-06) — `--bind` Flag Standardization + Localhost Default (PG-55 FULL)

### TCP bind address override (projectNUCLEUS Phase 2a security)
- **PG-55 fully resolved for biomeOS**: All TCP bind paths now accept
  `--bind <host>` and default to `127.0.0.1` (localhost-only).
  Use `--bind 0.0.0.0` to explicitly opt in to all-interfaces binding.
- `biomeos-types`: new `default_tcp_bind_addr(port)` returns `127.0.0.1:port`.
  `tcp_bind_addr_with_host(None, port)` now falls back to localhost, not `0.0.0.0`.
- `NeuralApiServer`: new `bind_address: Option<String>` field + `with_bind_address()`.
- `biomeos neural-api --bind <host>`: CLI flag threads through to the server.
- `neural-api-server` standalone binary: `--bind <host>` support added.
- `biomeos api --bind <host>`: CLI flag for the API server TCP path.
- `biomeos nucleus --bind <host>`: Nucleus mode now forwards `--bind` to the
  embedded Neural API server (was previously hardcoded to `None`).
- `biomeos_api::serve_tcp()`: now accepts `bind_host: Option<&str>`.
- 6 new tests for bind address helpers.

### Codebase health
- 6,842 lib tests (0 failures, fully concurrent).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- `cargo clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.43 (2026-05-05) — Discovery Schema Alignment + primalSpring Phase 59 Audit

### capability.discover response schema alignment
- `registry_queries.rs`: `discover_via_registry_by_capability` now reads the
  live Neural API response format (`primary_endpoint`, `primals[].name`)
  instead of the stale schema (`primary_socket`, `provider`). Backward-
  compatible fallback for legacy format. Endpoint strings parsed via
  `TransportEndpoint::parse()` for full transport support (Unix/TCP/HTTP).
- 1 new test: `discover_via_registry_by_capability_live_format`.

### Codebase health
- 7,867 tests (0 failures, fully concurrent).
- 0 production files >800 LOC, 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- 0 hardcoded primal names or env vars in production code.
- `cargo check` + `clippy -D warnings` + `cargo fmt --check`: all clean.

## v3.42 (2026-05-04) — Final Hardcoded Env Var Sweep + Coordinator Transport + Graph Schema

### Coordinator transport migration (primalSpring Phase 58 HIGH)
- `discovery_init.rs`: `derive_coordination_key` now uses `call_btsp` for
  security provider crypto operations (encrypted when Phase 3 supported).
- `capability_handlers/health.rs`: `call_primal_health` uses `call_btsp` for
  health probes.
- `health_check.rs`: `rpc_ping` uses `call_btsp` for lifecycle health pings.
- `neural_router/discovery_primal.rs`: `quick_health_check` and
  `check_endpoint_health` use `call_btsp` for discovery probes.

### Graph schema alignment PG-39 (primalSpring Phase 58 LOW)
- `handlers/graph/mod.rs`: `neural_to_deployment` fixed — capability field now
  extracts the real capability string from `operation.params["capability"]`
  instead of using `"capability_call"`.
- `neural_graph.rs`: `convert_deployment_node` now passes through
  `security_model` field from primalSpring graph definitions.

### Final BEARDOG_NODE_ID elimination
- `tower_orchestration.rs`: removed 2 `BEARDOG_NODE_ID` env var fallbacks;
  `NODE_ID` is now the sole env var.
- `nucleus.rs`: removed redundant `.env("BEARDOG_NODE_ID", ...)` from primal
  spawner. Only `NODE_ID` is set.
- `verification.rs`: updated node-id extraction to look for `NODE_ID` instead
  of `BEARDOG_NODE_ID` in tower config parsing.
- `lib.rs`: comment "NestGate-integrated" → "storage-provider integrated".
- 7 test files updated to use agnostic `NODE_ID` in test data.

### Codebase health
- 7,866 tests (0 failures, fully concurrent).
- 0 production files >800 LOC (largest: 798).
- 0 unsafe, 0 TODO/FIXME, 0 production mocks.
- 0 hardcoded primal names or env vars in production code.
- 52 external dependencies — all pure Rust ecosystem standard.
  Zero C-wrappers, pure RustCrypto (no openssl/ring).
- `cargo check` + `clippy -D warnings` + `cargo fmt --check`: all clean.

