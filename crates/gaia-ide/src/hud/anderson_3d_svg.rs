//! anderson_3d_svg.rs — Paper 55 flatten_3d() Rotatable Anderson Mobility-Edge Sphere SVG (<100 lines).

use std::f64::consts::PI;

fn proj3d(x: f64, y: f64, z: f64, th: f64, ph: f64) -> (f64, f64, f64) {
    let (st, ct) = th.sin_cos();
    let (sp, cp) = ph.sin_cos();
    let x1 = x * ct + z * st;
    let z1 = -x * st + z * ct;
    let y2 = y * cp - z1 * sp;
    let z2 = y * sp + z1 * cp;
    let persp = 320.0 / (320.0 - z2).max(110.0);
    (260.0 + x1 * persp, 118.0 - y2 * persp, z2)
}

pub fn render_anderson_3d_svg(
    theta_deg: f64,
    phi_deg: f64,
    w_pop: f64,
    sel_s: f64,
    im_mag: f64,
    modes: &[(&str, f64, f64, f64)],
) -> String {
    let (th, ph) = (theta_deg * PI / 180.0, phi_deg * PI / 180.0);
    let mut wire = String::new();
    for ring in [-50.0_f64, 0.0, 50.0] {
        let r = (84.0_f64 * 84.0 - ring * ring).max(1.0).sqrt();
        let mut d = String::new();
        for step in 0..=24 {
            let a = (step as f64 / 24.0) * 2.0 * PI;
            let (u, v, _) = proj3d(r * a.cos(), ring, r * a.sin(), th, ph);
            d.push_str(&format!("{}{u:.1},{v:.1} ", if step == 0 { "M" } else { "L" }));
        }
        wire.push_str(&format!("<path d=\"{d}\" fill=\"none\" stroke=\"#1e293b\" stroke-width=\"1.1\"/>"));
    }
    for mer in [0.0_f64, 60.0, 120.0] {
        let mrad = mer * PI / 180.0;
        let mut d = String::new();
        for step in 0..=24 {
            let a = (step as f64 / 24.0) * 2.0 * PI;
            let (u, v, _) = proj3d(84.0 * a.sin() * mrad.cos(), 84.0 * a.cos(), 84.0 * a.sin() * mrad.sin(), th, ph);
            d.push_str(&format!("{}{u:.1},{v:.1} ", if step == 0 { "M" } else { "L" }));
        }
        wire.push_str(&format!("<path d=\"{d}\" fill=\"none\" stroke=\"#334155\" stroke-dasharray=\"3 3\" stroke-width=\"1\"/>"));
    }

    let cols = ["#4ade80", "#2dd4bf", "#fde047", "#c084fc", "#fb923c", "#fb7185"];
    let mut projected: Vec<(f64, String)> = Vec::new();
    for (idx, (name, d_eff, p_pred, im)) in modes.iter().enumerate() {
        let ang = (idx as f64) * (2.0 * PI / 6.0) + 0.35;
        let rad = 24.0 + (*d_eff / 3.0) * 58.0;
        let y3 = (*im * 95.0).clamp(-72.0, 72.0);
        let (u, v, z_depth) = proj3d(rad * ang.cos(), y3, rad * ang.sin(), th, ph);
        let col = cols[idx % cols.len()];
        let r_dot = (4.2 + *p_pred * 4.5) * (1.0 + z_depth / 260.0).clamp(0.65, 1.45);
        let op = if z_depth >= 0.0 { "0.95" } else { "0.48" };
        let node_svg = format!(
            "<line x1=\"260\" y1=\"118\" x2=\"{u:.1}\" y2=\"{v:.1}\" stroke=\"{col}\" stroke-opacity=\"{op}\" stroke-width=\"1.2\"/>\
             <circle cx=\"{u:.1}\" cy=\"{v:.1}\" r=\"{r_dot:.1}\" fill=\"{col}\" fill-opacity=\"{op}\" stroke=\"#0f172a\" stroke-width=\"1.2\"/>\
             <text x=\"{:.1}\" y=\"{:.1}\" fill=\"{col}\" fill-opacity=\"{op}\" font-size=\"8.2\" font-family=\"monospace\">{name}({d_eff:.1}D)</text>",
            u + 7.0, v + 3.0
        );
        projected.push((z_depth, node_svg));
    }
    projected.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let nodes: String = projected.into_iter().map(|(_, s)| s).collect();

    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 520 232\" style=\"width:100%;height:auto;background:#050912;border-radius:8px;border:1px solid #c084fc66\">\
         <text x=\"10\" y=\"16\" fill=\"#e9d5ff\" font-size=\"9.4\" font-family=\"monospace\" font-weight=\"bold\">⚖️ Paper 55 flatten_3d() Unlocked · 3D Anderson Mobility Sphere (θ={theta_deg:.0}°, φ={phi_deg:.0}°)</text>\
         <text x=\"510\" y=\"16\" text-anchor=\"end\" fill=\"#86efac\" font-size=\"8.8\" font-family=\"monospace\">W={w_pop:.2}/16.5 · S={sel_s:.3} · ‖Im‖={im_mag:.3}</text>\
         {wire}\
         <circle cx=\"260\" cy=\"118\" r=\"6\" fill=\"#fde047\"/>\
         <text x=\"260\" y=\"133\" text-anchor=\"middle\" fill=\"#fde047\" font-size=\"7.5\" font-family=\"monospace\">O·Berry(0,0,0)</text>\
         {nodes}\
         <text x=\"10\" y=\"223\" fill=\"#94a3b8\" font-size=\"8\" font-family=\"monospace\">Radius = d_eff (1D localized → 3D extended) · Y-axis = Im(P) adaptation residual · Cost = √π unlocked</text>\
         </svg>"
    )
}
