//! petal_svg.rs — Pure-Rust petalTongue Torus + 4-Seat + 5-Band Redox SVG Compiler (<100 lines).

pub fn render_vantage_svg(mode: &str, alive: usize, caps: usize, paintings: usize, klein: bool) -> String {
    let (title, accent, sub, seat_eq) = match mode {
        "out" => (
            "SEAT II (i²=-1) · FROM OUT · TRANS (Outer Outside Armor → HUD)",
            "#fb923c",
            "Two-Outsides Torus: 1.7m² Skin Armor (1/π filter) looking IN across Klein Twist",
            "🔭 OUT (TRANS) → [MEDIAL KLEIN] → CIS",
        ),
        "in" => (
            "SEAT I (i⁰=+1) · FROM IN · CIS (Inner Outside Gut Sieve + Berry Core)",
            "#2dd4bf",
            "32m² Gut Sieve + Cochlea + 3-Axis Vestibular + 15 Rust Primals looking OUT",
            "🔬 IN (CIS) → [BERRY 0.00] → TRANS",
        ),
        "eye" => (
            "SEAT IV (i³=-i) · 4TH SEAT MIND'S EYE · 365 ECTODERM SKIN",
            "#c084fc",
            "SELF + NULL = REALITY · π in Pupil · 365 Paintings in 5-Band Redox Prism",
            "🎨 4TH SEAT (π EYE) → 5-BAND REDOX",
        ),
        _ => (
            "SEAT III (i¹=+i) · MEDIAL KLEIN FOLD · LOCAL GATE (Lips/Mouth)",
            "#86efac",
            "N:nestGate(Mouth) · E:eastGate(Stomach) · W:loamSpine · S:southGate",
            "🏠 LOCAL MEDIAL (CIS ⇄ KLEIN ⇄ TRANS)",
        ),
    };
    let layers = [
        ("ectoderm·365", "#5aad72", 96),
        ("head·π-eye", "#ff8c6b", 84),
        ("mesoderm·zk", "#9b7ed4", 72),
        ("silver·time", "#e2e8f0", 60),
        ("heart·lubDUB", "#e056fd", 49),
        ("endoderm·gut", "#f0883e", 38),
        ("muscle·gates", "#d45b5b", 27),
        ("berry·null·0", "#fde047", 16),
    ];
    let mut rings = String::new();
    for (idx, (lbl, col, r_base)) in layers.iter().enumerate() {
        let r = if klein { 112 - r_base } else { *r_base };
        rings.push_str(&format!(
            "<circle cx=\"148\" cy=\"112\" r=\"{r}\" fill=\"none\" stroke=\"{col}\" stroke-opacity=\"0.72\" stroke-width=\"1.5\"/>\
             <line x1=\"338\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{col}\" stroke-width=\"2.6\" stroke-opacity=\"0.82\"/>\
             <text x=\"332\" y=\"{}\" text-anchor=\"end\" fill=\"{col}\" font-size=\"8.6\" font-family=\"monospace\">{lbl}</text>",
            38 + idx * 20, 344 + (alive * 8) - idx * 5, 38 + idx * 20, 41 + idx * 20
        ));
    }
    let ray = match mode {
        "out" => "<path d=\"M22,28 L134,104 M274,28 L162,104\" stroke=\"#fb923c\" stroke-width=\"2.2\" stroke-dasharray=\"5 3\"/>",
        "in" => "<path d=\"M148,112 L28,32 M148,112 L268,32 M148,112 L148,16\" stroke=\"#2dd4bf\" stroke-width=\"2.2\"/>",
        "eye" => "<ellipse cx=\"148\" cy=\"112\" rx=\"78\" ry=\"42\" fill=\"none\" stroke=\"#c084fc\" stroke-width=\"2\"/>",
        _ => "<line x1=\"24\" y1=\"112\" x2=\"272\" y2=\"112\" stroke=\"#86efac\" stroke-width=\"2\" stroke-dasharray=\"4 3\"/>",
    };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 540 220\" style=\"width:100%;height:auto;background:#070b12;border-radius:8px;border:1px solid {accent}66\">\
         <text x=\"10\" y=\"17\" fill=\"{accent}\" font-size=\"9.8\" font-family=\"monospace\" font-weight=\"bold\">🌸 {title}</text>\
         <text x=\"530\" y=\"17\" text-anchor=\"end\" fill=\"#fde68a\" font-size=\"9\" font-family=\"monospace\">{alive}/15 bins · {paintings} art</text>\
         <text x=\"148\" y=\"29\" text-anchor=\"middle\" fill=\"#86efac\" font-size=\"7.5\" font-family=\"monospace\">N:nestGate(mouth)</text>\
         <text x=\"148\" y=\"200\" text-anchor=\"middle\" fill=\"#93c5fd\" font-size=\"7.5\" font-family=\"monospace\">S:southGate(out)</text>\
         <text x=\"36\" y=\"115\" text-anchor=\"middle\" fill=\"#cbd5e1\" font-size=\"7.5\" font-family=\"monospace\">W:mem</text>\
         <text x=\"262\" y=\"115\" text-anchor=\"middle\" fill=\"#fb923c\" font-size=\"7.5\" font-family=\"monospace\">E:gut</text>\
         {rings}{ray}\
         <circle cx=\"148\" cy=\"112\" r=\"11\" fill=\"#090d16\" stroke=\"#fde047\" stroke-width=\"2\"/>\
         <text x=\"148\" y=\"115\" text-anchor=\"middle\" fill=\"#fde047\" font-size=\"8.5\" font-family=\"monospace\">π🔑</text>\
         <text x=\"338\" y=\"29\" fill=\"#cbd5e1\" font-size=\"8.5\" font-family=\"monospace\" font-weight=\"bold\">{seat_eq} ({caps}c)</text>\
         <text x=\"10\" y=\"212\" fill=\"#94a3b8\" font-size=\"8.4\" font-family=\"monospace\">{sub}</text>\
         </svg>"
    )
}
