// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The IDE's client for squirrel's file tools.
//!
//! `read`, `glob`, and `grep` live on `squirrel mcp`. This module starts that
//! process for one call, asks it, and stops it. The workspace is passed as
//! `root`, so the hub cannot look outside the folder the window has open.
//! Edits and shell commands stay in this program, where Kevin accepts them.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::tools::{Done, ToolCtx};

/// The squirrel binary that speaks MCP, when this workspace has one.
#[must_use]
pub fn exe(workspace: &Path) -> Option<PathBuf> {
    if let Ok(given) = std::env::var("GAIA_SQUIRREL_EXE") {
        let path = PathBuf::from(&given);
        if path.is_file() {
            return Some(path);
        }
    }
    for name in ["squirrel.exe", "squirrel"] {
        let path = workspace
            .join("primals")
            .join("squirrel")
            .join("target")
            .join("release")
            .join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

/// Schemas in the shape the model engine expects.
#[must_use]
pub fn definitions() -> Vec<Value> {
    vec![
        tool(
            "read",
            "Read a file or list a directory through squirrel, the MCP hub. \
             Each line comes back as '<line>: <content>'. \
             path is relative to the workspace; '.' lists the workspace. \
             Use offset and limit for a long file. This does not write.",
            json!({
                "path": { "type": "string", "description": "File or directory, relative to the workspace." },
                "offset": { "type": "integer", "description": "1-based line to start at." },
                "limit": { "type": "integer", "description": "How many lines. Default 300." }
            }),
            &["path"],
        ),
        tool(
            "glob",
            "Find files by a glob through squirrel, the MCP hub. \
             Examples: \"**/*.rs\", \"README.md\". Returns paths relative to the workspace. \
             This does not write.",
            json!({
                "pattern": { "type": "string", "description": "Glob. ** crosses directories." },
                "path": { "type": "string", "description": "Directory to start in. Defaults to the workspace." },
                "limit": { "type": "integer", "description": "Most paths. Default 100." }
            }),
            &["pattern"],
        ),
        tool(
            "grep",
            "Search file contents with a regular expression through squirrel, the MCP hub. \
             Each hit is 'path:line: text'. This does not write.",
            json!({
                "pattern": { "type": "string", "description": "Regular expression." },
                "path": { "type": "string", "description": "File or directory. Defaults to the workspace." },
                "limit": { "type": "integer", "description": "Most hits. Default 80." }
            }),
            &["pattern"],
        ),
    ]
}

/// One line for the chat, when this module owns the tool.
#[must_use]
pub fn summary(name: &str, args: &Value) -> Option<String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("");
    match name {
        "read" => Some(format!("read {}", text("path"))),
        "glob" => Some(format!("glob {}", text("pattern"))),
        "grep" => Some(format!("grep {}", text("pattern"))),
        _ => None,
    }
}

/// Ask squirrel mcp to run one file tool.
///
/// # Errors
///
/// The binary is missing, the process fails, or the hub reports an error.
pub async fn run(ctx: &ToolCtx, name: &str, args: &Value) -> Result<Done, String> {
    let exe = ctx
        .mcp
        .clone()
        .ok_or_else(|| "squirrel mcp is not on this device.".to_string())?;
    let mut arguments = args.clone();
    if arguments.get("root").and_then(Value::as_str).is_none() {
        arguments["root"] = json!(ctx.workspace.display().to_string());
    }
    let text = call(&exe, &ctx.workspace, name, &arguments).await?;
    Ok(Done::text(text))
}

async fn call(exe: &Path, workspace: &Path, name: &str, args: &Value) -> Result<String, String> {
    let mut child = Command::new(exe)
        .arg("mcp")
        .arg("--socket")
        .arg("127.0.0.1:11438")
        .current_dir(workspace)
        .env("GAIA_ROOT", workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Cannot start squirrel mcp: {e}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "squirrel mcp has no input.".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "squirrel mcp has no output.".to_string())?;
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": args }
    });
    let mut line = request.to_string();
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("Cannot talk to squirrel mcp: {e}"))?;
    stdin
        .shutdown()
        .await
        .map_err(|e| format!("Cannot finish talking to squirrel mcp: {e}"))?;
    drop(stdin);
    let mut reader = BufReader::new(stdout);
    let mut reply = String::new();
    let read = reader.read_line(&mut reply);
    let got = tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .map_err(|_| "squirrel mcp did not answer in time.".to_string())?
        .map_err(|e| format!("Cannot read squirrel mcp: {e}"))?;
    let _ = child.wait().await;
    if got == 0 {
        return Err("squirrel mcp closed without an answer.".to_string());
    }
    let value: Value = serde_json::from_str(&reply)
        .map_err(|_| format!("squirrel mcp answered with something that is not JSON: {reply}"))?;
    if let Some(error) = value.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("squirrel mcp refused the call.");
        return Err(message.to_string());
    }
    let result = &value["result"];
    let text = result["content"]
        .get(0)
        .and_then(|part| part.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if result["isError"].as_bool().unwrap_or(false) {
        return Err(if text.is_empty() {
            "squirrel mcp could not run that tool.".to_string()
        } else {
            text
        });
    }
    Ok(text)
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": { "type": "object", "properties": properties, "required": required }
        }
    })
}
