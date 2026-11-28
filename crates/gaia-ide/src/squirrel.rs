// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! A client for squirrel, the organism's tool hub: one JSON-RPC 2.0 request
//! per connection, one line each way, over squirrel's unix socket.

use std::path::{Path, PathBuf};

use serde_json::Value;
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

/// Squirrel's socket, when squirrel is running on this device.
pub fn socket() -> Option<PathBuf> {
    let path = crate::config::runtime_dir().join("squirrel.sock");
    path.exists().then_some(path)
}

/// Call one squirrel method and return its result.
#[cfg(unix)]
pub async fn rpc(socket: &Path, method: &str, params: Value) -> Result<Value, String> {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    /// Longest one call may take. Squirrel's own scan of its peers takes
    /// about thirty seconds, so this is twice that.
    const PATIENCE: Duration = Duration::from_secs(60);
    /// Largest answer accepted.
    const MAX_ANSWER: u64 = 4 * 1024 * 1024;

    let exchange = async {
        let stream = tokio::net::UnixStream::connect(socket)
            .await
            .map_err(|e| format!("cannot reach squirrel: {e}"))?;
        let (reading, mut writing) = stream.into_split();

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
///
/// `body` is the engine's own chat request (`model`, `messages`, `tools`,
/// `options`), with `speaker`: who wrote the last user message (`"human"`,
/// or `"program"` for this IDE's own words), which squirrel's dignity look
/// weighs it by. Squirrel picks the provider that has the model. Each piece of
/// text is sent on `events` as `{"t":"delta","text":...}` as it arrives.
/// Dropping the returned future hangs up, and squirrel then stops the model.
#[cfg(unix)]
pub async fn chat_stream(
    socket: &Path,
    body: &Value,
    events: &mpsc::Sender<Value>,
) -> Result<Carried, Miss> {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    /// Longest silence. Squirrel has its own, shorter patience with the
    /// engine (a cold model loading, a card being cleared and the request
    /// sent again), so this only ends a squirrel that has stopped.
    const SILENCE: Duration = Duration::from_secs(660);
    /// Largest answer accepted, pieces and all.
    const MAX_ANSWER: u64 = 32 * 1024 * 1024;

    let stream = tokio::net::UnixStream::connect(socket)
        .await
        .map_err(|e| Miss::CannotCarry(format!("squirrel is not answering: {e}")))?;
    let (reading, mut writing) = stream.into_split();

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
            // Before anything was told, squirrel going away (a restart,
            // say) has cost nothing yet.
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
            continue; // some other notification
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

/// What squirrel's refusal of a chat means for the caller.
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
    // Squirrel puts the kind of failure in front of the engine's own words.
    let plain = why.strip_prefix("Operation failed: ").unwrap_or(why);
    Miss::Failed(plain.to_string())
}

/// Squirrel speaks over a unix socket, which this platform does not have.
#[cfg(not(unix))]
pub async fn chat_stream(
    _socket: &Path,
    _body: &Value,
    _events: &mpsc::Sender<Value>,
) -> Result<Carried, Miss> {
    Err(Miss::CannotCarry(
        "squirrel is reached over a unix socket, which this platform does not have".to_string(),
    ))
}

/// Squirrel speaks over a unix socket, which this platform does not have.
#[cfg(not(unix))]
pub async fn rpc(_socket: &Path, _method: &str, _params: Value) -> Result<Value, String> {
    Err("squirrel is reached over a unix socket, which this platform does not have".to_string())
}
