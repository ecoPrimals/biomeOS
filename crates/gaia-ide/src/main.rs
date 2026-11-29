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
mod hud;
mod ollama;
mod proxy;
mod reach;
mod spore;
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
    /// HUD data/static repo on disk (fallback/override beside embedded HUD)
    pub hud_repo: PathBuf,
    /// Trinocular chiasm rooms for the built-in HUD
    pub hud_rooms: std::sync::Mutex<std::collections::HashMap<String, hud::chiasm::ChiasmRoom>>,
}

/// What `--help` prints.
const HELP: &str = "\
Gaia IDE (ecoBin + lithoSpore): the editor and full HUD in one binary.

Usage: gaia-ide                                   start IDE + HUD and open face
       gaia-ide server [--port N] [--bind IP] [--repo DIR]
                                                  run headless (UniBin server mode)
       gaia-ide doctor                            check embedded vendor, HUD, mesh & services
       gaia-ide spore | validate | verify         verify BLAKE3SUMS & record liveSpore.json
       gaia-ide version | --version               print the version
       gaia-ide --help                            print this

Settings are also read from the environment:
  GAIA_IDE_PORT        port to listen on (default 3142)
  GAIA_IDE_BIND        address to listen on (default 127.0.0.1)
  GAIA_IDE_ROOTS       folders the IDE may open, separated by ':'
  GAIA_IDE_FACE        `window` or `browser`; unset, the window when its
                       program is here, else the page in the browser
  GAIA_IDE_WINDOW      the program that draws the window (default:
                       gaia-ide-window beside this program)
  GAIA_IDE_NO_BROWSER  set to any value to open nothing at all
  GAIA_IDE_OLLAMA      the model engine's address
  GAIA_IDE_BRAIN       `engine` to ask the model engine directly; otherwise
                       chat goes through squirrel when squirrel can carry it
  GAIA_IDE_FORGE       the forge's address
  GAIA_IDE_HOSTS       more host names the page may be reached by
  GAIA_IDE_SHELL       the shell the terminal runs
  GAIA_IDE_VENDOR      folder of editor scripts, when not built in
  GAIA_IDE_HUD_REPO    folder overriding embedded HUD static/data assets
";

/// Parsed CLI command (UniBin + lithoSpore).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    /// Print text and exit 0.
    Print(String),
    /// Run the IDE + HUD server (default or `server` subcommand).
    Serve {
        headless: bool,
        port: Option<u16>,
        bind: Option<std::net::IpAddr>,
        repo: Option<PathBuf>,
    },
    /// Run `gaia-ide doctor`.
    Doctor,
    /// Run `lithoSpore` verification / provenance.
    Spore(spore::SporeMode),
}

/// Read the command line (including `argv[0]` symlink dispatch for `lithoSpore`).
fn parse_cli(argv0: Option<&str>, args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        if let Some(stem) = argv0.and_then(|s| Path::new(s).file_stem().and_then(|n| n.to_str())) {
            match stem {
                "validate" => return Ok(Command::Spore(spore::SporeMode::Validate)),
                "verify" => return Ok(Command::Spore(spore::SporeMode::Verify)),
                "spore" => return Ok(Command::Spore(spore::SporeMode::Status)),
                _ => {}
            }
        }
        return Ok(Command::Serve {
            headless: false,
            port: None,
            bind: None,
            repo: None,
        });
    }

    match (args[0].as_str(), args.len()) {
        ("--help" | "-h" | "help", 1) => Ok(Command::Print(HELP.to_string())),
        ("--version" | "-V" | "version", 1) => {
            Ok(Command::Print(format!("gaia-ide {}\n", env!("CARGO_PKG_VERSION"))))
        }
        ("doctor", 1) => Ok(Command::Doctor),
        ("validate", 1) => Ok(Command::Spore(spore::SporeMode::Validate)),
        ("verify", 1) => Ok(Command::Spore(spore::SporeMode::Verify)),
        ("spore", 1) => Ok(Command::Spore(spore::SporeMode::Status)),
        ("server", _) => {
            let mut port = None;
            let mut bind = None;
            let mut repo = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--port" if i + 1 < args.len() => {
                        port = Some(
                            args[i + 1]
                                .parse::<u16>()
                                .map_err(|_| format!("invalid --port '{}'", args[i + 1]))?,
                        );
                        i += 2;
                    }
                    "--bind" if i + 1 < args.len() => {
                        bind = Some(
                            args[i + 1]
                                .parse::<std::net::IpAddr>()
                                .map_err(|_| format!("invalid --bind '{}'", args[i + 1]))?,
                        );
                        i += 2;
                    }
                    "--repo" if i + 1 < args.len() => {
                        repo = Some(PathBuf::from(&args[i + 1]));
                        i += 2;
                    }
                    other => {
                        return Err(format!(
                            "gaia-ide server does not take '{other}'; see gaia-ide --help."
                        ));
                    }
                }
            }
            Ok(Command::Serve {
                headless: true,
                port,
                bind,
                repo,
            })
        }
        _ => Err(format!(
            "gaia-ide does not take '{}'; see gaia-ide --help.",
            args[0]
        )),
    }
}

