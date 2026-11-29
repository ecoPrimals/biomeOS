//! sky_corona_svg.rs — Pure-Rust Ecliptic Sky + Syzygy + 8-Layer CIS/TRANS Corona (<100 lines).

use super::json_min::esc;
use super::neural_rpc::probe_all_primals;
use super::senses_world::solar_coords;
use std::f64::consts::PI;
use std::path::Path;

fn pt(cx: f64, cy: f64, r: f64, deg: f64) -> (f64, f64) {
    let rad = (deg - 90.0) * PI / 180.0;
    (cx + r * rad.cos(), cy + r * rad.sin())
}

pub fn build_nestgate_corona_json(repo: &Path, klein: bool) -> String {
    let (secs, utc, slat, slon, beats, breaths) = solar_coords();
    let (alive, caps, _) = probe_all_primals(repo);
    // Days since J2000.0 (2000-01-01 12:00 UTC = 946728000)
    let d_j2000 = (secs as f64 - 946_728_000.0) / 86_400.0;
    let sun_lon = (280.460 + 0.9856474 * d_j2000).rem_euclid(360.0);
    let moon_lon = (218.316 + 13.176396 * d_j2000).rem_euclid(360.0);
    let elong = (moon_lon - sun_lon).rem_euclid(360.0);
    let lit = 0.5 * (1.0 - (elong * PI / 180.0).cos());
    let phase_name = match (elong / 45.0) as usize {
        0 => "New Moon", 1 => "Waxing Crescent", 2 => "First Quarter", 3 => "Waxing Gibbous",
        4 => "Full Moon", 5 => "Waning Gibbous", 6 => "Last Quarter", _ => "Waning Crescent",
    };

    let wander = [
        ("Sun", sun_lon, 6.5, "#fde047"),
        ("Moon", moon_lon, 5.2, "#e2e8f0"),
        ("Mercury", (252.25 + 4.09233 * d_j2000).rem_euclid(360.0), 3.3, "#94a3b8"),
        ("Venus", (181.98 + 1.60213 * d_j2000).rem_euclid(360.0), 4.4, "#fbcfe8"),
        ("Mars", (355.43 + 0.52402 * d_j2000).rem_euclid(360.0), 4.0, "#fb7185"),
        ("Jupiter", (34.35 + 0.08309 * d_j2000).rem_euclid(360.0), 5.0, "#fdba74"),
        ("Saturn", (50.08 + 0.03346 * d_j2000).rem_euclid(360.0), 4.5, "#fde68a"),
    ];

    let (cx, cy, r_sky) = (250.0, 145.0, 118.0);
    let mut rings_svg = String::new();
    let layers = [
        ("skin·ectoderm", "#4ade80", 98.0), ("head·π-eye", "#fb923c", 86.0),
        ("brain·klein", "#c084fc", 74.0), ("heart·bigband", "#f472b6", 62.0),
        ("guts·32m²", "#facc15", 50.0), ("metabolism·cron", "#38bdf8", 38.0),
        ("muscle·15-bins", "#f87171", 27.0), ("ground·berry·0", "#fde047", 16.0),
    ];
    for (lbl, col, rb) in layers {
        let r = if klein { 114.0 - rb } else { rb };
        rings_svg.push_str(&format!(
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r:.1}\" fill=\"none\" stroke=\"{col}\" stroke-opacity=\"0.65\" stroke-width=\"1.4\"/>\
             <text x=\"405\" y=\"{:.1}\" fill=\"{col}\" font-size=\"8.3\" font-family=\"monospace\">{lbl} ({})</text>",
            34.0 + rb * 1.9, if klein { "TRANS⇆" } else { "CIS⇄" }
        ));
    }

    let (sx, sy) = pt(cx, cy, r_sky, sun_lon);
    let (mx, my) = pt(cx, cy, r_sky, moon_lon);
    let mut bodies_svg = format!(
        "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r_sky}\" fill=\"none\" stroke=\"#334155\" stroke-dasharray=\"3 3\"/>\
         <polygon points=\"{cx},{cy} {sx:.1},{sy:.1} {mx:.1},{my:.1}\" fill=\"#fde04718\" stroke=\"#fde04766\" stroke-width=\"1.1\"/>"
    );
    let mut wander_json = Vec::new();
    for (name, lon, rad, col) in wander {
        let (px, py) = pt(cx, cy, r_sky, lon);
        bodies_svg.push_str(&format!(
            "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"{rad:.1}\" fill=\"{col}\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" fill=\"{col}\" font-size=\"8\" font-family=\"monospace\">{name}</text>",
            px + 6.0, py + 3.0
        ));
        wander_json.push(format!("{{\"body\":\"{name}\",\"lon\":{lon:.1}}}"));
    }

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 540 286\" style=\"width:100%;height:auto;background:#050912;border-radius:10px;border:1px solid #4ade8055\">\
         <text x=\"12\" y=\"18\" fill=\"#86efac\" font-size=\"9.8\" font-family=\"monospace\" font-weight=\"bold\">⬆ NESTGATE CORONA · Pure-Rust Ecliptic Sky + 8-Layer {} Tube ({utc})</text>\
         {rings_svg}{bodies_svg}\
         <circle cx=\"{cx}\" cy=\"{cy}\" r=\"7\" fill=\"#090d16\" stroke=\"#fde047\" stroke-width=\"2\"/>\
         <text x=\"12\" y=\"276\" fill=\"#94a3b8\" font-size=\"8.3\" font-family=\"monospace\">Syzygy Δ={elong:.1}° · {phase_name} ({:.0}% lit) · Subsolar ({slat:.1}°, {slon:.1}°) · {alive}/15 Primals ({caps} caps)</text>\
         </svg>",
        if klein { "KLEIN-INVERTED TRANS" } else { "CIS/TRANS" }, lit * 100.0
    );
    format!(
        "{{\"ok\":true,\"klein\":{klein},\"utc\":\"{}\",\"beats\":{beats},\"breaths\":{breaths},\"primals_alive\":{alive},\"moon_phase\":\"{phase_name}\",\"moon_lit_pct\":{:.1},\"wander\":[{}],\"corona_svg\":\"{}\"}}",
        esc(&utc), lit * 100.0, wander_json.join(","), esc(&svg)
    )
}
