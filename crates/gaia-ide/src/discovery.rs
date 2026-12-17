// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Find the services the IDE leans on.
//!
//! Nothing is guessed from a list of LAN addresses: a gate's address changes,
//! and a stale one silently points the editor at the wrong machine. The IDE
//! looks on its own device, and anything further away is named explicitly
//! with `GAIA_IDE_OLLAMA` / `GAIA_IDE_FORGE`. Primals are found by the
//! sockets they keep in the biomeOS runtime directory.

use std::time::Duration;

use tokio::net::TcpStream;
use tracing::{debug, info, warn};

use crate::config::Config;

/// What was found at start.
#[derive(Debug, Clone)]
pub struct ServiceRegistry {
    /// Forgejo git forge URL (e.g., `http://127.0.0.1:3000`)
    pub forge_url: Option<String>,
    /// Ollama API URL (e.g., `http://127.0.0.1:11436`)
    pub ollama_url: Option<String>,
    /// biomeOS sockets live on this device: primals and the capabilities
    /// they serve (`crypto`, `storage`, ...)
    pub primals: Vec<String>,
}

/// Local Ollama ports, in the order tried. 11436 is the plain local engine on
/// eastGate; 11434 is the stock Ollama port everywhere else.
const OLLAMA_PORTS: &[u16] = &[11436, 11434];
/// Local Forgejo port.
const FORGE_PORTS: &[u16] = &[3000];
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// Look for Forgejo, Ollama and the primals.
pub async fn discover_services(cfg: &Config) -> ServiceRegistry {
    let (forge_url, ollama_url) = tokio::join!(
        find(
            "Forgejo",
            cfg.forge.as_deref(),
            FORGE_PORTS,
            "/api/v1/version"
        ),
        find("Ollama", cfg.ollama.as_deref(), OLLAMA_PORTS, "/api/tags"),
    );
    let primals = primal_sockets();
    info!("biomeOS sockets here: {}", primals.len());
    ServiceRegistry {
        forge_url,
        ollama_url,
        primals,
    }
}

/// Use the address given, or the first local port that answers.
async fn find(what: &str, given: Option<&str>, ports: &[u16], check: &str) -> Option<String> {
    if let Some(url) = given {
        if probe_http(&format!("{url}{check}")).await {
            info!("{what}: {url} (given)");
        } else {
            warn!("{what}: {url} was given but is not answering yet");
        }
        return Some(url.to_string());
    }
    for port in ports {
        let url = format!("http://127.0.0.1:{port}");
        if probe_http(&format!("{url}{check}")).await {
            info!("{what}: {url}");
            return Some(url);
        }
    }
    warn!("{what}: not found on this device");
    None
}

/// Loopback doors. A `.sock` file is a Unix socket. On Windows that path is
/// only a file, so a seat counts when its TCP port accepts a connection.
const TCP_DOORS: &[(&str, u16)] = &[
    ("beardog", 7710),
    ("songbird", 7780),
    ("toadstool", 7792),
    ("nestgate", 8795),
    ("squirrel", 11438),
];

/// Names of the primals seated on this device.
pub(crate) fn primal_sockets() -> Vec<String> {
    let mut names = socket_files();
    for (name, port) in TCP_DOORS {
        if tcp_open(*port) {
            names.push((*name).to_string());
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Names of the sockets in the biomeOS runtime directory.
///
/// On Windows the same path is a file that can outlive the process, so it
/// is not a seat.
#[cfg(windows)]
fn socket_files() -> Vec<String> {
    Vec::new()
}

#[cfg(not(windows))]
fn socket_files() -> Vec<String> {
    let Ok(read) = std::fs::read_dir(crate::config::runtime_dir()) else {
        return Vec::new();
    };
    read.flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".sock")?;
            // `x.tarpc.sock` and `x-family.sock` are second doors to the same primal.
            (!stem.contains('.') && !stem.contains('-')).then(|| stem.to_string())
        })
        .collect()
}

fn tcp_open(port: u16) -> bool {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    // `connect_timeout` returns at once on this Windows desk, closed or not.
    std::net::TcpStream::connect(addr).is_ok()
}

/// True when a Gaia IDE is already answering on this device's port.
pub async fn ide_running(port: u16) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let Ok(Ok(mut stream)) =
        tokio::time::timeout(PROBE_TIMEOUT, TcpStream::connect(("127.0.0.1", port))).await
    else {
        return false;
    };
    let request =
        format!("GET /api/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut answer = Vec::new();
    let mut limited = stream.take(8 * 1024);
    let _ = tokio::time::timeout(PROBE_TIMEOUT, limited.read_to_end(&mut answer)).await;
    String::from_utf8_lossy(&answer).contains("\"gaia_ide\":true")
}

/// HTTP GET probe with timeout — true when the endpoint answers 200.
async fn probe_http(url: &str) -> bool {
    debug!("probing {url}");
    let Ok(uri) = url.parse::<hyper::Uri>() else {
        return false;
    };
    let host = uri.host().unwrap_or("localhost");
    let port = uri.port_u16().unwrap_or(80);
    let path = uri.path();

    let Ok(Ok(mut stream)) =
        tokio::time::timeout(PROBE_TIMEOUT, TcpStream::connect(format!("{host}:{port}"))).await
    else {
        return false;
    };

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut buf = vec![0u8; 64];
    match tokio::time::timeout(PROBE_TIMEOUT, stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => {
            let head = String::from_utf8_lossy(buf.get(..n).unwrap_or_default());
            head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
        }
        _ => false,
    }
}
