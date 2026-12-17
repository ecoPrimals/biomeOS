// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Where Gaia's thinking is done.
//!
//! Squirrel is the organism's hub for models: it knows the providers, picks
//! the one that has the model asked for, and keeps count of what is asked.
//! So chat goes through squirrel when squirrel can carry a conversation, and
//! straight to the model engine when it cannot (no squirrel here, an older
//! squirrel, a squirrel without an engine of its own). The user is told
//! when the second way is taken.
//!
//! ```text
//! page ── /api/agent, /api/chat ──> brain ──> squirrel ──> provider ──> model
//!                                        └──> model engine   (when squirrel cannot)
//! ```

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use axum::body::Bytes;
use axum::response::{IntoResponse, Response};
use axum::{Json, extract::State};
use hyper::body::Frame;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::AppState;
use crate::ollama::{self, Turn};
use crate::squirrel::{self, Miss};

/// How long the model list is reused before it is asked for again.
const MODELS_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// The ways to a model that exist on this device.
#[derive(Debug, Clone)]
pub struct Brain {
    /// Squirrel's socket, while squirrel is to be asked.
    squirrel: Option<PathBuf>,
    /// The model engine's address, when one was found.
    engine: Option<String>,
}

impl Brain {
    /// The ways there are for this server.
    pub fn here(state: &AppState) -> Self {
        Self {
            squirrel: squirrel::socket().filter(|_| !state.config.engine_only),
            engine: state.services.ollama_url.clone(),
        }
    }

    /// Whether there is any way to a model.
    pub const fn found(&self) -> bool {
        self.squirrel.is_some() || self.engine.is_some()
    }

    /// One turn of the model. `body` is the engine's chat request.
    ///
    /// Asked through squirrel first. When squirrel cannot carry it, the
    /// engine is asked directly from then on, and `events` gets a note
    /// saying so, once.
    pub async fn chat(
        &mut self,
        body: &Value,
        model: &str,
        events: &mpsc::Sender<Value>,
    ) -> Result<Turn, String> {
        if let Some(socket) = &self.squirrel {
            match squirrel::chat_stream(socket, body, events).await {
                Ok(carried) => {
                    if let Some(note) = carried.note {
                        let _ = events.send(json!({ "t": "note", "text": note })).await;
                    }
                    return Ok(carried.turn);
                }
                Err(Miss::Failed(why)) => return Err(why),
                Err(Miss::CannotCarry(why)) => {
                    if self.engine.is_none() {
                        return Err(format!(
                            "Squirrel could not carry the chat ({why}), and no model engine was found on this device to ask directly."
                        ));
                    }
                    info!("brain: asking the engine directly: {why}");
                    let _ = events
                        .send(json!({ "t": "note", "text": format!(
                            "Squirrel could not carry this chat ({why}), so the model engine is asked directly."
                        )}))
                        .await;
                    self.squirrel = None;
                }
            }
        }
        let base = self
            .engine
            .as_deref()
            .ok_or("No model engine was found on this device.")?;
        direct(base, &for_the_engine(body), model, events).await
    }

    /// The models there are, each with whether it can use tools, and the
    /// way they are reached.
    async fn models(&self) -> Result<Value, String> {
        if let Some(socket) = &self.squirrel {
            match squirrel::rpc(socket, "inference.models", json!({ "chat": true })).await {
                Ok(answer) => {
                    if let Some(list) = through_squirrel(&answer, self.engine.as_deref()) {
                        return Ok(list);
                    }
                    debug!("brain: squirrel lists no model that can chat");
                }
                Err(why) => debug!("brain: {why}"),
            }
        }
        let base = self
            .engine
            .as_deref()
            .ok_or("no model engine found on this device")?;
        let text = ollama::call(hyper::Method::GET, &format!("{base}/api/tags"), None).await?;
        let names: Vec<String> = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("models").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
            .collect();
        let mut models = Vec::with_capacity(names.len());
        for name in names {
            let tools = ollama::can_use_tools(base, &name).await.unwrap_or(false);
            models.push(json!({ "name": name, "tools": tools }));
        }
        models.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        Ok(json!({ "models": models, "engine": base, "via": "engine" }))
    }
}

/// `body` as the engine takes it: without `speaker`, which is for squirrel.
fn for_the_engine(body: &Value) -> std::borrow::Cow<'_, Value> {
    if body.get("speaker").is_none() {
        return std::borrow::Cow::Borrowed(body);
    }
    let mut plain = body.clone();
    if let Some(fields) = plain.as_object_mut() {
        fields.remove("speaker");
    }
    std::borrow::Cow::Owned(plain)
}

