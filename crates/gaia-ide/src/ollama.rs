// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! A small client for the local model engine (Ollama's HTTP API): whole
//! answers, streamed chat with tool calls, and the model list.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::{Json, extract::State, response::IntoResponse};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::AppState;

/// How long the model list is reused before the engine is asked again.
const MODELS_TTL: Duration = Duration::from_secs(60);
/// Longest wait for the engine to start answering (a cold model must load).
const FIRST_BYTE: Duration = Duration::from_secs(180);
/// Longest silence in the middle of an answer.
const IDLE: Duration = Duration::from_secs(120);

/// One assistant turn, fully received.
#[derive(Debug, Default)]
pub struct Turn {
    /// The text the model wrote.
    pub content: String,
    /// The tool calls it asked for, as the engine sent them.
    pub tool_calls: Vec<Value>,
}

/// Open a connection and send one request.
async fn send(
    method: hyper::Method,
    target: &str,
    body: Option<&Value>,
) -> Result<hyper::Response<hyper::body::Incoming>, String> {
    let uri: hyper::Uri = target.parse().map_err(|e| format!("bad url: {e}"))?;
    let host = uri.host().unwrap_or("localhost").to_string();
    let port = uri.port_u16().unwrap_or(80);

    let stream = tokio::net::TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| format!("cannot reach the model engine at {host}:{port}: {e}"))?;
    let io = hyper_util::rt::TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| format!("handshake: {e}"))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let bytes = match body {
        Some(b) => serde_json::to_vec(b).map_err(|e| format!("serialize: {e}"))?,
        None => Vec::new(),
    };
    let req = hyper::Request::builder()
        .method(method)
        .uri(uri.path_and_query().map_or("/", |pq| pq.as_str()))
        .header("Host", format!("{host}:{port}"))
        .header("Content-Type", "application/json")
        .body(axum::body::Body::from(bytes))
        .map_err(|e| format!("build request: {e}"))?;

    tokio::time::timeout(FIRST_BYTE, sender.send_request(req))
        .await
        .map_err(|_| "the model engine did not answer in time".to_string())?
        .map_err(|e| format!("send: {e}"))
}

/// One request, answer returned whole.
pub async fn call(
    method: hyper::Method,
    target: &str,
    body: Option<&Value>,
) -> Result<String, String> {
    let resp = send(method, target, body).await?;
    let bytes = axum::body::to_bytes(axum::body::Body::new(resp.into_body()), 4 * 1024 * 1024)
        .await
        .map_err(|e| format!("read body: {e}"))?;
    String::from_utf8(bytes.to_vec()).map_err(|e| format!("utf8: {e}"))
}

/// Whether a model declares that it can call tools.
pub async fn can_use_tools(base: &str, model: &str) -> Result<bool, String> {
    let text = call(
        hyper::Method::POST,
        &format!("{base}/api/show"),
        Some(&json!({ "model": model })),
    )
    .await?;
    let shown: Value = serde_json::from_str(&text).map_err(|e| format!("bad answer: {e}"))?;
    if let Some(err) = shown.get("error").and_then(Value::as_str) {
        return Err(format!("{model}: {err}"));
    }
    Ok(shown
        .get("capabilities")
        .and_then(Value::as_array)
        .is_some_and(|caps| caps.iter().any(|c| c == "tools")))
}

/// Whether an engine error says the model could not be loaded because the
/// graphics card had no memory left for it.
pub fn card_is_full(error: &str) -> bool {
    let lower = error.to_lowercase();
    lower.contains("unable to allocate") || lower.contains("out of memory")
}

