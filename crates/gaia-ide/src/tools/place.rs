// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Paths, size limits, and the short text every tool shares.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::Value;

use crate::filesystem::{self, Want};

use super::ToolCtx;

/// Most lines one `read_file` call returns.
pub(crate) const READ_LINES: usize = 300;
/// Most characters any tool result may carry back to the model.
pub(crate) const RESULT_CHARS: usize = 12_000;
/// Longest a command may run.
pub(crate) const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest a search may run.
pub(crate) const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);

pub(crate) fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing '{key}'"))
}

/// Resolve a path the model gave, relative to the workspace when not absolute.
pub(crate) fn locate(ctx: &ToolCtx, raw: &str, want: Want) -> Result<PathBuf, String> {
    let raw = raw.trim();
    let joined = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        ctx.workspace.join(raw)
    };
    filesystem::resolve(&ctx.roots, &joined.to_string_lossy(), want).map_err(|(status, why)| {
        if status == StatusCode::NOT_FOUND {
            format!("{raw} does not exist. Use find_files to locate it.")
        } else {
            why
        }
    })
}

/// The names at the top of the workspace, folders first, so the model starts
/// out knowing the lie of the land.
pub async fn top_level(workspace: &Path) -> String {
    const SHOWN: usize = 40;
    let Ok(mut dir) = tokio::fs::read_dir(workspace).await else {
        return String::new();
    };
    let mut names: Vec<(bool, String)> = Vec::new();
    while let Ok(Some(entry)) = dir.next_entry().await {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let is_dir = tokio::fs::metadata(entry.path())
            .await
            .is_ok_and(|m| m.is_dir());
        names.push((is_dir, name));
    }
    names.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    let more = names.len().saturating_sub(SHOWN);
    let mut out = names
        .iter()
        .take(SHOWN)
        .map(|(is_dir, name)| {
            if *is_dir {
                format!("{name}/")
            } else {
                name.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("  ");
    if more > 0 {
        let _ = write!(out, "  … and {more} more");
    }
    out
}

/// The start of the project's own description, when it has one at the top of
/// the workspace: its name and its first part. It is where a project says how
/// it is built and tested.
pub async fn project_notes(workspace: &Path) -> Option<(String, String)> {
    const SHOWN: usize = 1500;
    for name in [
        "AGENTS.md",
        "README.md",
        "README",
        "README.txt",
        "readme.md",
    ] {
        let path = workspace.join(name);
        let Ok(meta) = tokio::fs::metadata(&path).await else {
            continue;
        };
        if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(text) = tokio::fs::read_to_string(&path).await else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let mut shown: String = text.chars().take(SHOWN).collect();
        if text.chars().count() > SHOWN {
            shown.push_str("\n… (read the file for the rest)");
        }
        return Some((name.to_string(), shown));
    }
    None
}

/// A path as the model should see it: relative to the workspace when inside.
pub(crate) fn show(ctx: &ToolCtx, path: &Path) -> String {
    match path.strip_prefix(&ctx.workspace) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Ok(rel) => rel.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

pub(crate) async fn read_text(path: &Path) -> Result<String, String> {
    let meta = tokio::fs::metadata(path).await.map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("that is a directory; use list_dir".to_string());
    }
    if meta.len() > 8 * 1024 * 1024 {
        return Err(format!(
            "the file is too large to read ({} bytes); use search_text",
            meta.len()
        ));
    }
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "not a text file".to_string())
}

/// Keep the first `head` and last `tail` characters of a long text.
pub fn clip(text: &str, head: usize, tail: usize) -> String {
    let count = text.chars().count();
    if count <= head + tail {
        return text.to_string();
    }
    let first: String = text.chars().take(head).collect();
    let last: String = text.chars().skip(count - tail).collect();
    format!(
        "{first}\n… ({} characters cut) …\n{last}",
        count - head - tail
    )
}
