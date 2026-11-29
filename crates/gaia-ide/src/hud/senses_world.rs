//! senses_world.rs — Pure-Rust Solar Terminator, Gate Atlas & Unified Senses Payload (<100 lines).

use super::json_min::esc;
use super::neural_rpc::probe_all_primals;
use super::skunky_ingest::{observe_request, render_hex_membrane_svg, tower_atomic_snapshot};
use super::vine_gossip::{gate_name, inject_senses_gossip, query_all_senses_gossip};
use std::f64::consts::PI;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn solar_coords() -> (u64, String, f64, f64, u64, u64) {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let day_s = secs % 86400;
    let (hh, mm, ss) = (day_s / 3600, (day_s % 3600) / 60, day_s % 60);
    let utc = format!("{hh:02}:{mm:02}:{ss:02} UTC");
    let doy = ((secs / 86400) + 332) % 365;
    let decl = -23.44 * ((2.0 * PI / 365.0) * ((doy + 10) as f64)).cos();
    let sub_lon = 180.0 - (day_s as f64 / 86400.0) * 360.0;
    let beats = (secs % 1_000_000) * 72 / 60;
    let breaths = beats / 4;
    (secs, utc, decl, sub_lon, beats, breaths)
}

pub fn render_solar_atlas_svg(sub_lat: f64, sub_lon: f64, utc: &str) -> String {
    let sx = 260.0 + (sub_lon / 180.0) * 230.0;
    let sy = 110.0 - (sub_lat / 90.0) * 85.0;
    let mut term = String::new();
    for step in -18..=18 {
        let lon = (step * 10) as f64;
        let rad = (lon - sub_lon) * PI / 180.0;
        let lat_t = (-rad.cos() / (sub_lat * PI / 180.0 + 0.001).tan()).atan() * 180.0 / PI;
        let x = 260.0 + (lon / 180.0) * 230.0;
        let y = 110.0 - (lat_t / 90.0) * 85.0;
        term.push_str(&format!("{}{x:.1},{y:.1} ", if step == -18 { "M" } else { "L" }));
    }
    let gates = [
        ("northGate.147", -84.55, 42.73, "#4ade80"),
        ("eastGate.248", -84.48, 42.74, "#2dd4bf"),
        ("graphene.217", -84.60, 42.71, "#fbbf24"),
        ("MSU·ADDRC", -84.48, 42.72, "#c084fc"),
    ];
    let mut pins = String::new();
    for (idx, (lbl, lon, lat, col)) in gates.iter().enumerate() {
        let gx = 260.0 + (lon / 180.0) * 230.0;
        let gy = 110.0 - (lat / 90.0) * 85.0;
        let ly = 44 + idx * 14;
        pins.push_str(&format!(
            "<circle cx=\"{gx:.1}\" cy=\"{gy:.1}\" r=\"4\" fill=\"{col}\"/>\
             <line x1=\"{gx:.1}\" y1=\"{gy:.1}\" x2=\"108\" y2=\"{ly}\" stroke=\"{col}\" stroke-width=\"0.9\" stroke-dasharray=\"2 2\"/>\
             <text x=\"104\" y=\"{}\" text-anchor=\"end\" fill=\"{col}\" font-size=\"8.2\" font-family=\"monospace\">{lbl}</text>",
            ly + 3
        ));
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 520 220\" style=\"width:100%;height:auto;background:#050912;border-radius:8px;border:1px solid #4ade8055\">\
         <text x=\"10\" y=\"16\" fill=\"#86efac\" font-size=\"9.5\" font-family=\"monospace\" font-weight=\"bold\">🌍 Pure-Rust Solar Terminator &amp; House Gate Atlas ({utc})</text>\
         <rect x=\"30\" y=\"25\" width=\"460\" height=\"170\" fill=\"#081120\" stroke=\"#1e293b\"/>\
         <line x1=\"30\" y1=\"110\" x2=\"490\" y2=\"110\" stroke=\"#334155\" stroke-dasharray=\"3 3\"/>\
         <line x1=\"260\" y1=\"25\" x2=\"260\" y2=\"195\" stroke=\"#334155\" stroke-dasharray=\"3 3\"/>\
         <path d=\"{term}\" fill=\"none\" stroke=\"#fde047\" stroke-width=\"2\"/>\
         <circle cx=\"{sx:.1}\" cy=\"{sy:.1}\" r=\"7\" fill=\"#fde047\" stroke=\"#fb923c\" stroke-width=\"2\"/>\
         {pins}\
         <text x=\"10\" y=\"212\" fill=\"#94a3b8\" font-size=\"8.2\" font-family=\"monospace\">Subsolar ({sub_lat:.1}°, {sub_lon:.1}°) · Michigan Homestead (42.73°N, 84.55°W) · Zero Browser JS Math</text>\
         </svg>"
    )
}

pub fn build_senses_json(repo: &Path, vantage: &str, path_hint: &str, ua: &str) -> String {
    let atomic_tot = observe_request(path_hint, ua);
    let (epoch, utc, slat, slon, beats, breaths) = solar_coords();
    let (alive, caps, _) = probe_all_primals(repo);
    inject_senses_gossip(vantage, slat, slon, alive, atomic_tot);
    let tower = tower_atomic_snapshot(gate_name());
    let vine = query_all_senses_gossip();
    let hex_svg = render_hex_membrane_svg();
    let atlas_svg = render_solar_atlas_svg(slat, slon, &utc);
    format!(
        "{{\"ok\":true,\"engine\":\"gaia-hud-rs+skunkBat+swarmVine\",\"gate\":\"{}\",\"epoch\":{epoch},\"utc\":\"{}\",\"solar\":{{\"lat\":{slat:.2},\"lon\":{slon:.2}}},\"heart\":{{\"bpm\":72,\"beats\":{beats},\"breaths\":{breaths}}},\"primals_alive\":{alive},\"capabilities\":{caps},\"tower_atomic\":{tower},\"swarmvine_gossip\":{vine},\"hex_membrane_svg\":\"{}\",\"solar_atlas_svg\":\"{}\"}}",
        gate_name(), esc(&utc), esc(&hex_svg), esc(&atlas_svg)
    )
}
