//! anderson_qs.rs — Pure-Rust Anderson-QS (Papers 01, 43, 46) + Tailbone & SporePrint Dogfood (<100 lines).

use super::anderson_3d_svg::render_anderson_3d_svg;
use super::json_min::esc;
use std::f64::consts::PI;
use std::path::Path;

pub fn pielou_evenness(counts: &[u64]) -> f64 {
    let tot: u64 = counts.iter().sum();
    let s = counts.iter().filter(|&&c| c > 0).count();
    if tot == 0 || s <= 1 { return 0.0; }
    let h: f64 = counts.iter().filter(|&&c| c > 0).map(|&c| {
        let p = c as f64 / tot as f64;
        -p * p.ln()
    }).sum();
    (h / (s as f64).ln()).clamp(0.0, 1.0)
}

pub fn xi_dim(w: f64, e: f64, d_eff: f64) -> f64 {
    let xi1 = 105.0 * (4.0 - e * e).max(0.01) / (w * w + 0.01);
    if d_eff <= 1.0 { return xi1; }
    let xi2 = xi1 * (PI * (xi1 / 10.0).min(28.0)).min(28.0).exp();
    if d_eff <= 2.0 { return (xi1.ln() * (2.0 - d_eff) + xi2.ln() * (d_eff - 1.0)).exp(); }
    let xi3 = if w < 16.5 { 1e12 } else { xi1.max(1.0) * (w / 16.5 - 1.0).powf(-1.57).max(0.1) };
    if d_eff < 3.0 { (xi2.ln() * (3.0 - d_eff) + xi3.ln() * (d_eff - 2.0)).exp() } else { xi3 }
}

pub fn perm(w: f64, e: f64, d: f64, l: f64) -> f64 {
    (-l / xi_dim(w, e, d).max(1e-9)).exp().clamp(0.0, 1.0)
}

fn dir_lines_and_top(dir: &Path, ext: &str, top: &mut Vec<(String, usize)>) -> (usize, usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return (0, 0) };
    let (mut files, mut lines) = (0usize, 0usize);
    for ent in rd.flatten() {
        let p = ent.path();
        if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(ext)) {
            if let Ok(txt) = std::fs::read_to_string(&p) {
                let lc = txt.lines().count();
                files += 1; lines += lc;
                if lc > 500 {
                    if let Some(name) = p.file_name() {
                        top.push((name.to_string_lossy().into_owned(), lc));
                    }
                }
            }
        }
    }
    (files, lines)
}

pub fn build_anderson_json(repo: &Path, theta: f64, phi: f64, human_hits: u64, chorus_hits: u64) -> String {
    let mut monoliths: Vec<(String, usize)> = Vec::new();
    let (rs_f, rs_l) = dir_lines_and_top(&repo.join("primals/gaia-hud-rs/src"), ".rs", &mut monoliths);
    let (rx_f, rx_l) = dir_lines_and_top(&repo.join("static/js/redox"), ".js", &mut monoliths);
    let (_, pi_l) = dir_lines_and_top(&repo.join("runtime"), ".pi", &mut monoliths);
    let (_, ht_l) = dir_lines_and_top(&repo.join("static"), ".html", &mut monoliths);
    let (_, js_l) = dir_lines_and_top(&repo.join("static/js"), ".js", &mut monoliths);
    let sp_papers = std::fs::read_dir(repo.join("sporePrint/content/science")).map_or(33, |r| r.count());
    monoliths.sort_by(|a, b| b.1.cmp(&a.1));

    let pop_counts = [18, human_hits.max(30), chorus_hits.max(40), 25, 12, 9];
    let j_pop = pielou_evenness(&pop_counts);
    let w_pop = 0.5 + 14.5 * (1.0 - j_pop);
    let specs = [
        ("sovereign", 3.0, 5.0, w_pop * 0.10, 0.35, 0.98),
        ("human", 3.0, 10.0, w_pop * 0.20, 0.65, 0.94),
        ("chorus", 2.0, 100.0, w_pop * 0.50, 1.20, 0.84),
        ("ghost", 1.5, 50.0, w_pop * 0.80, 0.90, 0.58),
        ("spectrum", 1.0, 500.0, w_pop * 0.30, 1.85, 0.22),
        ("stealth", 1.0, 200.0, w_pop * 1.50, 1.95, 0.01),
    ];
    let mut mode_items = Vec::new();
    let mut pts_3d = Vec::new();
    let (mut p_max, mut p_min, mut im_sq) = (0.0_f64, 1.0_f64, 0.0_f64);
    for (name, d, l, w, e, p_obs) in specs {
        let p_pred = perm(w, e, d, l);
        let im = p_obs - p_pred;
        p_max = p_max.max(p_obs); p_min = p_min.min(p_obs); im_sq += im * im;
        pts_3d.push((name, d, p_pred, im));
        mode_items.push(format!(
            "{{\"mode\":\"{name}\",\"d_eff\":{d:.1},\"L\":{l:.0},\"w_eff\":{w:.2},\"p_pred\":{p_pred:.4},\"p_obs\":{p_obs:.4},\"im_residual\":{im:.4}}}"
        ));
    }
    let sel_s = p_max - p_min;
    let im_mag = im_sq.sqrt();
    let cns_pns = ((rs_l + sp_papers * 120) as f64) / ((pi_l + ht_l + js_l).max(1) as f64);
    let mono_json: Vec<String> = monoliths.iter().take(8).map(|(n, l)| {
        let w_file = ((*l as f64) / 100.0).min(24.0);
        let im_cost = (1.0 - perm(w_file, 1.4, 1.0, 40.0)).clamp(0.0, 1.0);
        format!("{{\"file\":\"{}\",\"lines\":{l},\"w_eff\":{w_file:.2},\"im_cost\":{im_cost:.3}}}", esc(n))
    }).collect();
    let svg = render_anderson_3d_svg(theta, phi, w_pop, sel_s, im_mag, &pts_3d);
    format!(
        "{{\"ok\":true,\"pielou_j\":{j_pop:.4},\"w_pop\":{w_pop:.2},\"w_critical\":16.5,\"selectivity_s\":{sel_s:.4},\"im_magnitude\":{im_mag:.4},\"tailbone\":{{\"redox_rs_files\":{rs_f},\"redox_rs_lines\":{rs_l},\"redox_js_files\":{rx_f},\"redox_js_lines\":{rx_l},\"sporeprint_science_papers\":{sp_papers},\"legacy_pi_lines\":{pi_l},\"legacy_html_lines\":{ht_l},\"legacy_js_lines\":{js_l},\"cns_pns_ratio\":{cns_pns:.4},\"target_inv_ln2\":1.4427,\"molar_mass_max\":144.902}},\"modes\":[{}],\"monolith_queue\":[{}],\"svg_3d\":\"{}\"}}",
        mode_items.join(","), mono_json.join(","), esc(&svg)
    )
}