fn main() {
    let mut raw = std::env::args();
    let argv0 = raw.next();
    let rest: Vec<String> = raw.collect();

    let cmd = match parse_cli(argv0.as_deref(), &rest) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("{why}");
            std::process::exit(2);
        }
    };

    match cmd {
        Command::Print(text) => {
            print!("{text}");
        }
        Command::Spore(mode) => {
            std::process::exit(spore::run_spore(mode));
        }
        Command::Doctor => {
            let rt = tokio::runtime::Runtime::new().unwrap_or_else(|e| {
                eprintln!("Failed to create tokio runtime: {e}");
                std::process::exit(1);
            });
            std::process::exit(rt.block_on(spore::run_doctor()));
        }
        Command::Serve {
            headless,
            port,
            bind,
            repo,
        } => {
            tracing_subscriber::fmt()
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                        "gaia_ide=info,tower_http=warn".parse().unwrap_or_default()
                    }),
                )
                .init();

            let rt = tokio::runtime::Runtime::new().unwrap_or_else(|e| {
                eprintln!("Failed to create tokio runtime: {e}");
                std::process::exit(1);
            });

            rt.block_on(async_main(headless, port, bind, repo));
        }
    }
}

#[allow(clippy::too_many_lines, reason = "top-level server boot sequence")]
async fn async_main(
    headless: bool,
    port_override: Option<u16>,
    bind_override: Option<std::net::IpAddr>,
    repo_override: Option<PathBuf>,
) {
    info!("🌿 Gaia IDE — Sovereign Agentic Editor + Embedded HUD (ecoBin)");
    info!("   AGPL-3.0 · No fees · No cloud · Forever free");

    let mut config = Config::from_env();
    if let Some(p) = port_override {
        config.port = p;
    }
    if let Some(b) = bind_override {
        config.bind = b;
    }
    if headless {
        config.face = config::Face::Nothing;
    }
    let hud_repo = repo_override.unwrap_or_else(hud::discover_repo);
    info!(
        "HUD: embedded={} ({} assets) · repo={}",
        hud::embedded(),
        hud::embedded_count(),
        hud_repo.display()
    );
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
            open_face(&config.face, &url, addr.port(), WINDOW_SETTLE).await;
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
    let face = config.face.clone();
    let vendor_dir = config.vendor_dir.clone();

    let state = Arc::new(AppState {
        config,
        services,
        token,
        allowed_hosts,
        models: tokio::sync::Mutex::new(None),
        hud_repo,
        hud_rooms: std::sync::Mutex::new(std::collections::HashMap::new()),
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

    if face != config::Face::Nothing {
        let port = addr.port();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            open_face(&face, &url, port, WINDOW_SETTLE).await;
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
        .route("/api/cross", post(brain::cross))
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
    // Built-in HUD pages, static assets, and pure-Rust HUD APIs
    let routes = hud::routes(routes);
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
         frame-src 'self'; connect-src 'self' {}; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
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

/// How long a window is watched after it is started. One that cannot open
/// (no display, a program too old to know `ide`) ends well within this.
const WINDOW_SETTLE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Open what the user is to see. A window that cannot be opened is said in
/// the log, and the page is opened in its place.
async fn open_face(face: &config::Face, url: &str, port: u16, settle: std::time::Duration) {
    match face {
        config::Face::Nothing => {}
        config::Face::Browser => open_browser(url),
        config::Face::Window(program) => {
            let log = config::runtime_dir().join("gaia-ide-window.log");
            match open_window(program, port, settle, Some(&log)).await {
                Ok(()) => info!("   Window: {}", program.display()),
                Err(why) => {
                    warn!(
                        "the window could not be opened ({why}; what it said is in {}); \
                         opening the page instead",
                        log.display()
                    );
                    open_browser(url);
                }
            }
        }
    }
}

/// Start the program that draws the IDE's window, pointed at this server.
/// What it writes is added to `log` (beside the token file, when run for
/// real), which is started afresh once it has grown past a megabyte.
async fn open_window(
    program: &std::path::Path,
    port: u16,
    settle: std::time::Duration,
    log: Option<&std::path::Path>,
) -> Result<(), String> {
    use std::process::Stdio;

    // Added to, never overwritten: a window opened earlier may still be
    // writing to the same file.
    let log = log.and_then(|path| {
        let grown = std::fs::metadata(path).is_ok_and(|meta| meta.len() > 1 << 20);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()?;
        if grown {
            let _ = file.set_len(0);
        }
        Some(file)
    });
    let out = |log: &Option<std::fs::File>| {
        log.as_ref()
            .and_then(|file| file.try_clone().ok())
            .map_or_else(Stdio::null, Stdio::from)
    };
    let mut window = std::process::Command::new(program)
        .args(["ide", "--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(out(&log))
        .stderr(out(&log))
        .spawn()
        .map_err(|e| format!("{}: {e}", program.display()))?;

    tokio::time::sleep(settle).await;
    match window.try_wait() {
        Ok(Some(status)) if !status.success() => {
            Err(format!("{} ended at once ({status})", program.display()))
        }
        Ok(Some(_)) => Ok(()),
        _ => {
            // Still open. Wait for it to be closed, so it leaves nothing
            // behind while this server runs on.
            std::thread::spawn(move || {
                let _ = window.wait();
            });
            Ok(())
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
    use std::time::Duration;

    use super::{Command, open_window, parse_cli};

    /// A folder of this test's own; gone when the test is done with it.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "gaia-ide-face-{tag}-{}-{:x}",
                std::process::id(),
                rand::random::<u32>()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A stand-in for the window program: a shell script in a folder of its own.
    #[cfg(unix)]
    fn program(script: &str) -> (Scratch, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let folder = Scratch::new("window");
        let path = folder.0.join("gaia-ide-window");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        (folder, path)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_window_is_started_with_this_servers_port_and_its_words_are_kept() {
        let (folder, path) = program("echo \"asked: $*\"; echo trouble >&2; sleep 0.6");
        let log = folder.0.join("window.log");
        let opened = open_window(&path, 3999, Duration::from_millis(300), Some(&log)).await;
        assert_eq!(
            opened,
            Ok(()),
            "a window still open after the wait counts as opened"
        );
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "asked: ide --port 3999\ntrouble\n"
        );

        // A second window adds to what the first one wrote.
        let (_other, quick) = program("echo second");
        let opened = open_window(&quick, 4000, Duration::from_millis(300), Some(&log)).await;
        assert_eq!(opened, Ok(()));
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "asked: ide --port 3999\ntrouble\nsecond\n"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_window_that_ends_at_once_with_an_error_is_not_counted_as_opened() {
        // What an older petalTongue does with a subcommand it does not know.
        let (_folder, path) = program("exit 2");
        let opened = open_window(&path, 3999, Duration::from_millis(300), None).await;
        let why = opened.unwrap_err();
        assert!(why.contains("ended at once"), "{why}");
        assert!(why.contains("exit status: 2"), "{why}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_window_closed_quickly_by_the_user_is_not_a_failure() {
        let (_folder, path) = program("exit 0");
        let opened = open_window(&path, 3999, Duration::from_millis(300), None).await;
        assert_eq!(opened, Ok(()));
    }

    #[tokio::test]
    async fn a_window_program_that_is_not_there_says_so() {
        let missing = std::path::Path::new("/nonexistent/gaia-ide-window");
        let opened = open_window(missing, 3999, Duration::from_millis(10), None).await;
        assert!(
            opened
                .unwrap_err()
                .starts_with("/nonexistent/gaia-ide-window: ")
        );
    }

    fn given(words: &[&str]) -> Result<Command, String> {
        let owned: Vec<String> = words.iter().map(ToString::to_string).collect();
        parse_cli(Some("gaia-ide"), &owned)
    }

    #[test]
    fn cli_handles_unibin_and_lithospore_modes() {
        assert_eq!(
            given(&[]),
            Ok(Command::Serve {
                headless: false,
                port: None,
                bind: None,
                repo: None,
            })
        );
        for help in ["--help", "-h", "help"] {
            let Command::Print(text) = given(&[help]).unwrap() else {
                panic!("expected help text");
            };
            assert!(text.contains("GAIA_IDE_PORT"), "{text}");
        }
        let Command::Print(ver) = given(&["--version"]).unwrap() else {
            panic!("expected version");
        };
        assert!(ver.starts_with("gaia-ide "));
        assert_eq!(given(&["doctor"]), Ok(Command::Doctor));
        assert_eq!(
            given(&["validate"]),
            Ok(Command::Spore(crate::spore::SporeMode::Validate))
        );
        assert_eq!(
            given(&["server", "--port", "3149"]),
            Ok(Command::Serve {
                headless: true,
                port: Some(3149),
                bind: None,
                repo: None,
            })
        );
        // argv[0] symlink dispatch (lithoSpore standard)
        assert_eq!(
            parse_cli(Some("/media/usb/validate"), &[]),
            Ok(Command::Spore(crate::spore::SporeMode::Validate))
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
