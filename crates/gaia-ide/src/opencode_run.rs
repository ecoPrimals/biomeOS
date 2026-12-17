// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! OpenCode carries a work question.
//!
//! The desk stays the window. OpenCode is the tool loop: it reads, searches,
//! and proposes, on the nucleus model, with Squirrel as its MCP hub. Edits
//! and shell commands stay on ask in the nucleus config. This run does not
//! pass `--auto`, so a permission OpenCode cannot show here is refused by
//! OpenCode itself and the chat says so.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

/// What one OpenCode run did, in the IDE's own counts.
#[derive(Default)]
pub struct Did {
    pub looked: u32,
    pub failed: u32,
    pub refused: u32,
}

/// The installed `opencode` program, when this desk has one.
#[must_use]
pub fn exe() -> Option<PathBuf> {
    if let Ok(given) = std::env::var("OPENCODE_BIN") {
        let path = PathBuf::from(&given);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Ok(root) = std::env::var("APPDATA") {
        let bundled = PathBuf::from(root)
            .join("npm")
            .join("node_modules")
            .join("opencode-ai")
            .join("bin")
            .join("opencode.exe");
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    let path = std::env::var("PATH").unwrap_or_default();
    for dir in path.split(';') {
        for name in ["opencode.exe", "opencode.cmd", "opencode"] {
            let candidate = Path::new(dir).join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// The nucleus config for OpenCode, beside this workspace or above it.
#[must_use]
pub fn config(workspace: &Path) -> Option<PathBuf> {
    if let Ok(given) = std::env::var("GAIA_OPENCODE_CONFIG") {
        let path = PathBuf::from(&given);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut dir = workspace.to_path_buf();
    for _ in 0..5 {
        let candidate = dir.join("config").join("opencode.nucleus.json");
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            break;
        }
    }
    None
}

/// The question OpenCode is given, including the earlier lines of this chat.
///
/// `heard` is the last answer already shown, so a follow-up continues from
/// it instead of starting the folder over.
#[must_use]
pub fn prompt(current: &str, prior: &[String], heard: Option<&str>) -> String {
    let heard = heard.map(str::trim).filter(|s| !s.is_empty());
    if prior.is_empty() && heard.is_none() {
        return current.to_string();
    }
    let mut text = String::from("Already in this chat, oldest first:\n");
    for (n, line) in prior.iter().take(8).enumerate() {
        let clipped: String = line.chars().take(400).collect();
        text.push_str(&format!("{}. {clipped}\n", n + 1));
    }
    if let Some(heard) = heard {
        let clipped: String = heard.chars().take(1_200).collect();
        text.push_str("Last answer already given:\n");
        text.push_str(&clipped);
        text.push('\n');
    }
    text.push_str("This question continues that chat.\n");
    text.push_str(current);
    text
}

/// The last answer already in this chat, when there is one.
#[must_use]
pub fn heard(messages: &[Value]) -> Option<String> {
    messages.iter().rev().find_map(|message| {
        if message["role"] != "assistant" {
            return None;
        }
        message["content"]
            .as_str()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    })
}

/// Run one question through OpenCode and copy its events into the chat.
///
/// # Errors
///
/// OpenCode is missing, the process fails, or it reports an error.
pub async fn carry(
    workspace: &Path,
    model: &str,
    message: &str,
    events: &mpsc::Sender<Value>,
) -> Result<Did, String> {
    let program = exe().ok_or_else(|| "OpenCode is not installed on this desk.".to_string())?;
    let cfg = config(workspace).ok_or_else(|| {
        "The nucleus config for OpenCode is not beside this workspace.".to_string()
    })?;
    let model = if model.contains('/') {
        model.to_string()
    } else {
        format!("nucleus/{model}")
    };
    let _ = events
        .send(json!({
            "t": "note",
            "text": format!("OpenCode is carrying this through {model}, with Squirrel as its hub.")
        }))
        .await;

    let mut child = Command::new(&program)
        .arg("run")
        .arg("--pure")
        .arg("--format")
        .arg("json")
        .arg("--model")
        .arg(&model)
        .arg("--dir")
        .arg(workspace)
        .arg(message)
        .current_dir(workspace)
        .env("OPENCODE_CONFIG", &cfg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start OpenCode: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "OpenCode has no output.".to_string())?;
    let stderr = child.stderr.take();
    let notes = events.clone();
    let err_task = tokio::spawn(async move {
        let Some(stderr) = stderr else {
            return String::new();
        };
        let mut lines = BufReader::new(stderr).lines();
        let mut kept = String::new();
        let mut shown = 0_u32;
        while let Ok(Some(line)) = lines.next_line().await {
            if kept.len() < 2_000 {
                kept.push_str(&line);
                kept.push('\n');
            }
            let lower = line.to_ascii_lowercase();
            if shown < 4 && (lower.contains("permission") || lower.contains("auto-reject")) {
                shown += 1;
                let _ = notes
                    .send(json!({ "t": "note", "text": line }))
                    .await;
            }
        }
        kept
    });

    let mut reader = BufReader::new(stdout).lines();
    let mut did = Did::default();
    let mut id = 0_u64;
    let mut saw_text = false;
    while let Some(line) = reader
        .next_line()
        .await
        .map_err(|e| format!("Cannot read OpenCode: {e}"))?
    {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match event.get("type").and_then(Value::as_str) {
            Some("text") => {
                let text = event["part"]["text"].as_str().unwrap_or("").trim();
                if text.is_empty() {
                    continue;
                }
                saw_text = true;
                let _ = events.send(json!({ "t": "delta", "text": text })).await;
            }
            Some("tool_use") => {
                id += 1;
                let (frames, kind) = tool_frames(id, &event["part"]);
                match kind {
                    Kind::Looked => did.looked += 1,
                    Kind::Failed => did.failed += 1,
                    Kind::Refused => did.refused += 1,
                }
                for frame in frames {
                    let _ = events.send(frame).await;
                }
            }
            Some("step_start") => {
                let _ = events.send(json!({ "t": "turn" })).await;
            }
            Some("error") => {
                let message = error_text(&event["error"]);
                return Err(message);
            }
            _ => {}
        }
    }
    let status = child
        .wait()
        .await
        .map_err(|e| format!("OpenCode stopped before it finished: {e}"))?;
    let err_log = err_task.await.unwrap_or_default();
    if !status.success() && !saw_text {
        let why = err_log
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("OpenCode stopped without an answer.");
        return Err(why.to_string());
    }
    Ok(did)
}

enum Kind {
    Looked,
    Failed,
    Refused,
}

fn tool_frames(id: u64, part: &Value) -> (Vec<Value>, Kind) {
    let name = part["tool"].as_str().unwrap_or("tool");
    let state = &part["state"];
    let status = state["status"].as_str().unwrap_or("");
    let summary = tool_summary(name, &state["input"]);
    let detail = tool_detail(state);
    let refused = status == "error" && detail.to_ascii_lowercase().contains("reject");
    let ok = status == "completed";
    let kind = if refused {
        Kind::Refused
    } else if ok {
        Kind::Looked
    } else {
        Kind::Failed
    };
    let shown = clip(&detail, 6_000);
    (
        vec![
            json!({
                "t": "tool",
                "id": id,
                "name": name,
                "summary": summary,
                "ask": false
            }),
            json!({ "t": "result", "id": id, "ok": ok, "text": shown }),
        ],
        kind,
    )
}

fn tool_summary(name: &str, input: &Value) -> String {
    for key in ["path", "filePath", "pattern", "command", "query", "file"] {
        if let Some(text) = input.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            return format!("{name} {text}");
        }
    }
    name.to_string()
}

fn tool_detail(state: &Value) -> String {
    if let Some(text) = state.get("output").and_then(Value::as_str) {
        return text.to_string();
    }
    if let Some(text) = state.get("error").and_then(Value::as_str) {
        return text.to_string();
    }
    if let Some(message) = state
        .get("error")
        .and_then(|v| v.get("message"))
        .and_then(Value::as_str)
    {
        return message.to_string();
    }
    String::new()
}

fn error_text(error: &Value) -> String {
    error
        .get("data")
        .and_then(|d| d.get("message"))
        .and_then(Value::as_str)
        .or_else(|| error.get("message").and_then(Value::as_str))
        .or_else(|| error.as_str())
        .unwrap_or("OpenCode reported an error.")
        .to_string()
}

fn clip(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let kept: String = text.chars().take(max).collect();
    format!("{kept}\n…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_follow_up_keeps_the_last_answer() {
        let heard = heard(&[
            json!({"role": "user", "content": "look local"}),
            json!({"role": "assistant", "content": ""}),
            json!({"role": "assistant", "content": "The folder is awake."}),
        ]);
        assert_eq!(heard.as_deref(), Some("The folder is awake."));
        let text = prompt(
            "keep reviewing",
            &["look local".into()],
            heard.as_deref(),
        );
        assert!(text.contains("1. look local"));
        assert!(text.contains("Last answer already given:\nThe folder is awake."));
        assert!(text.ends_with("keep reviewing"));
        assert_eq!(prompt("only this", &[], None), "only this");
    }

    #[test]
    fn a_finished_read_becomes_a_tool_row() {
        let event = json!({
            "type": "tool_use",
            "part": {
                "tool": "read",
                "state": {
                    "status": "completed",
                    "input": { "filePath": "AGENTS.md" },
                    "output": "1: # AGENTS.md"
                }
            }
        });
        let (frames, kind) = tool_frames(3, &event["part"]);
        assert!(matches!(kind, Kind::Looked));
        assert_eq!(frames[0]["t"], "tool");
        assert_eq!(frames[0]["name"], "read");
        assert_eq!(frames[0]["summary"], "read AGENTS.md");
        assert_eq!(frames[1]["ok"], true);
        assert!(frames[1]["text"].as_str().unwrap().contains("AGENTS.md"));
    }

    #[test]
    fn a_rejected_command_is_a_refusal() {
        let part = json!({
            "tool": "bash",
            "state": { "status": "error", "input": { "command": "git status" }, "error": "auto-rejecting" }
        });
        let (frames, kind) = tool_frames(1, &part);
        assert!(matches!(kind, Kind::Refused));
        assert_eq!(frames[1]["ok"], false);
    }
}
