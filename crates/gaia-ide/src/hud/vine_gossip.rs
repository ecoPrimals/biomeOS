//! vine_gossip.rs — swarmVine Epidemic Gossip Senses Bus (tower|data|compute|defense) (<100 lines).

use super::g65_rpc::call_swarmvine;
use super::json_min::esc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LAST_INJECT_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn gate_name() -> &'static str {
    if cfg!(windows) { "northGate" } else { "eastGate" }
}

pub fn inject_senses_gossip(vantage: &str, subsolar_lat: f64, subsolar_lon: f64, primals_alive: usize, atomic_total: u64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let prev = LAST_INJECT_EPOCH.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 4 { return; }
    LAST_INJECT_EPOCH.store(now, Ordering::Relaxed);
    let g = gate_name();

    let tower_p = format!(
        "{{\"topic\":\"tower\",\"key\":\"senses.tower:{g}\",\"payload\":{{\"gate\":\"{g}\",\"vantage\":\"{}\",\"atomic_ingested\":{atomic_total},\"ts\":{now}}}}}",
        esc(vantage)
    );
    let data_p = format!(
        "{{\"topic\":\"data\",\"key\":\"senses.world:{g}\",\"payload\":{{\"subsolar_lat\":{subsolar_lat:.2},\"subsolar_lon\":{subsolar_lon:.2},\"ectoderm_paintings\":365,\"ts\":{now}}}}}"
    );
    let comp_p = format!(
        "{{\"topic\":\"compute\",\"key\":\"senses.neural:{g}\",\"payload\":{{\"primals_alive\":{primals_alive},\"engine\":\"gaia-hud-rs\",\"ts\":{now}}}}}"
    );
    let def_p = format!(
        "{{\"topic\":\"defense\",\"key\":\"epitope.feed:{g}\",\"payload\":{{\"source\":\"skunky-ingest\",\"atomic_total\":{atomic_total},\"selectivity\":0.31831,\"ts\":{now}}}}}"
    );

    let _ = call_swarmvine("gossip.inject", &tower_p);
    let _ = call_swarmvine("gossip.inject", &data_p);
    let _ = call_swarmvine("gossip.inject", &comp_p);
    let (_, _, def_ans) = call_swarmvine("gossip.inject", &def_p);
    if def_ans.contains("\"error\"") {
        let fallback_def = def_p.replace("\"topic\":\"defense\"", "\"topic\":\"tower\"");
        let _ = call_swarmvine("gossip.inject", &fallback_def);
    }
}

pub fn query_all_senses_gossip() -> String {
    let (ok, us, st) = call_swarmvine("gossip.status", "{}");
    let (_, _, peers) = call_swarmvine("gossip.peers", "{}");
    let (_, _, q_tower) = call_swarmvine("gossip.query", "{\"topic\":\"tower\"}");
    let (_, _, q_data) = call_swarmvine("gossip.query", "{\"topic\":\"data\"}");
    let (_, _, q_comp) = call_swarmvine("gossip.query", "{\"topic\":\"compute\"}");
    let (_, _, mut q_def) = call_swarmvine("gossip.query", "{\"topic\":\"defense\"}");
    if q_def.contains("\"error\"") {
        let (_, _, q_epi) = call_swarmvine("gossip.query", "{\"topic\":\"tower\",\"key_prefix\":\"epitope.feed:\"}");
        q_def = q_epi;
    }
    format!(
        "{{\"alive\":{ok},\"gate\":\"{}\",\"latency_us\":{us},\"status\":{st},\"peers\":{peers},\"topics\":{{\"tower\":{q_tower},\"data\":{q_data},\"compute\":{q_comp},\"defense\":{q_def}}}}}",
        gate_name()
    )
}
