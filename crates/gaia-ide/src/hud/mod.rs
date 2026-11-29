// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Built-in HUD and web surface inside `gaia-ide`.
//!
//! All 18 pure-Rust HUD engine modules (4-Seat Torus HUD, skunkBat/skunky,
//! swarmVine gossip, Anderson-QS, NestGate sky corona, atomic signal,
//! geodesic atlas, renvois CRT, ectoderm paintings, optic chiasm) live here
//! as a first-class function of the IDE ecoBin.
//!
//! With the `embed-hud` feature, every HUD HTML/CSS/JS asset is compiled into
//! the single binary so a USB `lithoSpore` runs 100% standalone on any machine.

#![allow(
    clippy::all,
    clippy::pedantic,
    clippy::nursery,
    reason = "absorbed upstream gaia-hud-rs <100L redox modules; unsafe/unwrap/expect remain denied"
)]

pub mod anderson_3d_svg;
pub mod anderson_qs;
pub mod atomic_signal;
pub mod chiasm;
pub mod ectoderm;
pub mod g65_rpc;
pub mod geodesic_atlas;
pub mod json_min;
pub mod neural_rpc;
pub mod petal_svg;
pub mod renvois_archive;
pub mod routes_api;
pub mod senses_world;
pub mod skunky_ingest;
pub mod sky_corona_svg;
pub mod static_fs;
pub mod vantage;
pub mod vine_gossip;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    Router,
    extract::{Path as AxumPath, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};

use crate::AppState;

/// Embedded HUD web assets when built with `--features embed-hud`.
#[cfg(feature = "embed-hud")]
static HUD_FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/hud_files.rs"));

/// Whether HUD web pages and scripts are embedded inside this binary.
pub const fn embedded() -> bool {
    cfg!(feature = "embed-hud")
}

/// Number of HUD web assets compiled into this binary (0 if not embedded).
pub const fn embedded_count() -> usize {
    #[cfg(feature = "embed-hud")]
    {
        HUD_FILES.len()
    }
    #[cfg(not(feature = "embed-hud"))]
    {
        0
    }
}

#[cfg(feature = "embed-hud")]
fn find_embedded(rel: &str) -> Option<&'static [u8]> {
    HUD_FILES
        .binary_search_by(|(name, _)| (*name).cmp(rel))
        .ok()
        .and_then(|at| HUD_FILES.get(at))
        .map(|(_, content)| *content)
}

#[cfg(not(feature = "embed-hud"))]
fn find_embedded(_rel: &str) -> Option<&'static [u8]> {
    None
}

