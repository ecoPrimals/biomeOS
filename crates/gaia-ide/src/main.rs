// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! # Gaia IDE — Sovereign Agentic Editor
//!
//! One local server that is the whole editor: it serves the page, reads and
//! writes the workspace, runs real shells, and carries chat to the local
//! model engine. Nothing is loaded from the internet at run time.
//!
//! ## Architecture
//!
//! ```text
//! ┌──────────────────────────────────────────────────────────┐
//! │                     Gaia IDE Server                      │
//! │                127.0.0.1:3142 (this device)              │
//! ├──────────────────────────────────────────────────────────┤
//! │  GET /              → the editor page (built in)         │
//! │  GET /vendor/*      → Monaco + xterm: inside the binary  │
//! │                       (embed-vendor) or from disk        │
//! │  /api/fs/*          → read / write / list / find,        │
//! │                       rename, delete (to the trash)      │
//! │  /api/git/*         → status, committed text, stage,     │
//! │                       unstage, commit                    │
//! │  /api/terminal      → WebSocket to a shell on a pty      │
//! │  /api/agent         → WebSocket: Gaia using her tools    │
//! │  /api/models        → the models, tools or not           │
//! │  /api/chat          → plain chat, through squirrel       │
//! │  /api/reach         → are primals / Cursor's agent here  │
//! │  /api/ollama/*      → proxy to the local model engine    │
//! │  /api/forge/*       → proxy to Forgejo                   │
//! │  /api/status        → what was found at start            │
//! │  /api/boot          → the same facts the page starts     │
//! │                       with, for a face that is not a page│
//! │  /gaia/*            → Gaia's own API                     │
//! │  /v1/*              → OpenAI-shaped shim for other tools │
//! └──────────────────────────────────────────────────────────┘
//! ```
//!
//! See `guard` for who may call what, and `config` for the settings.
//!
//! ## Usage
//!
//! ```bash
//! crates/gaia-ide/scripts/fetch-vendor.sh   # once: Monaco + xterm
//! cargo run -p gaia-ide                     # opens http://localhost:3142
//! ```

#![forbid(unsafe_code)]
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        reason = "tests use unwrap/expect for concise assertions"
    )
)]

mod agent;
mod brain;
mod config;
mod discovery;
mod filesystem;
mod gaia_api;
mod git;
mod guard;
mod ollama;
mod proxy;
mod reach;
mod squirrel;
mod terminal;
mod tools;
mod vendor;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::IntoResponse,
    routing::{get, post},
};
use tower_http::trace::TraceLayer;
use tracing::{info, warn};

use crate::config::Config;
use crate::discovery::ServiceRegistry;

/// The editor page, built into the binary so it runs from anywhere.
const PAGE: &str = include_str!("../web/index.html");

/// Largest file the editor may save.
const MAX_WRITE: usize = 32 * 1024 * 1024;

/// Server state shared across handlers
pub struct AppState {
    /// Settings read at start
    pub config: Config,
    /// Services found at start
    pub services: ServiceRegistry,
    /// This run's session token (see `guard`)
    pub token: String,
    /// `Host` header values this server answers to
    pub allowed_hosts: Vec<String>,
    /// The model list and when it was read (see `brain::models`)
    pub models: tokio::sync::Mutex<Option<(std::time::Instant, serde_json::Value)>>,
}

/// What `--help` prints.
const HELP: &str = "\
Gaia IDE: the editor, served by this one program to this device's browser.

Usage: gaia-ide            start it and open the page (or, when it is
                           already running, open the page of that one)
       gaia-ide --help     print this
       gaia-ide --version  print the version