/// Squirrel's list of models that can chat, in the page's form. `None` when
/// squirrel is an older one without that list, or has no such model.
fn through_squirrel(answer: &Value, engine: Option<&str>) -> Option<Value> {
    let listed = answer.get("chat_models")?.as_array()?;
    let mut models: Vec<Value> = listed
        .iter()
        .filter_map(|m| {
            let name = m.get("name")?.as_str()?;
            Some(json!({
                "name": name,
                "tools": m.get("tools").and_then(Value::as_bool).unwrap_or(false),
                "provider": m.get("provider").and_then(Value::as_str).unwrap_or_default(),
            }))
        })
        .collect();
    if models.is_empty() {
        return None;
    }
    models.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    let mut providers: Vec<&str> = models
        .iter()
        .filter_map(|m| m["provider"].as_str())
        .filter(|p| !p.is_empty())
        .collect();
    providers.sort_unstable();
    providers.dedup();
    Some(json!({
        "models": models,
        "engine": engine,
        "via": "squirrel",
        "providers": providers,
    }))
}

/// One turn asked of the engine itself. When another model fills the
/// graphics card and the engine did not make room for this one, room is
/// made, once, and the user is told. (Squirrel does the same on its side.)
async fn direct(
    base: &str,
    body: &Value,
    model: &str,
    events: &mpsc::Sender<Value>,
) -> Result<Turn, String> {
    let why = match ollama::chat_stream(base, body, events).await {
        Err(why) if ollama::card_is_full(&why) => why,
        other => return other,
    };
    let dropped = ollama::make_room(base, model).await;
    if dropped.is_empty() {
        return Err(format!(
            "The graphics card has no room to load {model}, and no other model is loaded that could be let go. Something else is using the card. (The engine said: {why})"
        ));
    }
    let _ = events
        .send(json!({ "t": "note", "text": format!(
            "The graphics card was full, so {} was unloaded to make room for {model}.",
            dropped.join(" and ")
        )}))
        .await;
    ollama::chat_stream(base, body, events).await.map_err(|again| {
        if ollama::card_is_full(&again) {
            format!(
                "The graphics card has no room to load {model}, even with the other models unloaded. Try a smaller model. (The engine said: {again})"
            )
        } else {
            again
        }
    })
}

/// The model list, asked for once a minute at most.
async fn listed(state: &AppState) -> Result<Value, String> {
    let mut cache = state.models.lock().await;
    if let Some((at, list)) = cache.as_ref() {
        if at.elapsed() < MODELS_TTL {
            return Ok(list.clone());
        }
    }
    let list = Brain::here(state).models().await?;
    *cache = Some((Instant::now(), list.clone()));
    Ok(list)
}

/// `/api/models` — the models, each marked with whether it can use tools,
/// and `via`: `squirrel` or `engine`.
pub async fn models(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match listed(&state).await {
        Ok(list) => Json(list),
        Err(error) => Json(json!({ "models": [], "error": error })),
    }
}

/// Whether a model declares that it can call tools.
pub async fn can_use_tools(state: &AppState, model: &str) -> Result<bool, String> {
    let list = listed(state).await?;
    let known = list["models"]
        .as_array()
        .and_then(|models| models.iter().find(|m| m["name"] == model))
        .and_then(|m| m["tools"].as_bool());
    match (known, state.services.ollama_url.as_deref()) {
        (Some(tools), _) => Ok(tools),
        // Not in the list (pulled in the last minute, perhaps): ask.
        (None, Some(base)) => ollama::can_use_tools(base, model).await,
        (None, None) => Err(format!("{model} is not a model squirrel knows.")),
    }
}

/// A plain chat request from the page.
#[derive(Debug, Deserialize)]
pub struct PlainChat {
    model: String,
    messages: Vec<Value>,
    #[serde(default)]
    options: Option<Value>,
}

/// What the page asks when one model should hear another.
#[derive(Debug, Deserialize)]
pub struct CrossAsk {
    message: String,
    models: Vec<String>,
}

/// `/api/cross` — the first model answers `message`, and each next one hears
/// what the one before it said. Squirrel picks the gate that holds each model.
/// When squirrel is not listening, the model engine on this device runs the
/// same chain. That is the door an outside over-agent uses.
pub async fn cross(
    State(state): State<Arc<AppState>>,
    Json(asked): Json<CrossAsk>,
) -> impl IntoResponse {
    let names: Vec<&str> = asked
        .models
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .take(4)
        .collect();
    if asked.message.trim().is_empty() || names.len() < 2 {
        return Json(json!({ "error": "give a message and at least two models" }));
    }
    let brain = Brain::here(&state);
    let Some(socket) = brain.squirrel else {
        let Some(base) = brain.engine else {
            return Json(json!({
                "error": "squirrel is not on this machine, and no model engine was found"
            }));
        };
        return match cascade(&base, asked.message.trim(), &names).await {
            Ok(trail) => Json(trail),
            Err(why) => Json(json!({ "error": why })),
        };
    };
    match squirrel::rpc(
        &socket,
        "ai.cross",
        json!({ "message": asked.message, "models": names, "speaker": "human" }),
    )
    .await
    {
        Ok(trail) => Json(trail),
        Err(why) => Json(json!({ "error": why })),
    }
}

