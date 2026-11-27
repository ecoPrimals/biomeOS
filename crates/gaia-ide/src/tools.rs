// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The tools Gaia can use while working in the IDE.
//!
//! | Tool             | What it does                             | Needs a click |
//! |------------------|------------------------------------------|---------------|
//! | `read_file`      | read part of a text file                 | no            |
//! | `list_dir`       | list a directory                         | no            |
//! | `find_files`     | find files by name                       | no            |
//! | `search_text`    | search file contents (ripgrep)           | no            |
//! | `edit_file`      | propose a change to an existing file     | no (proposal) |
//! | `create_file`    | propose a new file                       | no (proposal) |
//! | `run_command`    | run a shell command in the workspace     | **yes**       |
//! | `primal_methods` | list the primals, or one's methods       | no            |
//! | `primal_call`    | call one method on one primal            | **every time** |
//! | `ask_cursor`     | ask Cursor's cloud agent                 | **every time** |
//!
//! Nothing here writes to disk by itself. `edit_file` and `create_file` hand
//! a proposal to the editor, where the user accepts it or not. `run_command`
//! can change things, so the agent waits for the user before each one (or
//! until the user allows commands for the rest of the chat). Every path is
//! held inside the workspace roots (see `filesystem::resolve`).
//!
//! The last three reach past the workspace and live in `reach`. They are
//! offered only when the user switches them on, and each call needs its own
//! click. Squirrel, the organism's tool hub, is one of the primals: its
//! `tool.list` and `tool.execute` are how a tool that any primal registers
//! with it reaches Gaia here without this file learning about each one.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::filesystem::{self, Want};
use crate::reach;

/// Most lines one `read_file` call returns.
const READ_LINES: usize = 300;
/// Most characters any tool result may carry back to the model.
const RESULT_CHARS: usize = 12_000;
/// Longest a command may run.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest a search may run.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(20);

/// Where the agent is working.
pub struct ToolCtx {
    /// Directories the IDE may touch.
    pub roots: Vec<PathBuf>,
    /// The open workspace; relative paths start here.
    pub workspace: PathBuf,
    /// Squirrel's socket, when squirrel is running on this device and the
    /// user has switched the primals on. Squirrel knows where the others are.
    pub squirrel: Option<PathBuf>,
    /// Cursor's command-line agent, when it is installed on this device and
    /// the user has switched it on.
    pub cursor: Option<PathBuf>,
}

/// What a tool produced.
#[derive(Debug)]
pub struct Done {
    /// What the model is told.
    pub text: String,
    /// An edit for the editor to offer the user, when the tool proposed one.
    pub proposal: Option<Value>,
    /// The exit code, when the tool ran a command that ended by itself.
    pub exit: Option<i32>,
}

impl Done {
    pub(crate) const fn text(text: String) -> Self {
        Self {
            text,
            proposal: None,
            exit: None,
        }
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "callers build the properties in place"
)]
pub(crate) fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": { "type": "object", "properties": properties, "required": required },
        }
    })
}

/// The tool list in the form the model engine expects.
pub fn definitions() -> Vec<Value> {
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
        tool(
            "search_text",
            "Search inside files for text. Returns matching lines as path:line:text.",
            json!({
                "query": { "type": "string", "description": "Text to search for (matched literally unless regex is true)" },
                "path": { "type": "string", "description": "File or directory to search in (default: the workspace)" },
                "glob": { "type": "string", "description": "Optional. Only search files whose name matches this glob, e.g. '*.py'. Leave it out to search every file." },
                "regex": { "type": "boolean", "description": "Treat query as a regular expression" },
            }),
            &["query"],
        ),
        tool(
            "edit_file",
            "Propose a change to an existing file. old_text must be copied exactly from the file and appear only once in it. The user reviews the change before it is applied.",
            json!({
                "path": { "type": "string", "description": "File path, relative to the workspace" },
                "old_text": { "type": "string", "description": "The exact existing text to replace" },
                "new_text": { "type": "string", "description": "The text to put in its place" },
            }),
            &["path", "old_text", "new_text"],
        ),
        tool(
            "create_file",
            "Propose a new file with the given content. The user reviews it before it is created.",
            json!({
                "path": { "type": "string", "description": "File path, relative to the workspace" },
                "content": { "type": "string", "description": "The whole content of the new file" },
            }),
            &["path", "content"],
        ),
        tool(
            "run_command",
            "Run a shell command in the workspace (builds, tests, git). The user must allow each command. Do not use it to read or search files.",
            json!({ "command": { "type": "string", "description": "A bash command line" } }),
            &["command"],
        ),
    ]
}

