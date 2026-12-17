// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Searching file contents with ripgrep.

use std::fmt::Write as _;
use std::process::Stdio;

use serde_json::{json, Value};

use crate::filesystem::{self, Want};

use super::place::{self, RESULT_CHARS, SEARCH_TIMEOUT};
use super::{tool, Done, ToolCtx};

/// The schema for `search_text`.
pub(crate) fn definitions() -> Vec<Value> {
    vec![tool(
        "search_text",
        "Search inside files for text. Returns matching lines as path:line:text.",
        json!({
            "query": { "type": "string", "description": "Text to search for (matched literally unless regex is true)" },
            "path": { "type": "string", "description": "File or directory to search in (default: the workspace)" },
            "glob": { "type": "string", "description": "Optional. Only search files whose name matches this glob, e.g. '*.py'. Leave it out to search every file." },
            "regex": { "type": "boolean", "description": "Treat query as a regular expression" },
        }),
        &["query"],
    )]
}

/// One line for the user, when the call is a search.
pub(crate) fn summary(name: &str, args: &Value) -> Option<String> {
    if name != "search_text" {
        return None;
    }
    let s = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let place = if s("path").is_empty() {
        String::new()
    } else {
        format!(" in {}", s("path"))
    };
    let glob = if s("glob").is_empty() {
        String::new()
    } else {
        format!(" ({})", s("glob"))
    };
    Some(format!("search “{}”{place}{glob}", s("query")))
}

/// What one ripgrep run found.
struct Grep {
    /// Matching lines, as `path:line:text`.
    lines: Vec<String>,
    /// What ripgrep said went wrong, when it found nothing because of an error.
    trouble: Option<String>,
}

/// Run ripgrep in the workspace for lines matching any of `patterns`.
async fn grep(
    ctx: &ToolCtx,
    patterns: &[&str],
    literal: bool,
    glob: Option<&str>,
    place: &str,
    per_file: usize,
) -> Result<Grep, String> {
    let mut cmd = tokio::process::Command::new("rg");
    cmd.args([
        "--line-number",
        "--no-heading",
        "--with-filename",
        "--color=never",
        "--smart-case",
        "--max-columns=240",
        "--max-columns-preview",
        "--max-filesize=2M",
    ]);
    cmd.arg(format!("--max-count={per_file}"));
    if literal {
        cmd.arg("--fixed-strings");
    }
    if let Some(glob) = glob {
        cmd.arg("--glob").arg(glob);
    }
    for pattern in patterns {
        cmd.arg("-e").arg(pattern);
    }
    cmd.arg("--").arg(place);
    cmd.current_dir(&ctx.workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "search needs ripgrep (the rg command), which is not installed on this device"
                .to_string()
        } else {
            format!("cannot start the search: {e}")
        }
    })?;
    let out = tokio::time::timeout(SEARCH_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| "the search took too long; give a path or a glob to narrow it".to_string())?
        .map_err(|e| e.to_string())?;

    let lines: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| line.strip_prefix("./").unwrap_or(line).to_string())
        .collect();
    let err = String::from_utf8_lossy(&out.stderr);
    // ripgrep exits 1 for "nothing found" and 2 for a real problem.
    let trouble = (lines.is_empty() && out.status.code() != Some(1) && !err.trim().is_empty())
        .then(|| place::clip(err.trim(), 600, 0));
    Ok(Grep { lines, trouble })
}

pub(crate) async fn search_text(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    /// Most matching lines returned.
    const SHOWN: usize = 100;

    let query = place::text_arg(args, "query")?;
    let place = match args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => place::show(ctx, &place::locate(ctx, raw, Want::Existing)?),
        None => ".".to_string(),
    };
    let glob = args
        .get("glob")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let literal = !args.get("regex").and_then(Value::as_bool).unwrap_or(false);

    let found = grep(ctx, &[query], literal, glob, &place, 8).await?;
    if let Some(trouble) = found.trouble {
        return Err(trouble);
    }
    if !found.lines.is_empty() {
        let mut text = place::clip(
            &found
                .lines
                .iter()
                .take(SHOWN)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n"),
            RESULT_CHARS,
            0,
        );
        if found.lines.len() > SHOWN {
            let _ = write!(
                text,
                "\n… {} more matching lines not shown. Narrow the query, or give a path or glob.",
                found.lines.len() - SHOWN
            );
        }
        return Ok(Done::text(text));
    }

    // Nothing has that exact text. A query of several words is usually a
    // description rather than a quote, so say what does exist: lines with any
    // of the words, and files named after them.
    let mut text = "No line contains that exact text.".to_string();
    let words: Vec<&str> = query
        .split_whitespace()
        .filter(|w| w.chars().count() >= 3)
        .collect();
    if literal && query.split_whitespace().count() > 1 && !words.is_empty() {
        let loose = grep(ctx, &words, true, glob, &place, 3).await?;
        if !loose.lines.is_empty() {
            let _ = write!(
                text,
                "\nLines containing one of the words:\n{}",
                place::clip(
                    &loose
                        .lines
                        .iter()
                        .take(30)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join("\n"),
                    4000,
                    0
                )
            );
        }
    }
    let lowered: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let root = ctx.workspace.clone();
    let (named, _) = tokio::task::spawn_blocking(move || filesystem::walk(&root, &lowered, 10))
        .await
        .map_err(|e| e.to_string())?;
    if !named.is_empty() {
        let names: Vec<&str> = named.iter().map(|f| f.rel.as_str()).collect();
        let _ = write!(
            text,
            "\nFiles with those words in their path:\n{}",
            names.join("\n")
        );
    }
    Ok(Done::text(text))
}