It takes no other arguments. Settings are read from the environment:
  GAIA_IDE_PORT        port to listen on (default 3142)
  GAIA_IDE_BIND        address to listen on (default 127.0.0.1)
  GAIA_IDE_ROOTS       folders the IDE may open, separated by ':'
  GAIA_IDE_NO_BROWSER  set to any value to not open the browser
  GAIA_IDE_OLLAMA      the model engine's address
  GAIA_IDE_BRAIN       `engine` to ask the model engine directly; otherwise
                       chat goes through squirrel when squirrel can carry it
  GAIA_IDE_FORGE       the forge's address
  GAIA_IDE_HOSTS       more host names the page may be reached by
  GAIA_IDE_SHELL       the shell the terminal runs
  GAIA_IDE_VENDOR      folder of editor scripts, when not built in
";

/// Read the command line. `Ok(Some(text))`: print the text and end.
/// `Ok(None)`: start. `Err`: say what is wrong and end.
///
/// Anything unknown is refused, so that a mistyped word never starts the
/// server or opens a browser window.
fn arguments(mut given: impl Iterator<Item = String>) -> Result<Option<String>, String> {
    match (given.next().as_deref(), given.next()) {
        (None, _) => Ok(None),
        (Some("--help" | "-h" | "help"), None) => Ok(Some(HELP.to_string())),
        (Some("--version" | "-V"), None) => {
            Ok(Some(format!("gaia-ide {}\n", env!("CARGO_PKG_VERSION"))))
        }
        (Some(word), _) => Err(format!(
            "gaia-ide does not take '{word}'. It is set through the environment; see gaia-ide --help."
        )),
    }
}

fn main() {
    match arguments(std::env::args().skip(1)) {
        Ok(None) => {}
        Ok(Some(text)) => {
            print!("{text}");
            return;
        }
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "gaia_ide=info,tower_http=warn".parse().unwrap_or_default()),
        )
        .init();

    let rt = tokio::runtime::Runtime::new().unwrap_or_else(|e| {
        eprintln!("Failed to create tokio runtime: {e}");
        std::process::exit(1);
    });

    rt.block_on(async_main());
}

async fn async_main() {
    info!("🌿 Gaia IDE — Sovereign Agentic Editor");
    info!("   AGPL-3.0 · No fees · No cloud · Forever free");

    let config = Config::from_env();
    for root in &config.roots {
        info!("workspace root: {}", root.display());
    }
    if vendor::has(&config.vendor_dir, "monaco/vs/loader.js") {
        info!("editor scripts: {}", vendor::source(&config.vendor_dir));
    } else {
        warn!(
            "editor scripts not found in {} — run crates/gaia-ide/scripts/fetch-vendor.sh",
            config.vendor_dir.display()
        );
    }

    let addr = SocketAddr::new(config.bind, config.port);
    let url = format!("http://localhost:{}", addr.port());

    // Take the port before anything else, so a second launch never disturbs
    // the token file of the one already running.
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e)
            if e.kind() == std::io::ErrorKind::AddrInUse
                && discovery::ide_running(addr.port()).await =>
        {
            // Started twice, like any desktop app: show the one already open.
            info!("Gaia IDE is already running at {url}");
            if config.open_browser {
                open_browser(&url);
            }
            return;
        }
        Err(e) => {
            eprintln!("Failed to bind to {addr}: {e}");
            eprintln!("Set GAIA_IDE_PORT to use another port.");
            std::process::exit(1);
        }
    };

    let services = discovery::discover_services(&config).await;
    let token = guard::new_token();
    let token_file = write_token_file(&token, addr.port());
    let allowed_hosts = config.allowed_hosts();
    let open_browser_after = config.open_browser;
    let vendor_dir = config.vendor_dir.clone();

    let state = Arc::new(AppState {
        config,
        services,
        token,
        allowed_hosts,
        models: tokio::sync::Mutex::new(None),
    });

    let app = router(state, &vendor_dir);

    info!("🚀 Listening on http://{addr}");
    info!("   Open: {url}");
    if addr.ip().is_loopback() {
        info!("   This device only. The page carries its own session token.");
    } else {
        warn!("   Listening beyond this device. Callers from elsewhere must supply the token.");
    }
    if let Some(path) = &token_file {
        info!(
            "   Session token (for scripts and other tools): {}",
            path.display()
        );
    }

    if open_browser_after {
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            open_browser(&url);
        });
    }

    // On a stop signal, finish requests in flight; open terminals would hold
    // the server up forever, so they get two seconds and are then closed.
    let (stopping, stopped) = tokio::sync::oneshot::channel::<()>();
    let serve = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        let _ = stopping.send(());
    });
    tokio::select! {
        served = serve => {
            if let Err(e) = served {
                eprintln!("Server error: {e}");
            }
        }
        () = async {
            let _ = stopped.await;
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        } => info!("closing open terminals"),
    }

    if let Some(path) = token_file {
        let _ = std::fs::remove_file(path);
    }
    info!("🌿 Gaia IDE shut down. lub-DUB 💚");
}

