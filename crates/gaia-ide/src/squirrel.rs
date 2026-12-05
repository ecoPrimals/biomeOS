// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! A client for squirrel, the organism's tool hub: one JSON-RPC 2.0 request
//! per connection, one line each way.
//!
//! Transport:
//! - Unix: `…/squirrel.sock` (AF_UNIX)
//! - Windows / any gate: `tcp:127.0.0.1:PORT` via `GAIA_IDE_SQUIRREL`,
//!   `SQUIRREL_TCP`, or `runtime/squirrel-ipc-port`

use std::path::{Path, PathBuf};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

use crate::ollama::Turn;

/// A model's turn that came through squirrel.
#[derive(Debug)]
pub struct Carried {
    /// What the model wrote and the tools it asked for.
    pub turn: Turn,
    /// Something squirrel did on the way that the user should know of.
    pub note: Option<String>,
}

/// Why a chat through squirrel gave no turn.
#[derive(Debug, PartialEq, Eq)]
pub enum Miss {
    /// Squirrel is not there, or is one that cannot hold a conversation, or
    /// has no engine of its own. Nothing was asked of any model, so asking
    /// another way repeats nothing.
    CannotCarry(String),
    /// Squirrel carried it and the answer is no (the engine's own words, or
    /// squirrel's refusal), or the connection broke in the middle.
    Failed(String),
}

/// How to reach squirrel on this device: a real unix socket path, or a
/// pseudo-path `tcp:HOST:PORT` for JSON-RPC over TCP (Windows + LAN).
///
/// Tower law: when `GAIA_IDE_BRAIN=engine` or `GAIA_TOWER_ATOMIC=1`, do **not**
/// auto-dial raw squirrel TCP/UDS — songBird `:7780` dissolves transport and
/// the IDE cooks through the drawbridge. Explicit `GAIA_IDE_SQUIRREL` still wins.
pub fn socket() -> Option<PathBuf> {
    if let Ok(v) = std::env::var("GAIA_IDE_SQUIRREL") {
        if let Some(p) = normalize_tcp(&v) {
            return Some(p);
        }
        let p = PathBuf::from(v);
        if p.exists() {
            return Some(p);
        }
    }
    let tower = std::env::var("GAIA_TOWER_ATOMIC").ok().as_deref() == Some("1")
        || std::env::var("GAIA_IDE_BRAIN").ok().as_deref() == Some("engine");
    if tower {
        return None;
    }
    #[cfg(unix)]
    {
        let path = crate::config::runtime_dir().join("squirrel.sock");
        if path.exists() {
            return Some(path);
        }
    }
    tcp_pseudo_path()
}

fn tcp_pseudo_path() -> Option<PathBuf> {
    for key in ["GAIA_IDE_SQUIRREL", "SQUIRREL_TCP", "SQUIRREL_RPC"] {
        if let Ok(v) = std::env::var(key) {
            if let Some(p) = normalize_tcp(&v) {
                return Some(p);
            }
        }
    }
    // runtime/squirrel-ipc-port next to Gaia root, or XDG/temp biomeos
    let candidates = [
        std::env::var_os("GAIA_ROOT").map(PathBuf::from),
        std::env::var_os("USERPROFILE")
            .map(|u| PathBuf::from(u).join("Desktop").join("Gaia")),
        Some(crate::config::runtime_dir()),
        std::env::current_dir().ok(),
    ];
    for base in candidates.into_iter().flatten() {
        let file = base.join("runtime").join("squirrel-ipc-port");
        if let Ok(raw) = std::fs::read_to_string(&file) {
            if let Some(p) = normalize_tcp(raw.trim()) {
                return Some(p);
            }
        }
        let file2 = base.join("squirrel-ipc-port");
        if let Ok(raw) = std::fs::read_to_string(&file2) {
            if let Some(p) = normalize_tcp(raw.trim()) {
                return Some(p);
            }
        }
    }
    None
}

fn normalize_tcp(raw: &str) -> Option<PathBuf> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let addr = if let Some(rest) = s.strip_prefix("tcp:") {
        rest.trim().to_string()
    } else if s.starts_with("127.") || s.starts_with('[') || s.contains(':') {
        // bare host:port
        s.to_string()
    } else {
        return None;
    };
    // quick sanity: need host:port
    if !addr.contains(':') {
        return None;
    }
    Some(PathBuf::from(format!("tcp:{addr}")))
}

fn is_tcp(path: &Path) -> bool {
    path.to_string_lossy().starts_with("tcp:")
}

fn tcp_addr(path: &Path) -> Option<String> {
    path.to_string_lossy()
        .strip_prefix("tcp:")
        .map(str::trim)
        .map(str::to_string)
}

/// Duplex stream to squirrel (TCP everywhere; Unix socket on unix).
enum Hub {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(tokio::net::UnixStream),
}

impl Hub {
    async fn connect(path: &Path) -> Result<Self, String> {
        if is_tcp(path) {
            let addr = tcp_addr(path).ok_or_else(|| "bad tcp squirrel path".to_string())?;
            let stream = TcpStream::connect(&addr)
                .await
                .map_err(|e| format!("cannot reach squirrel at {addr}: {e}"))?;
            return Ok(Self::Tcp(stream));
        }
        #[cfg(unix)]
        {
            let stream = tokio::net::UnixStream::connect(path)
                .await
                .map_err(|e| format!("cannot reach squirrel: {e}"))?;
            return Ok(Self::Unix(stream));
        }
        #[cfg(not(unix))]
        {
            Err(
                "squirrel unix socket is not available on this platform — set GAIA_IDE_SQUIRREL=tcp:127.0.0.1:PORT"
                    .to_string(),
            )
        }
    }

