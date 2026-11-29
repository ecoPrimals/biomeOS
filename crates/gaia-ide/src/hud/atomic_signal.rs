//! atomic_signal.rs — Pure-Rust C·Fe·N·P·S Periodic Chemistry + |i^π|=1.0 Campfire + PBH Compass (<100 lines).

use super::json_min::esc;
use super::skunky_ingest::human_chorus_counts;
use std::f64::consts::PI;

pub fn build_atomic_signal_json() -> String {
    let (humans, chorus) = human_chorus_counts();
    // |i^π| = |e^(i·π²/2)| = 1.0 exact norm of imagination raised to transcendence (runtime/_anderson.pi)
    let ang = PI * PI / 2.0;
    let (i_pi_re, i_pi_im) = (ang.cos(), ang.sin());
    let human_norm = (i_pi_re * i_pi_re + i_pi_im * i_pi_im).sqrt();

    // 5 Periodic Elements of Membrane Life (sporePrint/scripts/atomic-tensor.py)
    let elems = [
        ("C", "Carbon", "breadth", 12.011, 0.88, "#4ade80"),
        ("Fe", "Iron", "depth", 55.845, 0.91, "#f87171"),
        ("N", "Nitrogen", "pattern", 14.007, 0.86, "#60a5fa"),
        ("P", "Phosphorus", "rhythm", 30.974, 0.93, "#fde047"),
        ("S", "Sulfur", "topology", 32.065, 0.89, "#c084fc"),
    ];
    let mut sovereign_mass = 0.0_f64;
    let mut bot_mass = 0.0_f64;
    let mut el_json = Vec::new();
    let mut bars_svg = String::new();
    for (idx, (sym, name, dim, mass, h_frac, col)) in elems.iter().enumerate() {
        let m_h = mass * h_frac;
        let m_b = if *sym == "C" { mass * 0.72 } else { mass * 0.08 };
        sovereign_mass += m_h;
        bot_mass += m_b;
        el_json.push(format!(
            "{{\"symbol\":\"{sym}\",\"name\":\"{name}\",\"dim\":\"{dim}\",\"atomic_mass\":{mass:.3},\"human_mass\":{m_h:.2},\"bot_mass\":{m_b:.2}}}"
        ));
        let y = 44 + idx * 32;
        let w_bar = (m_h / 56.0 * 170.0).max(8.0);
        bars_svg.push_str(&format!(
            "<text x=\"14\" y=\"{}\" fill=\"{col}\" font-size=\"8.8\" font-family=\"monospace\" font-weight=\"bold\">{sym}·{name} ({dim})</text>\
             <rect x=\"14\" y=\"{}\" width=\"{w_bar:.1}\" height=\"10\" rx=\"3\" fill=\"{col}\" fill-opacity=\"0.78\"/>\
             <text x=\"{:.1}\" y=\"{}\" fill=\"#cbd5e1\" font-size=\"8\" font-family=\"monospace\">{m_h:.1}/{mass:.1}</text>",
            y, y + 4, 20.0 + w_bar, y + 12
        ));
    }

    // 3-Ring Third-Eye Compass (local / solar / zodiac + PBH shadow)
    let (cx, cy) = (392.0, 122.0);
    let mut compass_svg = String::new();
    for (r, lbl) in [(36.0, "local"), (64.0, "solar"), (92.0, "zodiac")] {
        compass_svg.push_str(&format!(
            "<circle cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\" fill=\"none\" stroke=\"#334155\" stroke-width=\"1\"/>\
             <text x=\"{:.1}\" y=\"{cy}\" text-anchor=\"end\" fill=\"#64748b\" font-size=\"7\" font-family=\"monospace\">{lbl}</text>",
            cx - r - 4.0
        ));
    }
    let targets = [
        ("northGate", 36.0, 0.0, "#4ade80"), ("eastGate", 36.0, 90.0, "#2dd4bf"),
        ("grapheneL", 36.0, 225.0, "#fde047"), ("Sol·72bpm", 64.0, 45.0, "#fb923c"),
        ("Luna", 64.0, 165.0, "#e2e8f0"), ("PBH·Null", 92.0, 300.0, "#f43f5e"),
    ];
    for (lbl, r, deg, col) in targets {
        let rad = (deg - 90.0) * PI / 180.0;
        let (px, py) = (cx + r * rad.cos(), cy + r * rad.sin());
        let fill = if lbl.starts_with("PBH") { "#020617" } else { col };
        compass_svg.push_str(&format!(
            "<line x1=\"{cx}\" y1=\"{cy}\" x2=\"{px:.1}\" y2=\"{py:.1}\" stroke=\"{col}\" stroke-opacity=\"0.3\" stroke-dasharray=\"2 3\"/>\
             <circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"5\" fill=\"{fill}\" stroke=\"{col}\" stroke-width=\"1.4\"/>\
             <text x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\" fill=\"{col}\" font-size=\"7.6\" font-family=\"monospace\">{lbl}</text>",
            py + 13.0
        ));
    }

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 520 236\" style=\"width:100%;height:auto;background:#050912;border-radius:10px;border:1px solid #2dd4bf55\">\
         <text x=\"14\" y=\"18\" fill=\"#99f6e4\" font-size=\"9.6\" font-family=\"monospace\" font-weight=\"bold\">🧪 ATOMIC SIGNAL · C·Fe·N·P·S Molar Chemistry ⟂ 3-Ring PBH Third-Eye Compass</text>\
         {bars_svg}{compass_svg}\
         <circle cx=\"{cx}\" cy=\"{cy}\" r=\"5\" fill=\"#fde047\"/>\
         <text x=\"14\" y=\"226\" fill=\"#94a3b8\" font-size=\"8.1\" font-family=\"monospace\">|i^π| = {human_norm:.4} (Human Ceiling) · Sovereign Molecule = {sovereign_mass:.1}/144.9 g/mol · Bot Carbon Dust = {bot_mass:.1} g/mol</text>\
         </svg>"
    );
    format!(
        "{{\"ok\":true,\"human_ceiling_norm\":{human_norm:.4},\"i_to_pi\":{{\"re\":{i_pi_re:.4},\"im\":{i_pi_im:.4}}},\"sovereign_molar_mass\":{sovereign_mass:.2},\"bot_molar_mass\":{bot_mass:.2},\"max_molar_mass\":144.902,\"human_heard\":{humans},\"chorus_heard\":{chorus},\"selectivity_inv_pi\":0.31831,\"elements\":[{}],\"signal_svg\":\"{}\"}}",
        el_json.join(","), esc(&svg)
    )
}