/// Ask the engine to let go of every model it holds loaded other than
/// `model`, and say which ones it was asked to drop.
///
/// The engine normally does this by itself when a model is asked for. It
/// does not when the card is so full that it plans the new model for main
/// memory instead, and then the load fails. A model in the middle of an
/// answer finishes it first.
pub async fn make_room(base: &str, model: &str) -> Vec<String> {
    let Ok(text) = call(hyper::Method::GET, &format!("{base}/api/ps"), None).await else {
        return Vec::new();
    };
    let others = loaded_besides(&text, model);
    let mut dropped = Vec::new();
    for other in others {
        let asked = call(
            hyper::Method::POST,
            &format!("{base}/api/generate"),
            Some(&json!({ "model": other, "keep_alive": 0 })),
        )
        .await;
        if asked.is_ok_and(|answer| !answer.contains("\"error\"")) {
            dropped.push(other);
        }
    }
    if !dropped.is_empty() {
        // The card's memory is given back a moment after the engine answers.
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    dropped
}

/// The models named in the engine's `/api/ps` answer, without `model`.
fn loaded_besides(ps: &str, model: &str) -> Vec<String> {
    serde_json::from_str::<Value>(ps)
        .ok()
        .and_then(|v| v.get("models").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|m| m.get("name").and_then(Value::as_str))
        .filter(|name| *name != model)
        .map(str::to_string)
        .collect()
}

/// Chat with streaming. Each piece of text is sent on `events` as
/// `{"t":"delta","text":...}` as it arrives; the whole turn is returned.
pub async fn chat_stream(
    base: &str,
    body: &Value,
    events: &mpsc::Sender<Value>,
) -> Result<Turn, String> {
    let resp = send(hyper::Method::POST, &format!("{base}/api/chat"), Some(body)).await?;
    let status = resp.status();
    let mut incoming = resp.into_body();
    let mut turn = Turn::default();
    let mut pending: Vec<u8> = Vec::new();

    loop {
        let frame = tokio::time::timeout(IDLE, incoming.frame())
            .await
            .map_err(|_| "the model stopped answering".to_string())?;
        let Some(frame) = frame else { break };
        let frame = frame.map_err(|e| format!("read: {e}"))?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        pending.extend_from_slice(data);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            take_line(&line, &mut turn, events).await?;
        }
    }
    take_line(&pending, &mut turn, events).await?;

    if !status.is_success() && turn.content.is_empty() && turn.tool_calls.is_empty() {
        return Err(format!("the model engine answered {status}"));
    }
    Ok(turn)
}

/// Read one line of the engine's stream into the turn.
async fn take_line(
    line: &[u8],
    turn: &mut Turn,
    events: &mpsc::Sender<Value>,
) -> Result<(), String> {
    let text = String::from_utf8_lossy(line);
    let text = text.trim();
    if text.is_empty() {
        return Ok(());
    }
    let Ok(chunk) = serde_json::from_str::<Value>(text) else {
        return Ok(());
    };
    if let Some(err) = chunk.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let Some(message) = chunk.get("message") else {
        return Ok(());
    };
    if let Some(piece) = message.get("content").and_then(Value::as_str) {
        if !piece.is_empty() {
            turn.content.push_str(piece);
            let _ = events.send(json!({ "t": "delta", "text": piece })).await;
        }
    }
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        turn.tool_calls.extend(calls.iter().cloned());
    }
    Ok(())
}

/// `/api/models` — the engine's models, each marked with whether it can use
/// tools. Asked once a minute at most.
pub async fn models(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let Some(base) = state.services.ollama_url.clone() else {
        return Json(json!({ "models": [], "error": "no model engine found on this device" }));
    };

    let mut cache = state.models.lock().await;
    if let Some((at, list)) = cache.as_ref() {
        if at.elapsed() < MODELS_TTL {
            return Json(list.clone());
        }
    }

    let names: Vec<String> = match call(hyper::Method::GET, &format!("{base}/api/tags"), None).await
    {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("models").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
            .collect(),
        Err(e) => return Json(json!({ "models": [], "error": e })),
    };

    let mut models = Vec::with_capacity(names.len());
    for name in names {
        let tools = can_use_tools(&base, &name).await.unwrap_or(false);
        models.push(json!({ "name": name, "tools": tools }));
    }
    models.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));

    let list = json!({ "models": models, "engine": base });
    *cache = Some((Instant::now(), list.clone()));
    Json(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_card_is_told_from_other_failures() {
        assert!(card_is_full(
            "llama runner process has terminated: error loading model: unable to allocate CUDA0 buffer"
        ));
        assert!(card_is_full("CUDA error: out of memory"));
        assert!(!card_is_full("model 'nope' not found"));
        assert!(!card_is_full("the model stopped answering"));
    }

    #[test]
    fn only_the_other_loaded_models_are_let_go() {
        let ps = r#"{"models":[{"name":"qwen2.5-coder:14b","size":1},{"name":"gaia:latest"},{"size":3}]}"#;
        assert_eq!(loaded_besides(ps, "gaia:latest"), ["qwen2.5-coder:14b"]);
        assert_eq!(
            loaded_besides(ps, "phi3:latest"),
            ["qwen2.5-coder:14b", "gaia:latest"]
        );
        assert!(loaded_besides(r#"{"models":[]}"#, "gaia:latest").is_empty());
        assert!(loaded_besides("not json", "gaia:latest").is_empty());
    }
}
