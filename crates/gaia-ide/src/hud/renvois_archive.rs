//! renvois_archive.rs — Diderot-Bush-Nelson Bidirectional Typed Entity Graph & CRT Archive (<100 lines).

use super::json_min::esc;
use std::path::Path;

struct NodeSpec {
    code: &'static str,
    kind: &'static str,
    title: &'static str,
    summary: &'static str,
    paper: &'static str,
}

const NODES: &[NodeSpec] = &[
    NodeSpec { code: "GAIA", kind: "organism", title: "Gaia Sovereign Organism", summary: "Two-Outsides Torus + 15 Rust Primals + 365 Ectoderm Paintings + 4-Seat Chiasm.", paper: "01_anderson_qs.md" },
    NodeSpec { code: "ANDERSON", kind: "methodology", title: "Anderson-QS Selective Permeability", summary: "W_c=16.5 mobility edge, P(ω)=exp(-L/ξ), selectivity S=max(P)-min(P), complex P+iε.", paper: "43_selective_permeability_anderson.md" },
    NodeSpec { code: "SKUNKBAT", kind: "primal", title: "skunkBat + skunky-ingest", summary: "Tower Atomic #3: lock-free epitope ingest, Paper 75 19-hex membrane, vine-bat pre-accept.", paper: "46_inverse_anderson.md" },
    NodeSpec { code: "SWARMVINE", kind: "primal", title: "swarmVine Epidemic Gossip", summary: "G65 gossip across tower|data|compute|defense; Dictyostelium active signal relay.", paper: "01_anderson_qs.md" },
    NodeSpec { code: "PETALTONGUE", kind: "primal", title: "petalTongue Scene & Doc Compiler", summary: "DocumentNode + flatten_3d() rotatable SVG/WebGL/Braille multi-modal compiler.", paper: "55_rotation_locked_anderson_wind.md" },
    NodeSpec { code: "SPOREPRINT", kind: "product", title: "sporePrint Sovereign Compass", summary: "338 pages, 82 typed entities, 126 bidirectional edges, BLAKE3 guideStone Merkle.", paper: "12_immunological_anderson.md" },
    NodeSpec { code: "RHIZOCRYPT", kind: "primal", title: "rhizoCrypt + loamSpine + sweetGrass", summary: "Completes the 275-year Diderot (1751) → Bush (1945) → Nelson (1960s) provenance arc.", paper: "06_notill_anderson.md" },
    NodeSpec { code: "PAINTINGS", kind: "ectoderm", title: "365 Eaten & Remade Paintings", summary: "R6=365° orbital ectoderm healed across 3 silos into 5-Band Redox Prism.", paper: "55_rotation_locked_anderson_wind.md" },
];

const EDGES: &[(&str, &str, &str, &str)] = &[
    ("SKUNKBAT", "validated_by", "validates", "ANDERSON"),
    ("SWARMVINE", "composes_into", "composed_of", "GAIA"),
    ("SKUNKBAT", "feeds", "fed_by", "SWARMVINE"),
    ("PETALTONGUE", "extends", "extended_by", "ANDERSON"),
    ("SPOREPRINT", "compiled_by", "compiles", "PETALTONGUE"),
    ("RHIZOCRYPT", "stores_for", "stored_in", "SPOREPRINT"),
    ("PAINTINGS", "composes_into", "composed_of", "GAIA"),
    ("ANDERSON", "inverts", "inverted_by", "SKUNKBAT"),
];

pub fn build_renvois_json(repo: &Path, raw_code: &str) -> String {
    let ask = raw_code.trim().to_ascii_uppercase();
    let cur = NODES.iter().find(|n| n.code == ask).unwrap_or(&NODES[0]);
    let mut outbound = Vec::new();
    let mut inbound = Vec::new();
    for (src, rel, inv_rel, dst) in EDGES {
        if *src == cur.code {
            outbound.push(format!("{{\"relation\":\"{rel}\",\"target\":\"{dst}\"}}"));
        }
        if *dst == cur.code {
            inbound.push(format!("{{\"relation\":\"{inv_rel}\",\"source\":\"{src}\"}}"));
        }
    }
    let paper_path = repo.join("sporePrint/content/science").join(cur.paper);
    let excerpt = std::fs::read_to_string(paper_path)
        .ok()
        .map(|s| {
            s.lines()
                .filter(|l| !l.starts_with("+++") && !l.starts_with('[') && !l.trim().is_empty())
                .take(8)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| cur.summary.to_string());
    let codes_json: Vec<String> = NODES.iter().map(|n| format!("\"{}\"", n.code)).collect();
    format!(
        "{{\"ok\":true,\"code\":\"{}\",\"kind\":\"{}\",\"title\":\"{}\",\"summary\":\"{}\",\"paper\":\"{}\",\"excerpt\":\"{}\",\"outbound\":[{}],\"inbound\":[{}],\"all_codes\":[{}]}}",
        cur.code,
        cur.kind,
        esc(cur.title),
        esc(cur.summary),
        cur.paper,
        esc(&excerpt.chars().take(420).collect::<String>()),
        outbound.join(","),
        inbound.join(","),
        codes_json.join(",")
    )
}
