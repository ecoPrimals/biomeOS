//! static_fs.rs — Unified Static + 3-Silo Painting Asset Resolver (<100 lines).

use std::path::{Path, PathBuf};

pub fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

pub fn resolve_static(repo: &Path, path: &str) -> Option<PathBuf> {
    let clean = path.trim_start_matches('/');
    if clean.contains("..") { return None; }
    let mapped = match path {
        "/" | "/hud" | "/senses" | "/senses.html" => Some(repo.join("static/senses.html")),
        "/paintings" | "/paintings/" | "/gallery" | "/gallery/" => Some(repo.join("data/paintings/index.html")),
        "/nestgate" | "/nestgate/" | "/nestgate.html" => Some(repo.join("static/nestgate.html")),
        "/chipmunk" | "/chipmunk/" | "/chipmunk.html" => Some(repo.join("static/chipmunk.html")),
        "/gonzales" | "/gonzales.html" | "/research" | "/research-engine" => Some(repo.join("static/gonzales.html")),
        "/resume" | "/resume.html" | "/cv" => Some(repo.join("static/resume.html")),
        "/resume-short" | "/resume-short.html" => Some(repo.join("static/resume-short.html")),
        "/primals" | "/primals.html" => Some(repo.join("static/primals.html")),
        "/outer-face" | "/outer-face.html" => Some(repo.join("static/outer-face.html")),
        "/neural" | "/neural-api" | "/neural-api.html" => Some(repo.join("static/neural-api.html")),
        "/signal" | "/signal.html" => Some(repo.join("static/signal.html")),
        "/atlas" | "/atlas.html" => Some(repo.join("static/atlas.html")),
        "/tube" | "/tube.html" => Some(repo.join("static/tube.html")),
        "/polaris" => Some(repo.join("static/polaris.html")),
        _ => None,
    };
    if let Some(p) = mapped { if p.is_file() { return Some(p); } }
    if let Some(fname) = clean.strip_prefix("paintings/") {
        for cand in [repo.join("paintings").join(fname), repo.join("data/paintings").join(fname), repo.join("static/paintings").join(fname)] {
            if cand.is_file() { return Some(cand); }
        }
    }
    let sub = clean.strip_prefix("static/").unwrap_or(clean);
    for cand in [repo.join(clean), repo.join("static").join(sub), repo.join("hud/site/public").join(clean)] {
        if cand.is_file() { return Some(cand); }
    }
    None
}
