//! ectoderm.rs — Eats all 365 paintings across 3 silos into the 5-Band Redox Prism (<100 lines).

use super::json_min::esc;
use std::path::Path;

pub fn classify_redox(name: &str) -> (&'static str, &'static str, &'static str) {
    let s = name.to_ascii_lowercase();
    if s.contains("slapp") || s.contains("zk") || s.contains("horror") || s.contains("tarot")
        || s.contains("visitor") || s.contains("talos") || s.contains("melt") || s.contains("legal")
    {
        ("violet", "4D/5D Transform · ZK", "silver_ring")
    } else if s.contains("klein") || s.contains("lens") || s.contains("url") || s.contains("outside")
        || s.contains("pifilter") || s.contains("backscan") || s.contains("time") || s.contains("flood") || s.contains("ssh")
    {
        ("ox", "1D Line · Medial Twist", "mesoderm")
    } else if s.contains("gaiau") || s.contains("engine") || s.contains("galaxy") || s.contains("4th-seat")
        || s.contains("5090") || s.contains("hard-") || s.contains("iron") || s.contains("planet") || s.contains("pi-")
    {
        ("blue", "3D Volume · Oxidize", "mesoderm")
    } else if s.contains("kevin") || s.contains("identity") || s.contains("heather") || s.contains("dasean")
        || s.contains("bushmaster") || s.contains("fossil") || s.contains("sourdough") || s.contains("pins-") || s.contains("portrait")
    {
        ("red", "0D Point · Reduce/Seed", "endoderm")
    } else {
        ("green", "2D Plane · Live Ectoderm", "ectoderm")
    }
}

fn clean_title(fname: &str) -> String {
    let stem = fname.rsplit_once('.').map_or(fname, |(a, _)| a);
    stem.replace(['-', '_'], " ")
}

pub fn eat_all_paintings(repo: &Path, band_filter: &str, query: &str) -> String {
    let dirs = ["paintings", "data/paintings", "static/paintings"];
    let mut raw: Vec<(String, String, &'static str)> = Vec::with_capacity(380);
    for rel in dirs {
        if let Ok(rd) = std::fs::read_dir(repo.join(rel)) {
            let mut sub: Vec<String> = rd
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|f| {
                    let l = f.to_ascii_lowercase();
                    l.ends_with(".jpg") || l.ends_with(".png") || l.ends_with(".webp")
                })
                .collect();
            sub.sort();
            for f in sub {
                raw.push((f.clone(), format!("/paintings/{f}"), rel));
            }
        }
    }
    let total = raw.len();
    let q = query.trim().to_ascii_lowercase();
    let bf = band_filter.trim().to_ascii_lowercase();
    let (mut c_red, mut c_ox, mut c_grn, mut c_blu, mut c_vio) = (0usize, 0, 0, 0, 0);
    let mut items = Vec::with_capacity(raw.len());

    for (idx, (fname, url, silo)) in raw.iter().enumerate() {
        let (band, dim_label, tissue) = classify_redox(fname);
        match band {
            "red" => c_red += 1,
            "ox" => c_ox += 1,
            "blue" => c_blu += 1,
            "violet" => c_vio += 1,
            _ => c_grn += 1,
        }
        if !bf.is_empty() && bf != "all" && bf != band { continue; }
        if !q.is_empty() && !fname.to_ascii_lowercase().contains(&q) && !tissue.contains(&q) { continue; }
        let deg = idx % 365;
        let canonical = format!("R6-{:03}-{}-{}", idx + 1, band, fname);
        items.push(format!(
            "{{\"idx\":{},\"deg\":{},\"name\":\"{}\",\"canonical\":\"{}\",\"title\":\"{}\",\"url\":\"{}\",\"silo\":\"{}\",\"band\":\"{}\",\"dim\":\"{}\",\"tissue\":\"{}\"}}",
            idx + 1, deg, esc(fname), esc(&canonical), esc(&clean_title(fname)), esc(url), silo, band, esc(dim_label), tissue
        ));
    }
    format!(
        "{{\"ok\":true,\"total_eaten\":{},\"orbital_ring\":\"R6-365d\",\"pi_selectivity\":0.31831,\"silos_healed\":3,\"bands\":{{\"red\":{},\"ox\":{},\"green\":{},\"blue\":{},\"violet\":{}}},\"returned\":{},\"paintings\":[{}]}}",
        total, c_red, c_ox, c_grn, c_blu, c_vio, items.len(), items.join(",")
    )
}
