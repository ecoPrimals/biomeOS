// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Reading the workspace: one file, one directory, or a name.

use std::fmt::Write as _;

use serde_json::{json, Value};

use crate::filesystem::{self, Want};

use super::place::{self, READ_LINES, RESULT_CHARS};
use super::{tool, Done, ToolCtx};

/// Schemas for the tools in this file.
pub(crate) fn definitions() -> Vec<Value> {
    vec![
        tool(
            "read_file",
            "Read a text file. Returns numbered lines, up to 300 per call.",
            json!({
                "path": { "type": "string", "description": "File path, relative to the workspace" },
                "start_line": { "type": "integer", "description": "First line to read (default 1)" },
            }),
            &["path"],
        ),
        tool(
            "list_dir",
            "List the files and folders in a directory.",
            json!({ "path": { "type": "string", "description": "Directory path (default: the workspace)" } }),
            &[],
        ),
        tool(
            "find_files",
            "Find files whose path contains all the given words. Use it when you know part of a file name.",
            json!({ "query": { "type": "string", "description": "Words that appear in the file path, e.g. 'cart test'" } }),
            &["query"],
        ),
    ]
}

/// One line for the user, when the call is one of these tools.
pub(crate) fn summary(name: &str, args: &Value) -> Option<String> {
    let s = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match name {
        "read_file" => Some(match args.get("start_line").and_then(Value::as_u64) {
            Some(n) if n > 1 => format!("read {} from line {n}", s("path")),
            _ => format!("read {}", s("path")),
        }),
        "list_dir" => Some(format!(
            "list {}",
            if s("path").is_empty() {
                ".".into()
            } else {
                s("path")
            }
        )),
        "find_files" => Some(format!("find files: {}", s("query"))),
        _ => None,
    }
}

pub(crate) async fn read_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = place::locate(ctx, place::text_arg(args, "path")?, Want::Existing)?;
    let text = place::read_text(&path).await?;
    let total = text.lines().count();
    let start = args
        .get("start_line")
        .and_then(Value::as_u64)
        .map_or(1, |n| usize::try_from(n).unwrap_or(usize::MAX))
        .max(1);
    if total == 0 {
        return Ok(Done::text(format!("{} is empty.", place::show(ctx, &path))));
    }
    if start > total {
        return Err(format!("the file has only {total} lines"));
    }

    let mut body = String::new();
    let mut last = start - 1;
    for (i, line) in text.lines().enumerate().skip(start - 1).take(READ_LINES) {
        if body.len() > RESULT_CHARS {
            break;
        }
        let shown: String = line.chars().take(400).collect();
        let _ = writeln!(body, "{:>5}| {shown}", i + 1);
        last = i + 1;
    }
    let mut out = format!(
        "{} — lines {start}-{last} of {total}\n{body}",
        place::show(ctx, &path)
    );
    if last < total {
        let _ = writeln!(
            out,
            "… {} more lines. Call read_file with start_line={} to continue.",
            total - last,
            last + 1
        );
    }
    Ok(Done::text(out))
}

pub(crate) async fn list_dir(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let path = place::locate(ctx, raw, Want::Existing)?;
    let mut dir = tokio::fs::read_dir(&path)
        .await
        .map_err(|e| format!("cannot list {raw}: {e}"))?;
    let mut names: Vec<(bool, String)> = Vec::new();
    while let Ok(Some(entry)) = dir.next_entry().await {
        let is_dir = tokio::fs::metadata(entry.path())
            .await
            .is_ok_and(|m| m.is_dir());
        names.push((is_dir, entry.file_name().to_string_lossy().into_owned()));
    }
    names.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()))
    });
    let total = names.len();
    let mut out = format!("{} — {total} entries\n", place::show(ctx, &path));
    for (is_dir, name) in names.iter().take(300) {
        out.push_str(name);
        out.push_str(if *is_dir { "/\n" } else { "\n" });
    }
    if total > 300 {
        let _ = writeln!(out, "… {} more not shown. Use find_files.", total - 300);
    }
    Ok(Done::text(out))
}

pub(crate) async fn find_files(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let words: Vec<String> = place::text_arg(args, "query")?
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let root = ctx.workspace.clone();
    let (found, complete) =
        tokio::task::spawn_blocking(move || filesystem::walk(&root, &words, 40))
            .await
            .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Ok(Done::text(
            "No file path contains all of those words. Try fewer or different words.".to_string(),
        ));
    }
    let mut out = String::new();
    for f in &found {
        out.push_str(&f.rel);
        out.push('\n');
    }
    if !complete {
        out.push_str("(the search stopped early; add a word to narrow it)\n");
    }
    Ok(Done::text(out))
}