/// Every route, behind the door check.
fn router(state: Arc<AppState>, vendor_dir: &Path) -> Router {
    let routes = Router::new()
        .route("/", get(page_handler))
        .route("/api/status", get(status_handler))
        .route("/api/boot", get(boot_handler))
        // The workspace
        .route("/api/fs/read", get(filesystem::read_file))
        .route(
            "/api/fs/write",
            post(filesystem::write_file).layer(DefaultBodyLimit::max(MAX_WRITE)),
        )
        .route("/api/fs/list", get(filesystem::list_dir))
        .route("/api/fs/find", get(filesystem::find_files))
        .route("/api/fs/rename", post(filesystem::rename))
        .route("/api/fs/delete", post(filesystem::delete))
        // What git says about it
        .route("/api/git/status", get(git::status))
        .route("/api/git/committed", get(git::committed))
        .route("/api/git/stage", post(git::stage))
        .route("/api/git/unstage", post(git::unstage))
        .route("/api/git/commit", post(git::commit))
        .route("/api/terminal", get(terminal::terminal))
        // Gaia with tools, and which models can use them
        .route("/api/agent", get(agent::agent))
        .route("/api/models", get(brain::models))
        .route("/api/chat", post(brain::plain_chat))
        .route("/api/reach", get(reach::available))
        // Services carried through this origin
        .route("/api/forge/{*path}", get(proxy::forge_proxy).post(proxy::forge_proxy))
        .route("/api/ollama/{*path}", get(proxy::ollama_proxy).post(proxy::ollama_proxy))
        .route("/spine/rss/{*path}", get(proxy::spine_rss_proxy))
        // Gaia's own API, and the shim for tools that only speak OpenAI
        .route("/gaia/cortex", post(gaia_api::cortex))
        .route("/gaia/models", get(gaia_api::models))
        .route("/gaia/identity", get(gaia_api::identity))
        .route("/gaia/feed.rss", get(gaia_api::rss))
        .route("/v1/{*path}", get(proxy::openai_compat_proxy).post(proxy::openai_compat_proxy));
    // Monaco and xterm, from inside the binary or from disk. No CDN.
    vendor::routes(routes, vendor_dir)
        .layer(middleware::from_fn_with_state(state.clone(), guard::guard))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Serve the editor page. A caller on this device gets the session token
/// with it; a caller from elsewhere gets the page and must bring the token.
async fn page_handler(
    State(state): State<Arc<AppState>>,
    Extension(caller): Extension<guard::Caller>,
) -> impl IntoResponse {
    let page = match &state.config.web_dir {
        Some(dir) => tokio::fs::read_to_string(dir.join("index.html"))
            .await
            .unwrap_or_else(|e| {
                warn!("GAIA_IDE_WEB has no readable index.html ({e}); using the built-in page");
                PAGE.to_string()
            }),
        None => PAGE.to_string(),
    };

    let vendor = &state.config.vendor_dir;
    let boot = serde_json::json!({
        "token": caller.local.then_some(&state.token),
        "version": env!("CARGO_PKG_VERSION"),
        "home": config::home(),
        "roots": state.config.roots,
        "ollama": state.services.ollama_url,
        "forge": state.services.forge_url,
        "primals": state.services.primals,
        "vendor": {
            "monaco": vendor::has(vendor, "monaco/vs/loader.js"),
            "xterm": vendor::has(vendor, "xterm/xterm.js"),
            "dir": vendor::source(vendor),
        },
    })
    .to_string()
    // Keep a path containing "</script>" from ending the script block.
    .replace("</", "<\\/");

    let page = page.replacen(
        "<!--GAIA_BOOT-->",
        &format!("<script>window.GAIA = {boot};</script>"),
        1,
    );

    (
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/html; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::HeaderName::from_static("x-content-type-options"),
                HeaderValue::from_static("nosniff"),
            ),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                content_policy(&state.allowed_hosts),
            ),
        ],
        page,
    )
}