/// Locate the HUD data/static repo on disk, if present.
///
/// Checks `GAIA_IDE_HUD_REPO`, the spore root beside this binary, `/opt/Gaia`,
/// and finally the current directory.
pub fn discover_repo() -> PathBuf {
    if let Ok(given) = std::env::var("GAIA_IDE_HUD_REPO") {
        let p = PathBuf::from(given);
        if p.is_dir() {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(4) {
            if ancestor.join(".biomeos-spore").exists() || ancestor.join("static/senses.html").is_file() {
                return ancestor.to_path_buf();
            }
        }
    }
    let opt = PathBuf::from("/opt/Gaia");
    if opt.is_dir() {
        return opt;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Mount every HUD page, static asset, and pure-Rust API route on the IDE router.
pub fn routes(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {
    router
        // HUD & NestGate web pages
        .route("/hud", get(serve_named_page))
        .route("/senses", get(serve_named_page))
        .route("/senses.html", get(serve_named_page))
        .route("/nestgate", get(serve_named_page))
        .route("/nestgate/", get(serve_named_page))
        .route("/nestgate.html", get(serve_named_page))
        .route("/chipmunk", get(serve_named_page))
        .route("/chipmunk/", get(serve_named_page))
        .route("/chipmunk.html", get(serve_named_page))
        .route("/gonzales", get(serve_named_page))
        .route("/gonzales.html", get(serve_named_page))
        .route("/research", get(serve_named_page))
        .route("/resume", get(serve_named_page))
        .route("/resume.html", get(serve_named_page))
        .route("/resume-short", get(serve_named_page))
        .route("/primals", get(serve_named_page))
        .route("/outer-face", get(serve_named_page))
        .route("/neural", get(serve_named_page))
        .route("/signal", get(serve_named_page))
        .route("/atlas", get(serve_named_page))
        .route("/tube", get(serve_named_page))
        .route("/polaris", get(serve_named_page))
        // Static HUD scripts/css/mesh + paintings
        .route("/static/{*path}", get(serve_static_path))
        .route("/paintings/{*path}", get(serve_painting_path))
        // Pure-Rust HUD APIs (identical contract to gaia-hud-rs)
        .route("/chiasm", any(api_dispatch))
        .route("/api/chiasm", any(api_dispatch))
        .route("/api/anderson", get(api_dispatch))
        .route("/anderson.json", get(api_dispatch))
        .route("/api/nestgate/corona", get(api_dispatch))
        .route("/api/corona", get(api_dispatch))
        .route("/api/signal", get(api_dispatch))
        .route("/signal.json", get(api_dispatch))
        .route("/api/geodesic", get(api_dispatch))
        .route("/geodesic.json", get(api_dispatch))
        .route("/api/renvois", get(api_dispatch))
        .route("/renvois.json", get(api_dispatch))
        .route("/api/senses", any(api_dispatch))
        .route("/senses.json", get(api_dispatch))
        .route("/api/skunky/ingest", any(api_dispatch))
        .route("/api/vine/gossip", get(api_dispatch))
        .route("/api/gossip", get(api_dispatch))
        .route("/api/membrane/svg", get(api_dispatch))
        .route("/api/atlas/svg", get(api_dispatch))
        .route("/api/vantage", any(api_dispatch))
        .route("/vantage", any(api_dispatch))
        .route("/api/paintings", get(api_dispatch))
        .route("/paintings.json", get(api_dispatch))
        .route("/api/neural/status", get(api_dispatch))
        .route("/api/neural/rpc", any(api_dispatch))
        .route("/api/petaltongue/svg", get(api_dispatch))
        .route("/geo-beacons", get(api_dispatch))
        .route("/api/geo-beacons", get(api_dispatch))
        .route("/amoeba", get(api_dispatch))
        // Gate mesh topology (from manifest beside spore/binary or embedded snapshot)
        .route("/api/gate-mesh", get(gate_mesh_handler))
}

/// Dispatch a HUD API request onto a blocking worker so socket probes never stall tokio.
async fn api_dispatch(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    let query = req.uri().query().unwrap_or("").to_string();
    let ua = req
        .headers()
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body_bytes = axum::body::to_bytes(req.into_body(), 256 * 1024)
        .await
        .unwrap_or_default();
    let body = String::from_utf8_lossy(&body_bytes).into_owned();
    let st = Arc::clone(&state);

    let res = tokio::task::spawn_blocking(move || {
        routes_api::dispatch_api(
            &method,
            &path,
            &query,
            &body,
            &ua,
            &st.hud_repo,
            &st.hud_rooms,
        )
    })
    .await
    .ok()
    .flatten();

    match res {
        Some((ct, payload)) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, HeaderValue::from_static(ct)),
                (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            ],
            payload,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Serve a top-level HUD page (`/senses`, `/nestgate`, `/atlas`, ...).
async fn serve_named_page(State(state): State<Arc<AppState>>, req: Request) -> Response {
    let path = req.uri().path();
    let embedded_name = match path {
        "/hud" | "/senses" | "/senses.html" => Some("senses.html"),
        "/nestgate" | "/nestgate/" | "/nestgate.html" => Some("nestgate.html"),
        "/chipmunk" | "/chipmunk/" | "/chipmunk.html" => Some("chipmunk.html"),
        "/gonzales" | "/gonzales.html" | "/research" => Some("gonzales.html"),
        "/resume" | "/resume.html" => Some("resume.html"),
        "/resume-short" => Some("resume-short.html"),
        "/primals" => Some("primals.html"),
        "/outer-face" => Some("outer-face.html"),
        "/neural" => Some("neural-api.html"),
        "/signal" => Some("signal.html"),
        "/atlas" => Some("atlas.html"),
        "/tube" => Some("tube.html"),
        "/polaris" => Some("polaris.html"),
        _ => None,
    };

    // Prefer an explicit on-disk override if GAIA_IDE_HUD_REPO was set, else embedded binary asset.
    if std::env::var_os("GAIA_IDE_HUD_REPO").is_some() {
        if let Some(p) = static_fs::resolve_static(&state.hud_repo, path) {
            if let Ok(bytes) = tokio::fs::read(&p).await {
                return static_response(&p, bytes);
            }
        }
    }
    if let Some(name) = embedded_name {
        if let Some(bytes) = find_embedded(name) {
            return static_response(Path::new(name), bytes.to_vec());
        }
    }
    if let Some(p) = static_fs::resolve_static(&state.hud_repo, path) {
        if let Ok(bytes) = tokio::fs::read(&p).await {
            return static_response(&p, bytes);
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

/// Serve `/static/*` from embedded HUD assets or on-disk HUD repo.
async fn serve_static_path(
    State(state): State<Arc<AppState>>,
    AxumPath(rel): AxumPath<String>,
) -> Response {
    let clean = rel.trim_start_matches('/');
    if clean.contains("..") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if std::env::var_os("GAIA_IDE_HUD_REPO").is_some() {
        let on_disk = state.hud_repo.join("static").join(clean);
        if on_disk.is_file() {
            if let Ok(bytes) = tokio::fs::read(&on_disk).await {
                return static_response(&on_disk, bytes);
            }
        }
    }
    if let Some(bytes) = find_embedded(clean) {
        return static_response(Path::new(clean), bytes.to_vec());
    }
    if let Some(p) = static_fs::resolve_static(&state.hud_repo, &format!("/static/{clean}")) {
        if let Ok(bytes) = tokio::fs::read(&p).await {
            return static_response(&p, bytes);
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

/// Serve `/paintings/*` from on-disk silos if present.
async fn serve_painting_path(
    State(state): State<Arc<AppState>>,
    AxumPath(rel): AxumPath<String>,
) -> Response {
    let clean = rel.trim_start_matches('/');
    if clean.contains("..") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if let Some(p) = static_fs::resolve_static(&state.hud_repo, &format!("/paintings/{clean}")) {
        if let Ok(bytes) = tokio::fs::read(&p).await {
            return static_response(&p, bytes);
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

fn static_response(path: &Path, bytes: Vec<u8>) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(static_fs::mime(path))),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        bytes,
    )
        .into_response()
}

/// `/api/gate-mesh` — reads `ecosystem_manifest.toml` from the spore/repo, or falls back to embedded `gate-mesh.json`.
async fn gate_mesh_handler(State(state): State<Arc<AppState>>) -> Response {
    let candidates = [
        state.hud_repo.join("ecosystem_manifest.toml"),
        PathBuf::from("ecosystem_manifest.toml"),
    ];
    for cand in candidates {
        if let Ok(raw) = tokio::fs::read_to_string(&cand).await {
            if let Some(json) = manifest_to_gate_mesh(&raw) {
                return (
                    StatusCode::OK,
                    [(
                        header::CONTENT_TYPE,
                        HeaderValue::from_static("application/json; charset=utf-8"),
                    )],
                    json,
                )
                    .into_response();
            }
        }
    }
    if let Some(bytes) = find_embedded("gate-mesh.json") {
        return (
            StatusCode::OK,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            )],
            bytes,
        )
            .into_response();
    }
    (
        StatusCode::OK,
        [(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        )],
        r#"{"enrolled_count":0,"gates":[],"links":[],"source":"empty","total_count":0}"#,
    )
        .into_response()
}

/// Parse `[gates.*]` from an `ecosystem_manifest.toml` into the petalTongue `/api/gate-mesh` JSON shape.
pub fn manifest_to_gate_mesh(raw: &str) -> Option<String> {
    let table = raw.parse::<toml::Table>().ok()?;
    let gates_tbl = table.get("gates")?.as_table()?;
    let mut gates = Vec::with_capacity(gates_tbl.len());
    let mut enrolled = 0usize;
    for (id, val) in gates_tbl {
        let Some(g) = val.as_table() else { continue };
        let enrollment = match g.get("enrollment").and_then(toml::Value::as_str).unwrap_or("offline") {
            "enrolled" => {
                enrolled += 1;
                "Enrolled"
            }
            "mesh_live" => "MeshLive",
            "sovereign" => "Sovereign",
            "public" => "Public",
            _ => "Offline",
        };
        gates.push(serde_json::json!({
            "id": id,
            "label": id,
            "zone": g.get("zone").and_then(toml::Value::as_str).unwrap_or(""),
            "lan_ip": g.get("lan_ip").and_then(toml::Value::as_str),
            "wg_ip": g.get("wg_ip").and_then(toml::Value::as_str),
            "enrollment": enrollment,
            "nucleus_count": g.get("nucleus_count").and_then(toml::Value::as_integer).unwrap_or(0),
            "role": g.get("role").and_then(toml::Value::as_str).unwrap_or(""),
            "kderm_layer": g.get("kderm_layer").and_then(toml::Value::as_str).unwrap_or(""),
            "gpu_target": g.get("gpu_target").and_then(toml::Value::as_str),
        }));
    }
    let out = serde_json::json!({
        "gates": gates,
        "links": [],
        "enrolled_count": enrolled,
        "total_count": gates.len(),
        "source": "manifest",
    });
    serde_json::to_string(&out).ok()
}