/// Every tool offered where the agent is working.
pub fn offered(ctx: &ToolCtx) -> Vec<Value> {
    let mut tools = definitions();
    tools.extend(reach::definitions(
        ctx.squirrel.is_some(),
        ctx.cursor.is_some(),
    ));
    tools
}

/// Whether the user must allow a call before it runs.
pub fn needs_approval(name: &str) -> bool {
    name == "run_command" || reach::once_only(name)
}

/// Whether a call must be allowed one at a time: the user cannot allow this
/// tool for the rest of a chat.
pub fn once_only(name: &str) -> bool {
    reach::once_only(name)
}

/// What the user should know before allowing this call, if anything.
pub fn warning(name: &str, args: &Value) -> Option<String> {
    reach::warning(name, args)
}

/// Check a call that needs the user's permission before asking for it, so
/// the user is never asked to allow something that cannot run.
pub async fn precheck(ctx: &ToolCtx, name: &str, args: &Value) -> Result<(), String> {
    match name {
        "run_command" => text_arg(args, "command").map(|_| ()),
        other if reach::owns(other) => reach::precheck(ctx, other, args).await,
        _ => Ok(()),
    }
}

/// One line describing a call, for the user.
pub fn summary(name: &str, args: &Value) -> String {
    if reach::owns(name) {
        return reach::summary(name, args);
    }
    let s = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match name {
        "read_file" => match args.get("start_line").and_then(Value::as_u64) {
            Some(n) if n > 1 => format!("read {} from line {n}", s("path")),
            _ => format!("read {}", s("path")),
        },
        "list_dir" => format!(
            "list {}",
            if s("path").is_empty() {
                ".".into()
            } else {
                s("path")
            }
        ),
        "find_files" => format!("find files: {}", s("query")),
        "search_text" => {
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
            format!("search “{}”{place}{glob}", s("query"))
        }
        "edit_file" => format!("propose a change to {}", s("path")),
        "create_file" => format!("propose a new file {}", s("path")),
        "run_command" => s("command"),
        other => other.to_string(),
    }
}

/// Run one tool.
pub async fn run(ctx: &ToolCtx, name: &str, args: &Value) -> Result<Done, String> {
    match name {
        "read_file" => read_file(ctx, args).await,
        "list_dir" => list_dir(ctx, args).await,
        "find_files" => find_files(ctx, args).await,
        "search_text" => search_text(ctx, args).await,
        "edit_file" => edit_file(ctx, args).await,
        "create_file" => create_file(ctx, args),
        "run_command" => run_command(ctx, args).await,
        "primal_methods" | "primal_call" if ctx.squirrel.is_some() => {
            reach::run(ctx, name, args).await
        }
        "ask_cursor" if ctx.cursor.is_some() => reach::run(ctx, name, args).await,
        other => {
            let names: Vec<String> = offered(ctx)
                .iter()
                .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
                .collect();
            Err(format!(
                "There is no tool named '{other}'. The tools are: {}.",
                names.join(", ")
            ))
        }
    }
}

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("missing '{key}'"))
}

