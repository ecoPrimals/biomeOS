// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! A shell command in the workspace. The registry asks the user before this runs.

use std::fmt::Write as _;
use std::process::Stdio;

use serde_json::{json, Value};

use super::place::{self, COMMAND_TIMEOUT};
use super::{tool, Done, ToolCtx};

/// The schema for `run_command`.
pub(crate) fn definitions() -> Vec<Value> {
    vec![tool(
        "run_command",
        "Run a shell command in the workspace (builds, tests, git). The user must allow each command. Do not use it to read or search files.",
        json!({ "command": { "type": "string", "description": "A bash command line" } }),
        &["command"],
    )]
}

/// One line for the user, when the call is a command.
pub(crate) fn summary(name: &str, args: &Value) -> Option<String> {
    if name != "run_command" {
        return None;
    }
    Some(
        args.get("command")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    )
}

pub(crate) async fn run_command(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let command = place::text_arg(args, "command")?;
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
            place::clip(stdout.trim_end(), 4000, 5000)
        );
    }
    if !stderr.trim().is_empty() {
        let _ = writeln!(
            text,
            "--- errors ---\n{}",
            place::clip(stderr.trim_end(), 1000, 2000)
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
