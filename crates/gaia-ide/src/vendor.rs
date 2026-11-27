// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The editor and terminal scripts (Monaco, xterm).
//!
//! Built with the `embed-vendor` feature they are inside the binary and one
//! file is the whole IDE. Built without it they are read from a folder on
//! disk (`GAIA_IDE_VENDOR`), which is the quicker way while developing.

use std::path::Path;

use axum::Router;
#[cfg(feature = "embed-vendor")]
use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};

/// The files inside the binary: (path with `/` between names, content),
/// sorted by path.
#[cfg(feature = "embed-vendor")]
static FILES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/vendor_files.rs"));

/// Whether the scripts are inside this binary.
pub const fn embedded() -> bool {
    cfg!(feature = "embed-vendor")
}

#[cfg(feature = "embed-vendor")]
fn find(rel: &str) -> Option<&'static [u8]> {
    FILES
        .binary_search_by(|(name, _)| (*name).cmp(rel))
        .ok()
        .and_then(|at| FILES.get(at))
        .map(|(_, content)| *content)
}

/// Whether a script is there, by its path under the vendor folder.
pub fn has(dir: &Path, rel: &str) -> bool {
    #[cfg(feature = "embed-vendor")]
    {
        let _ = dir;
        find(rel).is_some()
    }
    #[cfg(not(feature = "embed-vendor"))]
    {
        dir.join(rel).is_file()
    }
}

/// Where the scripts come from, in words for the log and the status page.
pub fn source(dir: &Path) -> String {
    if embedded() {
        "inside this binary".to_string()
    } else {
        dir.display().to_string()
    }
}

/// Add `/vendor/*` to a router.
pub fn routes<S: Clone + Send + Sync + 'static>(router: Router<S>, dir: &Path) -> Router<S> {
    #[cfg(feature = "embed-vendor")]
    {
        let _ = dir;
        router.route("/vendor/{*path}", axum::routing::get(serve))
    }
    #[cfg(not(feature = "embed-vendor"))]
    {
        router.nest_service("/vendor", tower_http::services::ServeDir::new(dir))
    }
}

#[cfg(feature = "embed-vendor")]
async fn serve(axum::extract::Path(path): axum::extract::Path<String>) -> Response {
    let Some(content) = find(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [(header::CONTENT_TYPE, HeaderValue::from_static(kind(&path)))],
        content,
    )
        .into_response()
}

/// The content type for a script, by the end of its name.
#[cfg(feature = "embed-vendor")]
fn kind(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("ttf") => "font/ttf",
        Some("svg") => "image/svg+xml",
        Some("html") => "text/html; charset=utf-8",
        Some(_) => "application/octet-stream",
        // LICENSE, VERSIONS
        None => "text/plain; charset=utf-8",
    }
}

#[cfg(all(test, feature = "embed-vendor"))]
mod tests {
    use super::*;

    #[test]
    fn the_scripts_and_their_licences_are_inside() {
        for rel in [
            "monaco/vs/loader.js",
            "monaco/vs/editor/editor.main.js",
            "xterm/xterm.js",
            "xterm/xterm.css",
            "xterm/addon-fit.js",
            "monaco/LICENSE",
            "xterm/LICENSE",
        ] {
            assert!(
                find(rel).is_some_and(|content| !content.is_empty()),
                "{rel}"
            );
        }
        assert!(find("monaco/vs/nope.js").is_none());
        assert!(find("../Cargo.toml").is_none());
        assert!(FILES.windows(2).all(|pair| pair[0].0 < pair[1].0), "sorted");
        assert_eq!(kind("xterm/xterm.css"), "text/css; charset=utf-8");
        assert_eq!(kind("monaco/LICENSE"), "text/plain; charset=utf-8");
    }
}