/// What the page may load and talk to: this server and nothing else. The
/// browser enforces it, so even a script that went wrong cannot call out.
fn content_policy(hosts: &[String]) -> HeaderValue {
    let sockets: Vec<String> = hosts.iter().map(|h| format!("ws://{h}")).collect();
    let policy = format!(
        "default-src 'self'; script-src 'self' 'unsafe-inline' blob:; worker-src 'self' blob:; \
         style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; \
         connect-src 'self' {}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        sockets.join(" ")
    );
    HeaderValue::from_str(&policy)
        .unwrap_or_else(|_| HeaderValue::from_static("default-src 'self'"))
}

/// `/api/boot` — what a face of the IDE needs to start: the folders it may
/// open and what was found on this device. The page gets the same inside
/// its HTML; a face that is not a page (a native window) asks here, with
/// the session token.
async fn boot_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "home": config::home(),
        "roots": state.config.roots,
        "ollama": state.services.ollama_url,
        "forge": state.services.forge_url,
        "primals": state.services.primals,
        "terminal": cfg!(unix),
    }))
}

/// Status endpoint — what was found at start
async fn status_handler(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(serde_json::json!({
        "gaia_ide": true,
        "version": env!("CARGO_PKG_VERSION"),
        "license": "AGPL-3.0-or-later",
        "forge": state.services.forge_url,
        "ollama": state.services.ollama_url,
        "primals_detected": state.services.primals,
        "terminal": cfg!(unix),
        "ts": chrono::Utc::now().to_rfc3339(),
    }))
}

/// Write the session token where only this user can read it, for scripts
/// and other tools on this device. Returns the path when written.
fn write_token_file(token: &str, port: u16) -> Option<PathBuf> {
    use std::io::Write;

    // A second IDE on another port keeps its own file and leaves this one alone.
    let name = if port == config::DEFAULT_PORT {
        "gaia-ide.token".to_string()
    } else {
        format!("gaia-ide-{port}.token")
    };
    let path = config::runtime_dir().join(name);
    let _ = std::fs::remove_file(&path);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options
        .open(&path)
        .and_then(|mut f| f.write_all(token.as_bytes()))
    {
        Ok(()) => Some(path),
        Err(e) => {
            warn!("could not write the token file {}: {e}", path.display());
            None
        }
    }
}

/// Open the default browser
fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// Graceful shutdown on Ctrl+C or a terminate signal
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    info!("Shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::arguments;

    fn given(words: &[&str]) -> Result<Option<String>, String> {
        arguments(words.iter().map(ToString::to_string))
    }

    #[test]
    fn only_no_arguments_starts_the_ide() {
        assert_eq!(given(&[]), Ok(None));
        for help in ["--help", "-h", "help"] {
            let text = given(&[help]).unwrap().unwrap();
            assert!(text.contains("GAIA_IDE_PORT"), "{text}");
        }
        assert!(
            given(&["--version"])
                .unwrap()
                .unwrap()
                .starts_with("gaia-ide ")
        );
        // A mistyped or unknown word must not start anything.
        for words in [
            &["--hlep"][..],
            &["--port", "3143"],
            &["--help", "more"],
            &["/some/folder"],
        ] {
            let why = given(words).unwrap_err();
            assert!(why.contains("see gaia-ide --help"), "{why}");
        }
    }
}
