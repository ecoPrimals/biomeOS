// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The door check. An editor that can write files and open a shell must know
//! who is asking, so every request passes three tests:
//!
//! 1. **Name** — the `Host` header must be one of this server's own names.
//!    A web page that points its own domain at 127.0.0.1 fails here.
//! 2. **Origin** — a browser request must come from the IDE page itself.
//! 3. **Token** — everything except the page and a few public reads needs the
//!    session token. The page receives it only when opened on this device;
//!    it is also written, owner-only, to the runtime directory.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tracing::warn;

use crate::AppState;

/// Header carrying the session token.
pub const TOKEN_HEADER: &str = "x-gaia-token";

/// Whether the caller is on this device. Set on every request that passes.
#[derive(Debug, Clone, Copy)]
pub struct Caller {
    /// True when the connection came over loopback.
    pub local: bool,
}

/// Make a fresh session token: 32 random bytes as hex.
pub fn new_token() -> String {
    use std::fmt::Write as _;

    let bytes: [u8; 32] = rand::random();
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Check every request before it reaches a handler.
pub async fn guard(
    State(state): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
    next: Next,
) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    if !state
        .allowed_hosts
        .iter()
        .any(|h| h.eq_ignore_ascii_case(&host))
    {
        warn!("refused {peer}: host name {host:?} is not this server");
        return refuse(
            StatusCode::MISDIRECTED_REQUEST,
            "this server does not answer to that name",
        );
    }

    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        let same = origin
            .strip_prefix("http://")
            .is_some_and(|o| o.eq_ignore_ascii_case(&host));
        if !same {
            warn!("refused {peer}: request from another site ({origin})");
            return refuse(
                StatusCode::FORBIDDEN,
                "requests from other sites are refused",
            );
        }
    }

    let path = req.uri().path();
    if !is_public(path) && !presented(&req).is_some_and(|t| same(&t, &state.token)) {
        return refuse(StatusCode::UNAUTHORIZED, "session token missing or wrong");
    }

    req.extensions_mut().insert(Caller {
        local: peer.ip().is_loopback(),
    });
    next.run(req).await
}

/// Paths anyone who reaches the door may read.
fn is_public(path: &str) -> bool {
    matches!(
        path,
        "/" | "/favicon.ico"
            | "/api/status"
            | "/gaia/identity"
            | "/gaia/models"
            | "/gaia/feed.rss"
            // Embedded HUD & NestGate pages + pure-Rust HUD APIs (still Host & Origin checked)
            | "/hud"
            | "/senses"
            | "/senses.html"
            | "/nestgate"
            | "/nestgate/"
            | "/nestgate.html"
            | "/chipmunk"
            | "/chipmunk/"
            | "/chipmunk.html"
            | "/gonzales"
            | "/gonzales.html"
            | "/research"
            | "/resume"
            | "/resume.html"
            | "/resume-short"
            | "/primals"
            | "/outer-face"
            | "/neural"
            | "/signal"
            | "/atlas"
            | "/tube"
            | "/polaris"
            | "/chiasm"
            | "/api/chiasm"
            | "/api/anderson"
            | "/anderson.json"
            | "/api/nestgate/corona"
            | "/api/corona"
            | "/api/signal"
            | "/signal.json"
            | "/api/geodesic"
            | "/geodesic.json"
            | "/api/renvois"
            | "/renvois.json"
            | "/api/senses"
            | "/senses.json"
            | "/api/skunky/ingest"
            | "/api/vine/gossip"
            | "/api/gossip"
            | "/api/membrane/svg"
            | "/api/atlas/svg"
            | "/api/vantage"
            | "/vantage"
            | "/api/paintings"
            | "/paintings.json"
            | "/api/neural/status"
            | "/api/neural/rpc"
            | "/api/petaltongue/svg"
            | "/geo-beacons"
            | "/api/geo-beacons"
            | "/amoeba"
            | "/api/gate-mesh"
    ) || path.starts_with("/vendor/")
        || path.starts_with("/static/")
        || path.starts_with("/paintings/")
}

/// The token a request carries, from the header, a bearer line, or the query.
fn presented(req: &Request) -> Option<String> {
    let headers = req.headers();
    if let Some(t) = headers.get(TOKEN_HEADER).and_then(|v| v.to_str().ok()) {
        return Some(t.trim().to_string());
    }
    if let Some(t) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some(t.trim().to_string());
    }
    // WebSockets opened by a browser cannot set headers, so the query counts too.
    req.uri().query().and_then(|q| {
        q.split('&')
            .find_map(|pair| pair.strip_prefix("token="))
            .map(str::to_string)
    })
}

/// Compare two strings without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes()
        .zip(b.bytes())
        .fold(0u8, |acc, (x, y)| acc | (x ^ y))
        == 0
}

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(serde_json::json!({ "error": why }))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_and_differ() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn compare_is_exact() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "a"));
    }

    #[test]
    fn only_the_page_and_public_reads_are_open() {
        for open in [
            "/",
            "/api/status",
            "/vendor/monaco/vs/loader.js",
            "/gaia/identity",
        ] {
            assert!(is_public(open), "{open}");
        }
        for closed in [
            "/api/boot",
            "/api/fs/read",
            "/api/fs/write",
            "/api/terminal",
            "/api/ollama/chat",
            "/gaia/cortex",
            "/v1/chat/completions",
            "/vendor",
            "/api/status/x",
        ] {
            assert!(!is_public(closed), "{closed}");
        }
    }

    #[test]
    fn token_is_read_from_header_bearer_or_query() {
        let build = |uri: &str, name: Option<&str>, value: &str| {
            let mut b = axum::http::Request::builder().uri(uri);
            if let Some(n) = name {
                b = b.header(n, value);
            }
            b.body(axum::body::Body::empty()).unwrap()
        };
        assert_eq!(
            presented(&build("/x", Some(TOKEN_HEADER), "t1")).as_deref(),
            Some("t1")
        );
        assert_eq!(
            presented(&build("/x", Some("authorization"), "Bearer t2")).as_deref(),
            Some("t2")
        );
        assert_eq!(
            presented(&build("/x?cwd=/a&token=t3", None, "")).as_deref(),
            Some("t3")
        );
        assert_eq!(presented(&build("/x?cwd=/a", None, "")), None);
    }
}
