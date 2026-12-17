// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Proposals to change a file or create one. Nothing here writes to disk.

use std::fmt::Write as _;

use serde_json::{json, Value};

use crate::filesystem::Want;

use super::place;
use super::{tool, Done, ToolCtx};

/// Schemas for the tools in this file.
pub(crate) fn definitions() -> Vec<Value> {
    vec![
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
    ]
}

/// One line for the user, when the call proposes a file change.
pub(crate) fn summary(name: &str, args: &Value) -> Option<String> {
    let s = |key: &str| {
        args.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match name {
        "edit_file" => Some(format!("propose a change to {}", s("path"))),
        "create_file" => Some(format!("propose a new file {}", s("path"))),
        _ => None,
    }
}

pub(crate) async fn edit_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = place::locate(ctx, place::text_arg(args, "path")?, Want::Existing)?;
    let old = place::text_arg(args, "old_text")?;
    let fresh = args
        .get("new_text")
        .and_then(Value::as_str)
        .ok_or("missing 'new_text'")?;
    if old == fresh {
        return Err("old_text and new_text are the same; nothing would change".to_string());
    }
    let text = place::read_text(&path).await?;
    let name = place::show(ctx, &path);
    let proposed = |old: &str, fresh: &str| {
        Done {
        text: format!(
            "NOT APPLIED YET. The change to {name} is now waiting for the user to review it. The file on disk is unchanged, so a test run now would give the same result as before. Tell the user the change is ready for their review. Do not say it was applied or accepted."
        ),
        proposal: Some(json!({ "file": path, "old": old, "fresh": fresh })),
        exit: None,
    }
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
pub(crate) enum Shift {
    /// Put this in front of every line.
    Add(String),
    /// Take this off the front of every line that has it.
    Remove(String),
}

impl Shift {
    pub(crate) fn apply(&self, text: &str) -> String {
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
pub(crate) enum Loose {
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
pub(crate) fn find_ignoring_indent(text: &str, old: &str) -> Loose {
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
pub(crate) const CLOSE_ENOUGH: f64 = 0.7;

/// The place in `text` most like `old`, when nothing matches it: the line
/// most like the first line of `old`, with as many lines after it as `old`
/// has. `None` when no line is close, or several are equally close.
pub(crate) fn closest_lines(text: &str, old: &str) -> Option<(usize, String)> {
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
pub(crate) fn pairs(line: &str) -> Vec<(char, char)> {
    let chars: Vec<char> = line.chars().take(400).collect();
    let mut pairs: Vec<(char, char)> = chars.windows(2).map(|w| (w[0], w[1])).collect();
    pairs.sort_unstable();
    pairs
}

/// How alike two lines are, from 0 (nothing shared) to 1 (the same pairs):
/// twice the pairs they share over the pairs they have.
pub(crate) fn likeness(a: &[(char, char)], b: &[(char, char)]) -> f64 {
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

pub(crate) fn create_file(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let path = place::locate(ctx, place::text_arg(args, "path")?, Want::MayCreate)?;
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
            place::show(ctx, &path)
        ));
    }
    Ok(Done {
        text: format!(
            "NOT CREATED YET. The new file {} is now waiting for the user to review it. It does not exist on disk until they accept it. Tell the user it is ready for their review. Do not say it was created.",
            place::show(ctx, &path)
        ),
        proposal: Some(json!({ "file": path, "whole": content })),
        exit: None,
    })
}
