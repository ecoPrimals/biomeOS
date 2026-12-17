// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! One subtask for the worker model. It answers in words and has no tools.

use serde_json::{json, Value};

use super::place::{self, RESULT_CHARS};
use super::{tool, Done, ToolCtx};

/// The schema for `ask_worker`. Offered only when a worker and an engine are set.
pub(crate) fn definition() -> Value {
    tool(
        "ask_worker",
        "Give one self-contained subtask to the worker model on this device. It answers in words and has no tools of its own. Use it when a second model should do a piece of the work.",
        json!({
            "task": { "type": "string", "description": "The whole subtask, in words, with any fact it needs" }
        }),
        &["task"],
    )
}

/// One line for the user, when the call is a worker subtask.
pub(crate) fn summary(name: &str, args: &Value) -> Option<String> {
    if name != "ask_worker" {
        return None;
    }
    let task = args.get("task").and_then(Value::as_str).unwrap_or("");
    Some(format!("ask the worker: {task}"))
}

/// One subtask, asked of the worker model. It has no tools.
pub(crate) async fn ask_worker(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let task = place::text_arg(args, "task")?;
    let model = ctx.worker.as_deref().ok_or("no worker model was picked")?;
    let engine = ctx.engine.as_deref().ok_or("no model engine was found")?;
    let body = json!({
        "model": model,
        "stream": false,
        "messages": [
            {"role": "system", "content": "You are a worker model on this device. Answer the task in plain words. You have no tools."},
            {"role": "user", "content": task},
        ],
    });
    let text = crate::ollama::call(
        hyper::Method::POST,
        &format!("{engine}/api/chat"),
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
    Ok(Done::text(place::clip(&answer, RESULT_CHARS, 0)))
}
