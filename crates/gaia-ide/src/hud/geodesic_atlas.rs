//! geodesic_atlas.rs — Pure-Rust Spherical Geodesic Triangle, Bearings & Time-Travel Atlas (<100 lines).

use super::json_min::esc;
use std::f64::consts::PI;
use std::time::{SystemTime, UNIX_EPOCH};

const DEG: f64 = PI / 180.0;
const EARTH_KM: f64 = 6371.0088;

fn apart_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let c = (lat1 * DEG).sin() * (lat2 * DEG).sin()
        + (lat1 * DEG).cos() * (lat2 * DEG).cos() * ((lon1 - lon2) * DEG).cos();
    c.clamp(-1.0, 1.0).acos() / DEG
}

fn bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let (a, b, d) = (lat1 * DEG, lat2 * DEG, (lon2 - lon1) * DEG);
    let y = d.sin() * b.cos();
    let x = a.cos() * b.sin() - a.sin() * b.cos() * d.cos();
    (y.atan2(x) / DEG).rem_euclid(360.0)
}

pub fn build_geodesic_json(ahead_hours: f64) -> String {
    let now_s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as f64;
    let sim_s = (now_s + ahead_hours * 3600.0).max(0.0);
    let day_s = sim_s.rem_euclid(86_400.0);
    let sub_lon = 180.0 - (day_s / 86_400.0) * 360.0;
    let doy = ((sim_s / 86_400.0) + 332.0).rem_euclid(365.2425);
    let sub_lat = -23.44 * ((2.0 * PI / 365.2425) * (doy + 10.0)).cos();
    let hh = (day_s / 3600.0) as u64;
    let mm = ((day_s % 3600.0) / 60.0) as u64;

    // Sovereign Geodesic Triangle: Michigan Homestead <-> Greenwich <-> Alexandria (+ Frankfurt & Tokyo)
    let pins = [
        ("michigan", "Michigan π-Hearth", 42.73, -84.55, "#4ade80"),
        ("greenwich", "Greenwich 0°", 51.48, 0.00, "#60a5fa"),
        ("alexandria", "Alexandria Eratosthenes", 31.20, 29.92, "#fde047"),
        ("frankfurt", "golgi-de Frankfurt", 50.11, 8.68, "#c084fc"),
        ("tokyo", "golgi-jp Tokyo", 35.68, 139.69, "#fb7185"),
    ];
    let tri = [pins[0], pins[1], pins[2]];
    let mut legs_json = Vec::new();
    let mut angle_sum = 0.0_f64;
    for i in 0..3 {
        let (_, na, la, loa, _) = tri[i];
        let (_, nb, lb, lob, _) = tri[(i + 1) % 3];
        let (_, _, lc, loc, _) = tri[(i + 2) % 3];
        let d = apart_deg(la, loa, lb, lob);
        let brg = bearing_deg(la, loa, lb, lob);
        let mut corner = (bearing_deg(la, loa, lb, lob) - bearing_deg(la, loa, lc, loc)).abs();
        if corner > 180.0 { corner = 360.0 - corner; }
        angle_sum += corner;
        legs_json.push(format!(
            "{{\"from\":\"{na}\",\"to\":\"{nb}\",\"deg\":{d:.2},\"km\":{:.0},\"bearing\":{brg:.1},\"corner_deg\":{corner:.2}}}",
            d * DEG * EARTH_KM
        ));
    }
    let excess_deg = (angle_sum - 180.0).max(0.0);

    let proj = |lat: f64, lon: f64| -> (f64, f64) { (260.0 + (lon / 180.0) * 230.0, 118.0 - (lat / 90.0) * 88.0) };
    let (x0, y0) = proj(tri[0].2, tri[0].3);
    let (x1, y1) = proj(tri[1].2, tri[1].3);
    let (x2, y2) = proj(tri[2].2, tri[2].3);
    let (sx, sy) = proj(sub_lat, sub_lon);
    let mut pin_svg = format!(
        "<polygon points=\"{x0:.1},{y0:.1} {x1:.1},{y1:.1} {x2:.1},{y2:.1}\" fill=\"#4ade8018\" stroke=\"#4ade80\" stroke-width=\"1.5\"/>"
    );
    for (_, lbl, lat, lon, col) in pins {
        let (px, py) = proj(lat, lon);
        pin_svg.push_str(&format!(
            "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"4.5\" fill=\"{col}\"/>\
             <text x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{col}\" font-size=\"7.8\" font-family=\"monospace\">{lbl}</text>",
            py - 7.0
        ));
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 520 236\" style=\"width:100%;height:auto;background:#050912;border-radius:10px;border:1px solid #60a5fa55\">\
         <text x=\"12\" y=\"18\" fill=\"#93c5fd\" font-size=\"9.5\" font-family=\"monospace\" font-weight=\"bold\">🌍 GEODESIC ATLAS · Spherical Triangle &amp; Solar Time-Travel ({hh:02}:{mm:02} UTC · Δt={ahead_hours:+.1}h)</text>\
         <rect x=\"30\" y=\"28\" width=\"460\" height=\"180\" fill=\"#081120\" stroke=\"#1e293b\"/>\
         <line x1=\"{sx:.1}\" y1=\"28\" x2=\"{sx:.1}\" y2=\"208\" stroke=\"#fde04788\" stroke-dasharray=\"3 3\"/>\
         <circle cx=\"{sx:.1}\" cy=\"{sy:.1}\" r=\"7\" fill=\"#fde047\" stroke=\"#fb923c\" stroke-width=\"2\"/>\
         {pin_svg}\
         <text x=\"12\" y=\"225\" fill=\"#94a3b8\" font-size=\"8.1\" font-family=\"monospace\">Girard Spherical Sum = {angle_sum:.2}° (Excess +{excess_deg:.2}° &gt; 180° flat plane) · Subsolar ({sub_lat:.1}°, {sub_lon:.1}°)</text>\
         </svg>"
    );
    format!(
        "{{\"ok\":true,\"ahead_hours\":{ahead_hours:.1},\"sim_utc\":\"{hh:02}:{mm:02} UTC\",\"subsolar\":{{\"lat\":{sub_lat:.2},\"lon\":{sub_lon:.2}}},\"angle_sum_deg\":{angle_sum:.2},\"spherical_excess_deg\":{excess_deg:.2},\"legs\":[{}],\"atlas_svg\":\"{}\"}}",
        legs_json.join(","), esc(&svg)
    )
}