/// Resolve a path the model gave, relative to the workspace when not absolute.
fn locate(ctx: &ToolCtx, raw: &str, want: Want) -> Result<PathBuf, String> {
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
fn show(ctx: &ToolCtx, path: &Path) -> String {
    match path.strip_prefix(&ctx.workspace) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".to_string(),
        Ok(rel) => rel.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

async fn read_text(path: &Path) -> Result<String, String> {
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

async fn read_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = locate(ctx, text_arg(args, "path")?, Want::Existing)?;
    let text = read_text(&path).await?;
    let total = text.lines().count();
    let start = args
        .get("start_line")
        .and_then(Value::as_u64)
        .map_or(1, |n| usize::try_from(n).unwrap_or(usize::MAX))
        .max(1);
    if total == 0 {
        return Ok(Done::text(format!("{} is empty.", show(ctx, &path))));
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
        show(ctx, &path)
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

async fn list_dir(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let raw = args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let path = locate(ctx, raw, Want::Existing)?;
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
    let mut out = format!("{} — {total} entries\n", show(ctx, &path));
    for (is_dir, name) in names.iter().take(300) {
        out.push_str(name);
        out.push_str(if *is_dir { "/\n" } else { "\n" });
    }
    if total > 300 {
        let _ = writeln!(out, "… {} more not shown. Use find_files.", total - 300);
    }
    Ok(Done::text(out))
}

async fn find_files(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let words: Vec<String> = text_arg(args, "query")?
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
        .then(|| clip(err.trim(), 600, 0));
    Ok(Grep { lines, trouble })
}

async fn search_text(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    /// Most matching lines returned.
    const SHOWN: usize = 100;

    let query = text_arg(args, "query")?;
    let place = match args
        .get("path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => show(ctx, &locate(ctx, raw, Want::Existing)?),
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
        let mut text = clip(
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
                clip(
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

async fn edit_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = locate(ctx, text_arg(args, "path")?, Want::Existing)?;
    let old = text_arg(args, "old_text")?;
    let fresh = args
        .get("new_text")
        .and_then(Value::as_str)
        .ok_or("missing 'new_text'")?;
    if old == fresh {
        return Err("old_text and new_text are the same; nothing would change".to_string());
    }
    let text = read_text(&path).await?;
    let name = show(ctx, &path);
    let proposed = |old: &str, fresh: &str| Done {
        text: format!(
            "NOT APPLIED YET. The change to {name} is now waiting for the user to review it. The file on disk is unchanged, so a test run now would give the same result as before. Tell the user the change is ready for their review. Do not say it was applied or accepted."
        ),
        proposal: Some(json!({ "file": path, "old": old, "fresh": fresh })),
        exit: None,
    };

    match text.matches(old).count() {
        1 => return Ok(proposed(old, fresh)),
        0 => {}
        n => {
            return Err(format!(
                "old_text appears {n} times in {name}. Include more of the surrounding lines so it matches one place."
            ));
        }
    }
    // Not there character for character. Models often get the indentation
    // wrong while the lines themselves are right; find them that way.
    match find_ignoring_indent(&text, old) {
        Loose::One { found, shift } => {
            // Move the new text the same way, unless it already sits where
            // the file's lines do (the model got only the old text wrong).
            let first_indent = |text: &str| {
                text.lines()
                    .find(|line| !line.trim().is_empty())
                    .map(|line| indent_of(line).to_string())
            };
            let fresh = if first_indent(fresh) == first_indent(&found) {
                fresh.trim_matches('\n').to_string()
            } else {
                shift.apply(fresh.trim_matches('\n'))
            };
            if found == fresh {
                return Err(
                    "that would change nothing: the file already reads that way".to_string()
                );
            }
            Ok(proposed(&found, &fresh))
        }
        Loose::Many(n) => Err(format!(
            "old_text matches {n} places in {name}. Include more of the surrounding lines so it matches one place."
        )),
        Loose::None(near) => {
            let mut why = format!("old_text was not found in {name}.");
            match near {
                Some((line, lines)) => {
                    let _ = write!(
                        why,
                        " Its first line is at line {line}, but the lines after it differ. The file reads:\n{lines}\nCopy old_text from these lines exactly."
                    );
                }
                None => match closest_lines(&text, old) {
                    // The usual cause: one character differs, such as the
                    // kind of quote. Show the model the file's own lines.
                    Some((line, lines)) => {
                        let _ = write!(
                            why,
                            " The closest text in the file is at line {line}, and it is not the same as your old_text (compare quotes, spacing and names):\n{lines}\nCopy old_text from these lines exactly."
                        );
                    }
                    None => {
                        why.push_str(
                            " Read the file and copy the lines you want to replace exactly.",
                        );
                    }
                },
            }
            Err(why)
        }
    }
}

/// How to move new text so its indentation fits the place it goes.
#[derive(Debug, PartialEq, Eq)]
enum Shift {
    /// Put this in front of every line.
    Add(String),
    /// Take this off the front of every line that has it.
    Remove(String),
}

impl Shift {
    fn apply(&self, text: &str) -> String {
        let moved: Vec<String> = text
            .split('\n')
            .map(|line| match self {
                _ if line.trim().is_empty() => line.to_string(),
                Self::Add(indent) => format!("{indent}{line}"),
                Self::Remove(indent) => line
                    .strip_prefix(indent.as_str())
                    .unwrap_or(line)
                    .to_string(),
            })
            .collect();
        moved.join("\n")
    }
}

/// What a search that ignores indentation found.
#[derive(Debug, PartialEq, Eq)]
enum Loose {
    /// One place: the file's own text there, and how the new text must move.
    One { found: String, shift: Shift },
    /// More than one place.
    Many(usize),
    /// Nowhere. When the first line alone is in the file once, its line
    /// number and the lines that follow it, to copy from.
    None(Option<(usize, String)>),
}

fn indent_of(line: &str) -> &str {
    line.get(..line.len() - line.trim_start().len())
        .unwrap_or("")
}

/// Find `old` in `text` comparing lines without their leading and trailing
/// whitespace.
fn find_ignoring_indent(text: &str, old: &str) -> Loose {
    let file: Vec<&str> = text.lines().collect();
    let wanted: Vec<&str> = old.trim_matches('\n').lines().collect();
    let Some(first) = wanted.iter().position(|line| !line.trim().is_empty()) else {
        return Loose::None(None);
    };
    if wanted.len() > file.len() {
        return Loose::None(None);
    }

    let starts: Vec<usize> = (0..=file.len() - wanted.len())
        .filter(|&at| {
            wanted.iter().enumerate().all(|(i, line)| {
                file.get(at + i)
                    .is_some_and(|have| have.trim() == line.trim())
            })
        })
        .collect();

    match starts.as_slice() {
        [at] => {
            let found = file.get(*at..at + wanted.len()).unwrap_or(&[]).join("\n");
            let theirs = wanted.get(first).map_or("", |line| indent_of(line));
            let ours = file.get(at + first).map_or("", |line| indent_of(line));
            let shift = ours.strip_prefix(theirs).map_or_else(
                || Shift::Remove(theirs.strip_prefix(ours).unwrap_or("").to_string()),
                |extra| Shift::Add(extra.to_string()),
            );
            Loose::One { found, shift }
        }
        [] => {
            let opening = wanted.get(first).map_or("", |line| line.trim());
            let places: Vec<usize> = file
                .iter()
                .enumerate()
                .filter(|(_, line)| line.trim() == opening)
                .map(|(i, _)| i)
                .collect();
            match places.as_slice() {
                [at] => {
                    let shown = file
                        .iter()
                        .skip(*at)
                        .take((wanted.len() - first).clamp(3, 40))
                        .copied()
                        .collect::<Vec<_>>()
                        .join("\n");
                    Loose::None(Some((at + 1, shown)))
                }
                _ => Loose::None(None),
            }
        }
        many => Loose::Many(many.len()),
    }
}

/// How alike two lines must be for one to be offered as "the closest".
const CLOSE_ENOUGH: f64 = 0.7;

/// The place in `text` most like `old`, when nothing matches it: the line
/// most like the first line of `old`, with as many lines after it as `old`
/// has. `None` when no line is close, or several are equally close.
fn closest_lines(text: &str, old: &str) -> Option<(usize, String)> {
    let wanted: Vec<&str> = old.trim_matches('\n').lines().collect();
    let first = wanted.iter().position(|line| !line.trim().is_empty())?;
    let opening = pairs(wanted.get(first)?.trim());
    if opening.len() < 4 {
        return None;
    }
    let file: Vec<&str> = text.lines().collect();
    let mut best: Option<(usize, f64)> = None;
    let mut tied = false;
    for (at, line) in file.iter().enumerate() {
        let score = likeness(&opening, &pairs(line.trim()));
        if score < CLOSE_ENOUGH {
            continue;
        }
        match best {
            Some((_, top)) if score < top => {}
            Some((_, top)) if (score - top).abs() < f64::EPSILON => tied = true,
            _ => {
                best = Some((at, score));
                tied = false;
            }
        }
    }
    let (at, _) = best.filter(|_| !tied)?;
    let shown = file
        .iter()
        .skip(at)
        .take((wanted.len() - first).clamp(1, 40))
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    Some((at + 1, shown))
}

/// The pairs of neighbouring characters in a line, sorted.
fn pairs(line: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = line.chars().take(400).collect();
    let mut pairs: Vec<(char, char)> = chars.windows(2).map(|w| (w[0], w[1])).collect();
    pairs.sort_unstable();
    pairs
}

/// How alike two lines are, from 0 (nothing shared) to 1 (the same pairs):
/// twice the pairs they share over the pairs they have.
fn likeness(a: &[(char, char)], b: &[(char, char)]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let (mut i, mut j, mut shared) = (0, 0, 0_u32);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        match x.cmp(y) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                shared += 1;
                i += 1;
                j += 1;
            }
        }
    }
    let total = u32::try_from(a.len() + b.len()).unwrap_or(u32::MAX);
    f64::from(2 * shared) / f64::from(total)
}

fn create_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = locate(ctx, text_arg(args, "path")?, Want::MayCreate)?;
    let content = args
        .get("content")
        .and_then(Value::as_str)
        .ok_or("missing 'content'")?;
    if content.trim().is_empty() {
        return Err("content is empty. Give the whole content of the new file.".to_string());
    }
    if path.exists() {
        return Err(format!(
            "{} already exists. Use edit_file to change it.",
            show(ctx, &path)
        ));
    }
    Ok(Done {
        text: format!(
            "NOT CREATED YET. The new file {} is now waiting for the user to review it. It does not exist on disk until they accept it. Tell the user it is ready for their review. Do not say it was created.",
            show(ctx, &path)
        ),
        proposal: Some(json!({ "file": path, "whole": content })),
        exit: None,
    })
}

async fn run_command(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let command = text_arg(args, "command")?;
    let mut cmd = tokio::process::Command::new("bash");
    cmd.arg("-c")
        .arg(command)
        .current_dir(&ctx.workspace)
        .env("GAIA_IDE_AGENT", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // Its own process group, so a timeout or a stop ends everything it started.
    #[cfg(unix)]
    cmd.process_group(0);

    let child = cmd.spawn().map_err(|e| format!("cannot start bash: {e}"))?;
    // From here on, leaving early (a timeout, or the user pressing stop, which
    // drops this future) ends the whole group.
    let mut group = GroupGuard(child.id());

    let out = match tokio::time::timeout(COMMAND_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => {
            return Err(format!(
                "The command was stopped after {} seconds without finishing.",
                COMMAND_TIMEOUT.as_secs()
            ));
        }
    };
    // It finished by itself. Anything it left running in the background on
    // purpose is not ours to end.
    group.0 = None;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let code = out
        .status
        .code()
        .map_or_else(|| "none (ended by a signal)".to_string(), |c| c.to_string());
    let mut text = format!("exit code: {code}\n");
    if !stdout.trim().is_empty() {
        let _ = writeln!(
            text,
            "--- output ---\n{}",
            clip(stdout.trim_end(), 4000, 5000)
        );
    }
    if !stderr.trim().is_empty() {
        let _ = writeln!(
            text,
            "--- errors ---\n{}",
            clip(stderr.trim_end(), 1000, 2000)
        );
    }
    if stdout.trim().is_empty() && stderr.trim().is_empty() {
        text.push_str("(no output)\n");
    }
    Ok(Done {
        text,
        proposal: None,
        exit: out.status.code(),
    })
}

/// Ends a command's whole process group when dropped, unless disarmed.
pub(crate) struct GroupGuard(pub(crate) Option<u32>);

impl Drop for GroupGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.0 {
            // The group id is the pid of its leader; a negative id names the group.
            let _ = std::process::Command::new("kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> (Self, ToolCtx) {
            let dir = std::env::temp_dir().join(format!(
                "gaia-ide-tools-{tag}-{}-{}",
                std::process::id(),
                crate::guard::new_token().get(..8).unwrap_or("x")
            ));
            std::fs::create_dir_all(dir.join("ws/src")).unwrap();
            std::fs::create_dir_all(dir.join("outside")).unwrap();
            std::fs::write(
                dir.join("ws/src/lib.rs"),
                "fn a() {}\nfn b() {}\nfn a2() {}\n",
            )
            .unwrap();
            std::fs::write(dir.join("outside/secret.txt"), "no").unwrap();
            let dir = dir.canonicalize().unwrap();
            let ctx = ToolCtx {
                roots: vec![dir.join("ws")],
                workspace: dir.join("ws"),
                squirrel: None,
                cursor: None,
            };
            (Self(dir), ctx)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn read_numbers_lines_and_continues() {
        let (_s, ctx) = Scratch::new("read");
        let got = run(&ctx, "read_file", &json!({ "path": "src/lib.rs" }))
            .await
            .unwrap();
        assert!(
            got.text.starts_with("src/lib.rs — lines 1-3 of 3\n"),
            "{}",
            got.text
        );
        assert!(got.text.contains("    2| fn b() {}"));
        let got = run(
            &ctx,
            "read_file",
            &json!({ "path": "src/lib.rs", "start_line": 3 }),
        )
        .await
        .unwrap();
        assert!(got.text.contains("lines 3-3 of 3"));
        assert!(!got.text.contains("fn b"));
        let err = run(&ctx, "read_file", &json!({ "path": "src/nope.rs" }))
            .await
            .unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[tokio::test]
    async fn paths_outside_the_workspace_are_refused() {
        let (s, ctx) = Scratch::new("out");
        for path in ["../outside/secret.txt", "/etc/passwd"] {
            let err = run(&ctx, "read_file", &json!({ "path": path }))
                .await
                .unwrap_err();
            assert!(err.contains("outside the workspace roots"), "{path}: {err}");
        }
        let abs = s.0.join("outside/new.txt").display().to_string();
        let err = run(&ctx, "create_file", &json!({ "path": abs, "content": "x" }))
            .await
            .unwrap_err();
        assert!(err.contains("outside the workspace roots"), "{err}");
        assert!(!s.0.join("outside/new.txt").exists());
        let err = run(
            &ctx,
            "search_text",
            &json!({ "query": "no", "path": "../outside" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("outside the workspace roots"), "{err}");
    }

    #[tokio::test]
    async fn edit_is_a_proposal_and_must_match_once() {
        let (s, ctx) = Scratch::new("edit");
        let ok = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/lib.rs", "old_text": "fn b() {}", "new_text": "fn b() { 1 }" }),
        )
        .await
        .unwrap();
        let proposal = ok.proposal.unwrap();
        assert_eq!(proposal["old"], "fn b() {}");
        assert_eq!(proposal["fresh"], "fn b() { 1 }");
        // Nothing was written.
        let on_disk = std::fs::read_to_string(s.0.join("ws/src/lib.rs")).unwrap();
        assert!(on_disk.contains("fn b() {}\n"));

        let twice = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/lib.rs", "old_text": "fn a", "new_text": "fn z" }),
        )
        .await
        .unwrap_err();
        assert!(twice.contains("appears 2 times"), "{twice}");
        let missing = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/lib.rs", "old_text": "fn nope()", "new_text": "x" }),
        )
        .await
        .unwrap_err();
        assert!(missing.contains("was not found"), "{missing}");
    }

    #[test]
    fn lines_are_found_whatever_their_indentation() {
        let file = "class Cart:\n    def subtotal(self):\n        total = 0\n        for item in self.items:\n            total += item[\"price\"]\n        return total\n\n    def total(self):\n        return 1\n";
        // The model dropped the method's indentation.
        let old = "def subtotal(self):\n    total = 0\n    for item in self.items:\n        total += item[\"price\"]\n    return total";
        let Loose::One { found, shift } = find_ignoring_indent(file, old) else {
            panic!("not found");
        };
        assert_eq!(
            found,
            "    def subtotal(self):\n        total = 0\n        for item in self.items:\n            total += item[\"price\"]\n        return total"
        );
        assert_eq!(shift, Shift::Add("    ".to_string()));
        assert_eq!(
            shift.apply("def subtotal(self):\n    return sum(i[\"price\"] * i[\"qty\"] for i in self.items)\n\n# done"),
            "    def subtotal(self):\n        return sum(i[\"price\"] * i[\"qty\"] for i in self.items)\n\n    # done"
        );

        // The model added indentation that is not there.
        let Loose::One { found, shift } =
            find_ignoring_indent("a = 1\nb = 2\n", "    a = 1\n    b = 2")
        else {
            panic!("not found");
        };
        assert_eq!(found, "a = 1\nb = 2");
        assert_eq!(
            shift.apply("    a = 1\n    b = 3\n        c = 4"),
            "a = 1\nb = 3\n    c = 4"
        );

        // Two places are still two places.
        assert_eq!(
            find_ignoring_indent("  x = 1\ny\n    x = 1\n", "x = 1"),
            Loose::Many(2)
        );
        // The first line is right and the rest is not: show what is really there.
        let near =
            find_ignoring_indent(file, "def subtotal(self):\n    total = 1\n    return total");
        assert_eq!(
            near,
            Loose::None(Some((
                2,
                "    def subtotal(self):\n        total = 0\n        for item in self.items:"
                    .to_string()
            )))
        );
        assert_eq!(
            find_ignoring_indent(file, "def nothing():"),
            Loose::None(None)
        );
        assert_eq!(find_ignoring_indent(file, "\n  \n"), Loose::None(None));
        assert_eq!(
            find_ignoring_indent("one\n", "one\ntwo\nthree"),
            Loose::None(None)
        );
    }

    #[tokio::test]
    async fn an_edit_with_the_wrong_indentation_still_lands() {
        let (s, ctx) = Scratch::new("indent");
        std::fs::write(
            s.0.join("ws/src/cart.py"),
            "class Cart:\n    def subtotal(self):\n        return 0\n",
        )
        .unwrap();
        let ok = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "def subtotal(self):\n    return 0", "new_text": "def subtotal(self):\n    return 1" }),
        )
        .await
        .unwrap();
        let proposal = ok.proposal.unwrap();
        assert_eq!(proposal["old"], "    def subtotal(self):\n        return 0");
        assert_eq!(
            proposal["fresh"],
            "    def subtotal(self):\n        return 1"
        );

        let same = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "def subtotal(self):\n    return 0", "new_text": "    def subtotal(self):\n        return 0" }),
        )
        .await;
        // Old text dedented, new text indented as the file is: the new text is
        // left where it is, and here that makes it no change at all.
        assert!(same.unwrap_err().contains("change nothing"));
        let mixed = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "def subtotal(self):\n    return 0", "new_text": "    def subtotal(self):\n        return 2" }),
        )
        .await
        .unwrap();
        assert_eq!(
            mixed.proposal.unwrap()["fresh"],
            "    def subtotal(self):\n        return 2"
        );

        let near = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "def subtotal(self):\n    return 5", "new_text": "x" }),
        )
        .await
        .unwrap_err();
        assert!(near.contains("first line is at line 2"), "{near}");
        assert!(near.contains("        return 0"), "{near}");
    }

    /// A model that writes the other kind of quote is shown the file's line,
    /// not told only to "copy exactly" (the 14b coder went round on this
    /// until it was stopped).
    #[tokio::test]
    async fn an_edit_that_is_one_character_off_is_shown_the_closest_line() {
        let (s, ctx) = Scratch::new("closest");
        std::fs::write(
            s.0.join("ws/src/cart.py"),
            "def subtotal(items):\n    total = 0\n    for item in items:\n        total += item[\"price\"]\n    return total\n",
        )
        .unwrap();
        let off = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "total += item['price']", "new_text": "total += item['price'] * item['qty']" }),
        )
        .await
        .unwrap_err();
        assert!(
            off.contains("closest text in the file is at line 4"),
            "{off}"
        );
        assert!(off.contains("        total += item[\"price\"]"), "{off}");

        // Nothing like it anywhere: no line is offered.
        let nowhere = run(
            &ctx,
            "edit_file",
            &json!({ "path": "src/cart.py", "old_text": "import numpy as np", "new_text": "x" }),
        )
        .await
        .unwrap_err();
        assert!(nowhere.contains("Read the file"), "{nowhere}");
        assert!(!nowhere.contains("closest"), "{nowhere}");
    }

    #[test]
    fn likeness_is_one_for_the_same_line_and_low_for_another() {
        let a = pairs("total += item[\"price\"]");
        assert!((likeness(&a, &a) - 1.0).abs() < f64::EPSILON);
        assert!(likeness(&a, &pairs("total += item['price']")) >= CLOSE_ENOUGH);
        assert!(likeness(&a, &pairs("return round(x, 2)")) < 0.3);
        assert!(likeness(&a, &[]).abs() < f64::EPSILON);
        // Two lines equally close: neither is offered.
        assert_eq!(
            closest_lines("x = a['k']\nx = a['k']\n", "x = a[\"k\"]"),
            None
        );
    }

    #[tokio::test]
    async fn create_proposes_and_refuses_existing() {
        let (s, ctx) = Scratch::new("create");
        let ok = run(
            &ctx,
            "create_file",
            &json!({ "path": "src/new.rs", "content": "// hi\n" }),
        )
        .await
        .unwrap();
        assert_eq!(ok.proposal.unwrap()["whole"], "// hi\n");
        assert!(!s.0.join("ws/src/new.rs").exists());
        let err = run(
            &ctx,
            "create_file",
            &json!({ "path": "src/lib.rs", "content": "x" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("already exists"), "{err}");
        let err = run(
            &ctx,
            "create_file",
            &json!({ "path": "src/empty.rs", "content": " \n" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("content is empty"), "{err}");
    }

    #[tokio::test]
    async fn command_runs_in_the_workspace_and_reports_exit() {
        let (_s, ctx) = Scratch::new("cmd");
        let got = run(
            &ctx,
            "run_command",
            &json!({ "command": "ls src; echo oops >&2; exit 3" }),
        )
        .await
        .unwrap();
        assert!(got.text.starts_with("exit code: 3\n"), "{}", got.text);
        assert_eq!(got.exit, Some(3));
        assert!(got.text.contains("lib.rs"));
        assert!(got.text.contains("--- errors ---\noops"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stopping_a_command_ends_what_it_started() {
        let (s, ctx) = Scratch::new("stop");
        let mark = s.0.join("ws/still-here");
        // A child of the command that would write a file two seconds from now.
        let command = format!("(sleep 2; touch '{}') & sleep 30", mark.display());
        let args = json!({ "command": command });
        let stopped =
            tokio::time::timeout(Duration::from_millis(400), run(&ctx, "run_command", &args)).await;
        assert!(
            stopped.is_err(),
            "the command should still have been running"
        );
        tokio::time::sleep(Duration::from_millis(2600)).await;
        assert!(!mark.exists(), "the command's child outlived the stop");
    }

    #[tokio::test]
    async fn find_list_and_search_work() {
        let (_s, ctx) = Scratch::new("find");
        let found = run(&ctx, "find_files", &json!({ "query": "lib" }))
            .await
            .unwrap();
        assert_eq!(found.text.trim(), "src/lib.rs");
        assert_eq!(top_level(&ctx.workspace).await, "src/");
        assert!(project_notes(&ctx.workspace).await.is_none());
        std::fs::write(
            ctx.workspace.join("README.md"),
            "# shop\n\nRun `make test`.\n",
        )
        .unwrap();
        let (name, text) = project_notes(&ctx.workspace).await.unwrap();
        assert_eq!(
            (name.as_str(), text.as_str()),
            ("README.md", "# shop\n\nRun `make test`.")
        );
        std::fs::remove_file(ctx.workspace.join("README.md")).unwrap();
        let listed = run(&ctx, "list_dir", &json!({})).await.unwrap();
        assert!(
            listed.text.starts_with(". — 1 entries\nsrc/\n"),
            "{}",
            listed.text
        );
        match run(&ctx, "search_text", &json!({ "query": "fn b" })).await {
            Ok(hit) => {
                assert_eq!(hit.text, "src/lib.rs:2:fn b() {}");
                // A description instead of a quote still leads somewhere.
                let vague = run(&ctx, "search_text", &json!({ "query": "lib src" }))
                    .await
                    .unwrap();
                assert!(
                    vague.text.starts_with("No line contains that exact text."),
                    "{}",
                    vague.text
                );
                assert!(
                    vague
                        .text
                        .contains("Files with those words in their path:\nsrc/lib.rs"),
                    "{}",
                    vague.text
                );
                let loose = run(&ctx, "search_text", &json!({ "query": "nothing a2()" }))
                    .await
                    .unwrap();
                assert!(
                    loose
                        .text
                        .contains("Lines containing one of the words:\nsrc/lib.rs:3:fn a2() {}"),
                    "{}",
                    loose.text
                );
                let none = run(&ctx, "search_text", &json!({ "query": "zzzz" }))
                    .await
                    .unwrap();
                assert_eq!(none.text, "No line contains that exact text.");
                let single = run(
                    &ctx,
                    "search_text",
                    &json!({ "query": "a2", "path": "src/lib.rs" }),
                )
                .await
                .unwrap();
                assert_eq!(single.text, "src/lib.rs:3:fn a2() {}");
            }
            // A machine without ripgrep says so plainly.
            Err(why) => assert!(why.contains("ripgrep"), "{why}"),
        }
    }

    #[tokio::test]
    async fn unknown_and_hidden_tools_are_named() {
        let (_s, ctx) = Scratch::new("unknown");
        let err = run(&ctx, "delete_everything", &json!({}))
            .await
            .unwrap_err();
        assert!(err.contains("no tool named 'delete_everything'"), "{err}");
        assert!(err.contains("read_file"));
        // The primals' tools are not there when the primals are switched off.
        let err = run(
            &ctx,
            "primal_call",
            &json!({ "primal": "beardog", "method": "health.check" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("no tool named"), "{err}");
        assert!(!err.contains("primal_methods"), "{err}");
        assert_eq!(definitions().len(), 7);
        assert_eq!(offered(&ctx).len(), 7);
    }

    #[test]
    fn what_can_change_things_needs_a_click() {
        assert!(needs_approval("run_command"));
        for name in [
            "read_file",
            "list_dir",
            "find_files",
            "search_text",
            "edit_file",
            "create_file",
            "primal_methods",
        ] {
            assert!(!needs_approval(name), "{name}");
        }
    }

    #[test]
    fn clip_keeps_both_ends() {
        let long: String = "a".repeat(50) + &"b".repeat(50);
        let cut = clip(&long, 10, 5);
        assert!(cut.starts_with("aaaaaaaaaa\n… (85 characters cut) …\nbbbbb"));
        assert_eq!(clip("short", 10, 5), "short");
    }
}