/// The mixture, asked of the engine on this device: each model hears the
/// one before it, then answers.
async fn cascade(base: &str, message: &str, models: &[&str]) -> Result<Value, String> {
    let mut heard = String::new();
    let mut steps = Vec::with_capacity(models.len());
    for (n, model) in models.iter().enumerate() {
        let user = if n == 0 {
            message.to_string()
        } else {
            format!(
                "Kevin asked:\n{message}\n\nThe model before you answered:\n{heard}\n\n\
                 Answer him yourself. Keep what is right, and say where you differ."
            )
        };
        let body = json!({
            "model": model,
            "stream": false,
            "messages": [
                {"role": "system", "content": "You are one model in a mixture on this device. Answer in plain words."},
                {"role": "user", "content": user},
            ],
        });
        let text = ollama::call(
            hyper::Method::POST,
            &format!("{base}/api/chat"),
            Some(&body),
        )
        .await?;
        let value: Value = serde_json::from_str(&text).map_err(|e| format!("bad answer: {e}"))?;
        if let Some(err) = value.get("error").and_then(Value::as_str) {
            return Err(format!("{model}: {err}"));
        }
        let answer = value["message"]["content"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        if answer.is_empty() {
            return Err(format!("{model} answered with nothing"));
        }
        heard.clone_from(&answer);
        steps.push(json!({ "model": model, "text": answer }));
    }
    Ok(json!({ "via": "engine", "message": message, "steps": steps }))
}

/// `/api/chat` — chat without tools, answered as lines of JSON as the model
/// writes: `{"message":{"content":..}}` for each piece of text, `{"note":..}`
/// for something the user should know, and at the end `{"done":true}` or
/// `{"error":..}`. The model stops when the page stops reading.
pub async fn plain_chat(
    State(state): State<Arc<AppState>>,
    Json(asked): Json<PlainChat>,
) -> Response {
    let (lines, body) = mpsc::channel::<Bytes>(64);
    let work = tokio::spawn(async move {
        let (events, mut told) = mpsc::channel::<Value>(64);
        // The page sends what the person typed.
        let mut body = json!({
            "model": asked.model, "messages": asked.messages, "stream": true, "speaker": "human",
        });
        if let Some(options) = asked.options {
            body["options"] = options;
        }
        let mut brain = Brain::here(&state);
        let answering = async {
            let answer = brain.chat(&body, &asked.model, &events).await;
            drop(events);
            answer
        };
        let passing = async {
            while let Some(event) = told.recv().await {
                if let Some(line) = plain_line(&event) {
                    if lines.send(line).await.is_err() {
                        return; // the page left
                    }
                }
            }
        };
        let (answer, ()) = tokio::join!(answering, passing);
        let last = match answer {
            Ok(_) => json!({ "done": true }),
            Err(error) => json!({ "error": error }),
        };
        let _ = lines.send(as_line(&last)).await;
    });

    Response::builder()
        .header("Content-Type", "application/x-ndjson")
        .header("Cache-Control", "no-store")
        .body(axum::body::Body::new(Written { body, work }))
        .unwrap_or_else(|_| axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// One of the brain's events as a line of the plain chat's answer.
fn plain_line(event: &Value) -> Option<Bytes> {
    let text = event.get("text")?.as_str()?;
    match event.get("t")?.as_str()? {
        "delta" => Some(as_line(
            &json!({ "message": { "role": "assistant", "content": text } }),
        )),
        "note" => Some(as_line(&json!({ "note": text }))),
        _ => None,
    }
}

fn as_line(value: &Value) -> Bytes {
    let mut line = value.to_string();
    line.push('\n');
    Bytes::from(line)
}

/// A response body fed line by line by a task. Dropped by the server when
/// the page stops reading, and then the task is ended, and with it the
/// request to the model.
struct Written {
    body: mpsc::Receiver<Bytes>,
    work: tokio::task::JoinHandle<()>,
}

impl hyper::body::Body for Written {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        self.body
            .poll_recv(cx)
            .map(|line| line.map(|bytes| Ok(Frame::data(bytes))))
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        self.work.abort();
    }
}

#[cfg(all(test, unix))]
#[path = "brain_tests.rs"]
mod tests;