    fn into_split(
        self,
    ) -> (
        Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
    ) {
        match self {
            Self::Tcp(s) => {
                let (r, w) = s.into_split();
                (Box::new(r), Box::new(w))
            }
            #[cfg(unix)]
            Self::Unix(s) => {
                let (r, w) = s.into_split();
                (Box::new(r), Box::new(w))
            }
        }
    }
}

/// Call one squirrel method and return its result.
pub async fn rpc(socket: &Path, method: &str, params: Value) -> Result<Value, String> {
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(60);
    const MAX_ANSWER: u64 = 4 * 1024 * 1024;

    let exchange = async {
        let hub = Hub::connect(socket).await?;
        let (reading, mut writing) = hub.into_split();

        let request =
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        line.push(b'\n');
        writing
            .write_all(&line)
            .await
            .map_err(|e| format!("cannot send to squirrel: {e}"))?;

        let mut answer = String::new();
        BufReader::new(reading)
            .take(MAX_ANSWER)
            .read_line(&mut answer)
            .await
            .map_err(|e| format!("cannot read squirrel's answer: {e}"))?;
        if answer.trim().is_empty() {
            return Err("squirrel closed the connection without answering".to_string());
        }
        let answer: Value = serde_json::from_str(&answer)
            .map_err(|e| format!("squirrel's answer was not valid JSON: {e}"))?;
        if let Some(error) = answer.get("error").filter(|e| !e.is_null()) {
            let why = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no reason given");
            return Err(format!("squirrel refused {method}: {why}"));
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    };

    tokio::time::timeout(PATIENCE, exchange)
        .await
        .map_err(|_| {
            format!(
                "squirrel did not answer {method} within {} seconds",
                PATIENCE.as_secs()
            )
        })?
}

/// Continue a conversation through squirrel (`ai.chat` with `messages`).
pub async fn chat_stream(
    socket: &Path,
    body: &Value,
    events: &mpsc::Sender<Value>,
) -> Result<Carried, Miss> {
    const SILENCE: std::time::Duration = std::time::Duration::from_secs(660);
    const MAX_ANSWER: u64 = 32 * 1024 * 1024;

    let hub = Hub::connect(socket)
        .await
        .map_err(Miss::CannotCarry)?;
    let (reading, mut writing) = hub.into_split();

    let mut params = serde_json::json!({ "stream": true });
    for field in ["model", "messages", "tools", "options", "speaker"] {
        if let Some(value) = body.get(field) {
            params[field] = value.clone();
        }
    }
    let request =
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "ai.chat", "params": params });
    let mut line = request.to_string().into_bytes();
    line.push(b'\n');
    writing
        .write_all(&line)
        .await
        .map_err(|e| Miss::CannotCarry(format!("cannot send to squirrel: {e}")))?;

    let mut reader = BufReader::new(reading).take(MAX_ANSWER);
    let mut told = false;
    let mut line = String::new();
    loop {
        line.clear();
        let read = tokio::time::timeout(SILENCE, reader.read_line(&mut line))
            .await
            .map_err(|_| Miss::Failed("squirrel stopped answering".to_string()))?;
        match read {
            Ok(n) if n > 0 => {}
            _ if !told => {
                return Err(Miss::CannotCarry(
                    "squirrel closed the connection without answering".to_string(),
                ));
            }
            _ => {
                return Err(Miss::Failed(
                    "squirrel went away in the middle of the answer".to_string(),
                ));
            }
        }
        let Ok(said) = serde_json::from_str::<Value>(&line) else {
            continue;
        };

        if said.get("method").and_then(Value::as_str) == Some("ai.chat.delta") {
            if let Some(piece) = said["params"]["text"].as_str() {
                told = true;
                let _ = events
                    .send(serde_json::json!({ "t": "delta", "text": piece }))
                    .await;
            }
            continue;
        }
        if said.get("id").is_none() {
            continue;
        }
        if let Some(error) = said.get("error").filter(|e| !e.is_null()) {
            return Err(refusal(error));
        }
        let result = &said["result"];
        let message = &result["message"];
        return Ok(Carried {
            turn: Turn {
                content: message["content"].as_str().unwrap_or_default().to_string(),
                tool_calls: message["tool_calls"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            },
            note: result["note"].as_str().map(str::to_string),
        });
    }
}

fn refusal(error: &Value) -> Miss {
    let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
    let why = error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("no reason given");
    if code == -32601 {
        return Miss::CannotCarry("this squirrel has no ai.chat".to_string());
    }
    if code == -32602 && why.contains("Failed to deserialize") {
        return Miss::CannotCarry(
            "this squirrel is an older one that takes one prompt, not a conversation".to_string(),
        );
    }
    if why.contains("No provider here can chat") || why.contains("AI router not configured") {
        return Miss::CannotCarry("squirrel has no model engine of its own to ask".to_string());
    }
    let plain = why.strip_prefix("Operation failed: ").unwrap_or(why);
    Miss::Failed(plain.to_string())
}
