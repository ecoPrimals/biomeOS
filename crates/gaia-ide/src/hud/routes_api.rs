//! routes_api.rs — Pure-Rust API Dispatch Table for All Senses, Anderson-QS, Sky, Signal, Geodesic & Renvois (<100 lines).

use super::anderson_qs::build_anderson_json;
use super::atomic_signal::build_atomic_signal_json;
use super::chiasm::{apply_post, render_room, ChiasmRoom};
use super::ectoderm::eat_all_paintings;
use super::geodesic_atlas::build_geodesic_json;
use super::json_min::{query_param, str_field};
use super::neural_rpc::{call_neural, probe_all_primals};
use super::petal_svg::render_vantage_svg;
use super::renvois_archive::build_renvois_json;
use super::senses_world::{build_senses_json, render_solar_atlas_svg, solar_coords};
use super::skunky_ingest::{human_chorus_counts, render_hex_membrane_svg};
use super::sky_corona_svg::build_nestgate_corona_json;
use super::vantage::build_vantage_json;
use super::vine_gossip::query_all_senses_gossip;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

pub fn dispatch_api(
    method: &str,
    path: &str,
    query: &str,
    body: &str,
    ua: &str,
    repo: &Path,
    rooms: &Mutex<HashMap<String, ChiasmRoom>>,
) -> Option<(&'static str, String)> {
    const JSON: &str = "application/json; charset=utf-8";
    const SVG: &str = "image/svg+xml; charset=utf-8";
    match (method, path) {
        ("POST", "/chiasm") | ("POST", "/api/chiasm") => {
            let mut g = rooms.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Some((JSON, apply_post(&mut g, body)))
        }
        ("GET", "/chiasm") | ("GET", "/api/chiasm") => {
            let rid = query_param(query, "chiasm").unwrap_or_else(|| "house".into());
            let mut g = rooms.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            Some((JSON, render_room(&rid, g.entry(rid.clone()).or_default())))
        }
        ("GET", "/api/anderson") | ("GET", "/anderson.json") => {
            let th = query_param(query, "theta").and_then(|s| s.parse::<f64>().ok()).unwrap_or(28.0);
            let ph = query_param(query, "phi").and_then(|s| s.parse::<f64>().ok()).unwrap_or(18.0);
            let (hh, ch) = human_chorus_counts();
            Some((JSON, build_anderson_json(repo, th, ph, hh, ch)))
        }
        ("GET", "/api/nestgate/corona") | ("GET", "/api/corona") => {
            let kl = query_param(query, "klein").is_some_and(|v| v == "1" || v == "true");
            Some((JSON, build_nestgate_corona_json(repo, kl)))
        }
        ("GET", "/api/signal") | ("GET", "/signal.json") => Some((JSON, build_atomic_signal_json())),
        ("GET", "/api/geodesic") | ("GET", "/geodesic.json") => {
            let ah = query_param(query, "ahead_hours").and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
            Some((JSON, build_geodesic_json(ah)))
        }
        ("GET", "/api/renvois") | ("GET", "/renvois.json") => {
            let code = query_param(query, "code").unwrap_or_else(|| "GAIA".into());
            Some((JSON, build_renvois_json(repo, &code)))
        }
        (_, "/api/senses") | (_, "/senses.json") | (_, "/api/skunky/ingest") => {
            let v = query_param(query, "vantage").or_else(|| str_field(body, "vantage")).unwrap_or_else(|| "local".into());
            Some((JSON, build_senses_json(repo, &v, path, ua)))
        }
        ("GET", "/api/vine/gossip") | ("GET", "/api/gossip") => Some((JSON, query_all_senses_gossip())),
        ("GET", "/api/membrane/svg") => Some((SVG, render_hex_membrane_svg())),
        ("GET", "/api/atlas/svg") => {
            let (_, utc, slat, slon, _, _) = solar_coords();
            Some((SVG, render_solar_atlas_svg(slat, slon, &utc)))
        }
        (_, "/api/vantage") | (_, "/vantage") => {
            let m = query_param(query, "mode").or_else(|| str_field(body, "mode")).unwrap_or_else(|| "local".into());
            Some((JSON, build_vantage_json(repo, &m)))
        }
        ("GET", "/api/paintings") | ("GET", "/paintings.json") => {
            let band = query_param(query, "band").unwrap_or_else(|| "all".into());
            let q = query_param(query, "q").unwrap_or_default();
            Some((JSON, eat_all_paintings(repo, &band, &q)))
        }
        ("GET", "/api/neural/status") => Some((JSON, build_vantage_json(repo, "in"))),
        ("POST", "/api/neural/rpc") => {
            let m = str_field(body, "method").unwrap_or_else(|| "health.check".into());
            Some((JSON, call_neural(repo, &m, "{}")))
        }
        ("GET", "/api/petaltongue/svg") => {
            let m = query_param(query, "mode").unwrap_or_else(|| "local".into());
            let (alive, caps, _) = probe_all_primals(repo);
            Some((SVG, render_vantage_svg(&m, alive, caps, 365, m == "out")))
        }
        ("GET", "/geo-beacons") | ("GET", "/api/geo-beacons") => {
            let inv = std::fs::read_to_string(repo.join("data/shadows/investigation-gis.json")).unwrap_or_else(|_| "{}".into());
            let sc = std::fs::read_to_string(repo.join("data/shadows/shadowcast-reality.json")).unwrap_or_else(|_| "{}".into());
            Some((JSON, format!("{{\"ok\":true,\"investigation_gis\":{inv},\"shadowcast\":{sc}}}")))
        }
        ("GET", "/amoeba") => {
            let (_, utc, _, _, beats, breaths) = solar_coords();
            Some((JSON, format!("{{\"temporal\":{{\"sexagesimal\":\"{utc}\",\"golden_phase\":0.618,\"active_cron_rings\":[\"R0\",\"R1\",\"R3\",\"R6\"]}},\"heart\":{{\"beats\":{beats},\"breaths\":{breaths},\"bpm\":72}},\"visitors\":3}}")))
        }
        _ => None,
    }
}
