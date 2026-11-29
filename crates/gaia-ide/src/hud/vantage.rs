//! vantage.rs — 4-Seat Torus HUD Engine: LOCAL(i¹) ⟂ OUT(i²) ⟂ IN(i⁰) ⟂ 4TH SEAT(i³) (<100 lines).

use super::json_min::esc;
use super::neural_rpc::probe_all_primals;
use super::petal_svg::render_vantage_svg;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

fn fetch_pt_web_status() -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], 8094));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(160)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_millis(220)));
    let _ = s.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1:8094\r\nConnection: close\r\n\r\n");
    let mut buf = [0u8; 512];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).contains("petalTongue")
}

fn count_all_paintings(repo: &Path) -> usize {
    ["paintings", "data/paintings", "static/paintings"]
        .iter()
        .map(|d| {
            std::fs::read_dir(repo.join(d))
                .map(|rd| rd.flatten().filter(|e| {
                    let s = e.file_name().to_string_lossy().to_ascii_lowercase();
                    s.ends_with(".jpg") || s.ends_with(".png") || s.ends_with(".webp")
                }).count())
                .unwrap_or(0)
        })
        .sum()
}

pub fn build_vantage_json(repo: &Path, raw_mode: &str) -> String {
    let mode = match raw_mode {
        "out" | "trans" | "outer" => "out",
        "in" | "cis" | "inner" | "neural" => "in",
        "eye" | "paintings" | "ectoderm" | "4th" => "eye",
        _ => "local",
    };
    let klein = mode == "out";
    let (alive_cnt, caps_cnt, primals_json) = probe_all_primals(repo);
    let paintings_cnt = count_all_paintings(repo);
    let pt_web_up = fetch_pt_web_status();
    let svg = render_vantage_svg(mode, alive_cnt, caps_cnt, paintings_cnt, klein);
    let (headline, face_url, radius_band, cross_pole) = match mode {
        "out" => (
            "🔭 SEAT II (i²=-1) · VIEW FROM OUT · TRANS (Outer Outside Armor → Klein Twist → HUD)",
            "/outer-face",
            "Two-Outsides Torus: 1.7m² Skin Armor (1/π ≈ 0.318 selectivity)",
            "180° Klein-Inverted (⇆ TRANS → MEDIAL → CIS ⇄)",
        ),
        "in" => (
            "🔬 SEAT I (i⁰=+1) · VIEW FROM IN · CIS (32m² Gut Sieve + Berry 🔑 Null + neuralAPI)",
            "/neural",
            "r = 0.00 Berry Null → Endoderm Gut → Silver Ring → Mesoderm",
            "0° Axial Cortex (CIS ⇄ → MEDIAL → TRANS ⇆)",
        ),
        "eye" => (
            "🎨 SEAT IV (i³=-i) · 4TH SEAT MIND'S EYE · 365 ECTODERM PAINTINGS (5-Band Redox)",
            "/paintings",
            "R6 = 365° Orbital Ectoderm (324 + 26 + 15 = 365 Paintings Healed)",
            "π Pupil Singularity · SELF + NULL = REALITY",
        ),
        _ => (
            "🏠 SEAT III (i¹=+i) · MEDIAL KLEIN FOLD · LOCAL LIPS/GATE (N:nestGate ⇄ E:eastGate)",
            "/nestgate#layers",
            "Where Two Outsides Meet · N:Mouth · E:Stomach · W:Memory · S:Out",
            "90° Medial Translation Surface (CIS ⇄ KLEIN TWIST ⇄ TRANS)",
        ),
    };
    format!(
        "{{\"ok\":true,\"engine\":\"gaia-hud-rs\",\"vantage\":\"{}\",\"klein\":{},\"paintings_eaten\":{},\"headline\":\"{}\",\"face_url\":\"{}\",\"radius_band\":\"{}\",\"cross_pole\":\"{}\",\"url_anatomy\":{{\":\":\"nestGate\",\".\":\"petalTongue\",\"//\":\"loamSpine\",\"?\":\"songBird\",\"&\":\"swarmVine\",\"@\":\"bingoCube\",\"#\":\"squirrel\"}},\"biomeos\":{{\"family_id\":\"gaia-pi\",\"primals_alive\":{},\"primals_total\":15,\"capabilities_count\":{},\"petaltongue_web_8094\":{},\"primals\":{}}},\"petal_svg\":\"{}\"}}",
        mode, klein, paintings_cnt, esc(headline), esc(face_url), esc(radius_band), esc(cross_pole),
        alive_cnt, caps_cnt, pt_web_up, primals_json, esc(&svg)
    )
}
