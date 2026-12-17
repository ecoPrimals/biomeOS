// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The tools Gaia can use while working in the IDE.
//!
//! Each tool lives in its own file and registers its schema from there. This
//! module is the registry: which tools are offered, which ones wait for a
//! click, and the dispatch into the file that does the work.
//!
//! | Tool             | What it does                             | Needs a click |
//! |------------------|------------------------------------------|---------------|
//! | `read`           | read a file through squirrel mcp         | no            |
//! | `glob`           | find paths through squirrel mcp          | no            |
//! | `grep`           | search contents through squirrel mcp     | no            |
//! | `read_file`      | read part of a text file, when the hub is absent | no     |
//! | `list_dir`       | list a directory, when the hub is absent | no            |
//! | `find_files`     | find files by name, when the hub is absent | no          |
//! | `search_text`    | search file contents, when the hub is absent | no        |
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

mod edit;
mod place;
mod read;
mod search;
mod shell;
mod worker;

pub use place::{clip, project_notes, top_level};
pub(crate) use shell::GroupGuard;

use std::path::PathBuf;

use serde_json::{json, Value};

use crate::reach;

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
    /// A second model for a subtask.
    pub worker: Option<String>,
    /// The model engine that worker is asked at.
    pub engine: Option<String>,
    /// `squirrel mcp`, when that binary is on this device. File looks go
    /// through it. Absent, the local read and search tools are used instead.
    pub mcp: Option<PathBuf>,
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

/// The local tool list, used when squirrel mcp is absent and by tests.
#[cfg_attr(not(test), allow(dead_code))]
pub fn definitions() -> Vec<Value> {
    let mut tools = Vec::new();
    tools.extend(read::definitions());
    tools.extend(search::definitions());
    tools.extend(edit::definitions());
    tools.extend(shell::definitions());
    tools
}

/// Every tool offered where the agent is working.
pub fn offered(ctx: &ToolCtx) -> Vec<Value> {
    let mut tools = Vec::new();
    if ctx.mcp.is_some() {
        tools.extend(crate::squirrel_mcp::definitions());
    } else {
        tools.extend(read::definitions());
        tools.extend(search::definitions());
    }
    tools.extend(edit::definitions());
    tools.extend(shell::definitions());
    tools.extend(reach::definitions(
        ctx.squirrel.is_some(),
        ctx.cursor.is_some(),
    ));
    if ctx.worker.is_some() && ctx.engine.is_some() {
        tools.push(worker::definition());
    }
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
        "run_command" => place::text_arg(args, "command").map(|_| ()),
        other if reach::owns(other) => reach::precheck(ctx, other, args).await,
        _ => Ok(()),
    }
}

/// One line describing a call, for the user.
pub fn summary(name: &str, args: &Value) -> String {
    if reach::owns(name) {
        return reach::summary(name, args);
    }
    crate::squirrel_mcp::summary(name, args)
        .or_else(|| read::summary(name, args))
        .or_else(|| search::summary(name, args))
        .or_else(|| edit::summary(name, args))
        .or_else(|| shell::summary(name, args))
        .or_else(|| worker::summary(name, args))
        .unwrap_or_else(|| name.to_string())
}

/// Run one tool.
pub async fn run(ctx: &ToolCtx, name: &str, args: &Value) -> Result<Done, String> {
    match name {
        "read" | "glob" | "grep" if ctx.mcp.is_some() => crate::squirrel_mcp::run(ctx, name, args).await,
        "read_file" => read::read_file(ctx, args).await,
        "list_dir" => read::list_dir(ctx, args).await,
        "find_files" => read::find_files(ctx, args).await,
        "search_text" => search::search_text(ctx, args).await,
        "edit_file" => edit::edit_file(ctx, args).await,
        "create_file" => edit::create_file(ctx, args),
        "run_command" => shell::run_command(ctx, args).await,
        "ask_worker" if ctx.worker.is_some() && ctx.engine.is_some() => {
            worker::ask_worker(ctx, args).await
        }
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

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::time::Duration;

    use super::edit::{
        closest_lines, find_ignoring_indent, likeness, pairs, Loose, Shift, CLOSE_ENOUGH,
    };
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
                worker: None,
                engine: None,
                mcp: None,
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
