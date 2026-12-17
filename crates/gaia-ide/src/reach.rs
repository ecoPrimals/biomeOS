// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Tools that reach past the workspace.
//!
//! | Tool             | What it does                                  | Needs a click   |
//! |------------------|-----------------------------------------------|-----------------|
//! | `primal_methods` | list the primals on this device, or one's methods | no          |
//! | `primal_call`    | call one method on one primal                 | **every time**  |
//! | `ask_cursor`     | ask Cursor's cloud agent about the workspace  | **every time**  |
//!
//! `primal_call` can reach every method of every primal that squirrel finds,
//! including the ones that sign, encrypt and store. `ask_cursor` sends text
//! off this device. So neither can be allowed "for the rest of this chat":
//! the user sees each call, with its arguments, and allows that one call.
//!
//! The primals are found through squirrel (`discovery.peers`); the call
//! itself goes to the primal's own socket.
//!
//! None of this is offered unless the user switches it on for the question
//! ("primals" and "cursor" under the message box):
//!
//! - what leaves the device should be chosen, not stumbled into;
//! - a small model given tools the question does not need chooses worse
//!   among the ones it does. Measured on the planted test bug with the 7b
//!   default model, in batches of twelve that swing between 5 and 11 fixed:
//!   27 of 36 with these off, 26 of 36 with the primals on, 26 of 48 with
//!   all three always offered beside the two squirrel tools the IDE used to
//!   have. Those two did the same work as the primal pair, and with both
//!   pairs offered the model reached for the wrong one; now squirrel is
//!   reached like any other primal.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::squirrel;
use crate::tools::{Done, GroupGuard, ToolCtx, clip, tool};

/// How long the list of primals is kept before squirrel is asked again
/// (its scan takes a few seconds).
const PEERS_KEPT: Duration = Duration::from_secs(60);
/// Longest wait for a primal's answer.
const PEER_PATIENCE: Duration = Duration::from_secs(120);
/// Largest answer read from a primal.
const PEER_ANSWER_BYTES: u64 = 8 * 1024 * 1024;
/// Longest Cursor's agent may take over one question.
const CURSOR_PATIENCE: Duration = Duration::from_secs(300);
/// Most method names listed in one answer.
const METHODS_SHOWN: usize = 300;

/// Words in a method's name that mean it handles keys or secrets. The user
/// is told so before allowing the call.
const SENSITIVE_WORDS: [&str; 15] = [
    "secret",
    "seed",
    "key",
    "sign",
    "decrypt",
    "encrypt",
    "password",
    "passwd",
    "token",
    "credential",
    "private",
    "lineage",
    "wallet",
    "auth",
    "btsp",
];

/// `/api/reach` — which of these tools this device could offer, so the page
/// shows a switch only for what is there.
pub async fn available() -> axum::Json<Value> {
    axum::Json(json!({
        "primals": squirrel::socket().is_some(),
        "cursor": cursor_agent().is_some(),
    }))
}

/// The tools of this module, in the form the model engine expects.
pub fn definitions(with_primals: bool, with_cursor: bool) -> Vec<Value> {
    let mut tools = Vec::new();
    if with_primals {
        tools.push(tool(
            "primal_methods",
            "List the primals (the organism's own services) running on this device, or the methods of one of them. Only for questions about the organism itself, not for code or files.",
            json!({
                "primal": { "type": "string", "description": "A primal's name, e.g. 'beardog'. Leave out to list the primals." },
                "query": { "type": "string", "description": "Only list methods whose name contains this" },
            }),
            &[],
        ));
        tools.push(tool(
            "primal_call",
            "Call one method on one primal. The method must be one that primal_methods listed for it. The user must allow each call.",
            json!({
                "primal": { "type": "string", "description": "The primal's name, e.g. 'skunkbat'" },
                "method": { "type": "string", "description": "The method exactly as primal_methods lists it, e.g. 'health.check'" },
                "params": { "type": "object", "description": "Parameters for the method (default: none)" },
            }),
            &["primal", "method"],
        ));
    }
    if with_cursor {
        tools.push(tool(
            "ask_cursor",
            "Ask Cursor's cloud agent a question about this workspace. It answers in words and changes nothing. It runs off this device, so use it only when the user asks for Cursor or for a cloud model. The user must allow each call.",
            json!({ "prompt": { "type": "string", "description": "The question, with everything needed to answer it" } }),
            &["prompt"],
        ));
    }
    tools
}

/// Whether a tool is one of this module's.
pub fn owns(name: &str) -> bool {
    matches!(name, "primal_methods" | "primal_call" | "ask_cursor")
}

/// Tools the user allows one call at a time, never for a whole chat.
pub fn once_only(name: &str) -> bool {
    matches!(name, "primal_call" | "ask_cursor")
}

/// What the user should know before allowing this call, when there is
/// something to know.
pub fn warning(name: &str, args: &Value) -> Option<String> {
    match name {
        "ask_cursor" => Some(
            "This leaves the device: the question goes to Cursor's cloud, and so does whatever its agent reads in this workspace to answer it."
                .to_string(),
        ),
        "primal_call" => {
            let method = text(args, "method").to_lowercase();
            SENSITIVE_WORDS.iter().find(|w| method.contains(**w)).map(|word| {
                format!(
                    "This method's name touches \"{word}\". It may act with keys, or answer with secret material, which would be shown here and given to the model."
                )
            })
        }
        _ => None,
    }
}

/// What an allowed call did, for the IDE's own record of the run.
pub fn record(name: &str, args: &Value) -> Option<String> {
    match name {
        "primal_call" => Some(format!("called {}", summary(name, args))),
        "ask_cursor" => Some("asked Cursor's cloud agent".to_string()),
        _ => None,
    }
}

/// One line describing a call, for the user.
pub fn summary(name: &str, args: &Value) -> String {
    match name {
        "primal_methods" => match (text(args, "primal"), text(args, "query")) {
            ("", _) => "list the primals on this device".to_string(),
            (primal, "") => format!("list {primal}'s methods"),
            (primal, query) => format!("list {primal}'s methods: {query}"),
        },
        "primal_call" => {
            let params = object(args, "params");
            let shown = if params.as_object().is_some_and(serde_json::Map::is_empty) {
                String::new()
            } else {
                format!(" {params}")
            };
            format!("{}: {}{shown}", text(args, "primal"), text(args, "method"))
        }
        "ask_cursor" => format!("ask Cursor: {}", text(args, "prompt")),
        other => other.to_string(),
    }
}

/// Check a call before the user is asked to allow it.
pub async fn precheck(ctx: &ToolCtx, name: &str, args: &Value) -> Result<(), String> {
    match name {
        "primal_call" => {
            let peer = find_peer(ctx, text(args, "primal")).await?;
            let method = text(args, "method");
            if method.is_empty() {
                return Err("missing 'method'".to_string());
            }
            if peer.methods.iter().any(|m| m == method) {
                return Ok(());
            }
            let near = near_names(&peer.methods, method);
            Err(format!(
                "{} has no method named '{method}'.{} Call primal_methods to see its methods.",
                peer.name,
                if near.is_empty() {
                    String::new()
                } else {
                    format!(" Close to it: {}.", near.join(", "))
                }
            ))
        }
        "ask_cursor" => {
            if text(args, "prompt").trim().is_empty() {
                return Err("missing 'prompt'".to_string());
            }
            let agent = ctx
                .cursor
                .as_deref()
                .ok_or("Cursor's agent is not installed on this device")?;
            if signed_in(agent).await == Some(false) {
                return Err(
                    "Cursor's agent is not signed in on this device. Tell the user: they can sign in by running `cursor-agent login` in the terminal."
                        .to_string(),
                );
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Run one of this module's tools.
pub async fn run(ctx: &ToolCtx, name: &str, args: &Value) -> Result<Done, String> {
    match name {
        "primal_methods" => primal_methods(ctx, args).await,
        "primal_call" => primal_call(ctx, args).await,
        "ask_cursor" => ask_cursor(ctx, args).await,
        other => Err(format!("There is no tool named '{other}'.")),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

/// An argument that should be an object. Small models sometimes send the
/// object as a string of JSON.
fn object(args: &Value, key: &str) -> Value {
    match args.get(key) {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::String(text)) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .unwrap_or_else(|| json!({})),
        _ => json!({}),
    }
}

// ───────────────────────── the primals ─────────────────────────

/// One primal squirrel found.
#[derive(Debug, Clone)]
struct Peer {
    /// Its name: the socket's file name without `.sock`.
    name: String,
    socket: PathBuf,
    methods: Vec<String>,
}

/// The primals as a squirrel last listed them.
struct Listed {
    when: Instant,
    peers: Arc<Vec<Peer>>,
}

/// What each squirrel asked (by its socket) last listed.
static PEERS: tokio::sync::Mutex<BTreeMap<PathBuf, Listed>> =
    tokio::sync::Mutex::const_new(BTreeMap::new());

/// The primals squirrel finds on this device.
async fn peers(ctx: &ToolCtx) -> Result<Arc<Vec<Peer>>, String> {
    let squirrel = ctx
        .squirrel
        .as_deref()
        .ok_or("squirrel is not running on this device, so the primals cannot be listed")?;
    let mut kept = PEERS.lock().await;
    if let Some(listed) = kept.get(squirrel)
        && listed.when.elapsed() < PEERS_KEPT
    {
        return Ok(Arc::clone(&listed.peers));
    }
    let answer = squirrel::rpc(squirrel, "discovery.peers", json!({})).await?;
    let mut list: Vec<Peer> = answer
        .get("peers")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|peer| {
            let socket = PathBuf::from(peer.get("socket")?.as_str()?);
            let name = socket.file_stem()?.to_string_lossy().into_owned();
            let methods = peer
                .get("capabilities")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice)
                .iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect();
            Some(Peer {
                name,
                socket,
                methods,
            })
        })
        .collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    let list = Arc::new(list);
    kept.insert(
        squirrel.to_path_buf(),
        Listed {
            when: Instant::now(),
            peers: Arc::clone(&list),
        },
    );
    Ok(list)
}

async fn find_peer(ctx: &ToolCtx, wanted: &str) -> Result<Peer, String> {
    if wanted.is_empty() {
        return Err("missing 'primal'".to_string());
    }
    let list = peers(ctx).await?;
    let lower = wanted.to_lowercase();
    let lower = lower.strip_suffix(".sock").unwrap_or(&lower);
    list.iter()
        .find(|p| p.name.to_lowercase() == lower)
        .cloned()
        .ok_or_else(|| {
            format!(
                "No primal named '{wanted}' is answering. The primals are: {}.",
                list.iter()
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

/// Method names like the one asked for: the same last word, or the same
/// first word.
fn near_names(methods: &[String], wanted: &str) -> Vec<String> {
    let last = wanted.rsplit('.').next().unwrap_or(wanted);
    let first = wanted.split('.').next().unwrap_or(wanted);
    methods
        .iter()
        .filter(|m| m.rsplit('.').next() == Some(last) || m.split('.').next() == Some(first))
        .take(8)
        .cloned()
        .collect()
}

async fn primal_methods(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let wanted = text(args, "primal");
    if wanted.is_empty() {
        let list = peers(ctx).await?;
        if list.is_empty() {
            return Ok(Done::text(
                "No primal is answering on this device.".to_string(),
            ));
        }
        let total: usize = list.iter().map(|p| p.methods.len()).sum();
        let mut out = format!(
            "{} primals answer on this device, with {total} methods in all:\n",
            list.len()
        );
        for peer in list.iter() {
            let _ = writeln!(out, "{} — {} methods", peer.name, peer.methods.len());
        }
        out.push_str("Call primal_methods with a primal's name to see its methods.");
        return Ok(Done::text(out));
    }

    let peer = find_peer(ctx, wanted).await?;
    let query = text(args, "query").to_lowercase();
    let matching: Vec<&str> = peer
        .methods
        .iter()
        .map(String::as_str)
        .filter(|m| query.is_empty() || m.to_lowercase().contains(&query))
        .collect();
    if matching.is_empty() {
        return Ok(Done::text(format!(
            "{} has {} methods and none contains '{query}'.",
            peer.name,
            peer.methods.len()
        )));
    }
    let mut out = format!("{} — {} methods", peer.name, peer.methods.len());
    if !query.is_empty() {
        let _ = write!(out, ", {} containing '{query}'", matching.len());
    }
    out.push_str(":\n");
    out.push_str(
        &matching
            .iter()
            .take(METHODS_SHOWN)
            .copied()
            .collect::<Vec<_>>()
            .join("\n"),
    );
    if matching.len() > METHODS_SHOWN {
        let _ = write!(
            out,
            "\n… {} more. Give a query to narrow the list.",
            matching.len() - METHODS_SHOWN
        );
    }
    Ok(Done::text(out))
}

async fn primal_call(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let peer = find_peer(ctx, text(args, "primal")).await?;
    let method = text(args, "method");
    let answer = peer_rpc(&peer.socket, &peer.name, method, &object(args, "params")).await?;
    let shown = match answer {
        Value::Null => String::new(),
        Value::String(text) => text,
        other => serde_json::to_string_pretty(&other).unwrap_or_default(),
    };
    Ok(Done::text(if shown.trim().is_empty() {
        format!("{} ran {method} and returned nothing.", peer.name)
    } else {
        clip(&shown, 6000, 2000)
    }))
}

/// Why a call to a primal produced no result.
enum Miss {
    /// The primal could not read the request at all. Nothing ran, so it is
    /// safe to send it again the other way.
    NotRead(String),
    /// Anything else. The method may have run; it is not sent again.
    Final(String),
}

/// Call one method on a primal's socket.
///
/// Some primals need the two-byte riboCipher preamble before the request and
/// some cannot parse it. The request goes with it first, and again without
/// it only when the primal says it could not parse what it was sent.
async fn peer_rpc(
    socket: &Path,
    name: &str,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    match peer_exchange(socket, name, method, params, true).await {
        Err(Miss::NotRead(_)) => match peer_exchange(socket, name, method, params, false).await {
            Ok(result) => Ok(result),
            Err(Miss::NotRead(why) | Miss::Final(why)) => Err(why),
        },
        Ok(result) => Ok(result),
        Err(Miss::Final(why)) => Err(why),
    }
}

#[cfg(unix)]
async fn peer_exchange(
    socket: &Path,
    name: &str,
    method: &str,
    params: &Value,
    preamble: bool,
) -> Result<Value, Miss> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    /// "What follows is newline-delimited JSON", in riboCipher's framing.
    const NDJSON_PREAMBLE: [u8; 2] = [0xEC, 0x01];

    let stream = tokio::time::timeout(
        Duration::from_secs(5),
        tokio::net::UnixStream::connect(socket),
    )
    .await
    .map_err(|_| Miss::Final(format!("{name} did not accept the connection in time.")))?
    .map_err(|e| Miss::Final(format!("cannot reach {name}: {e}")))?;
    let (reading, mut writing) = stream.into_split();

    let mut request =
        json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    request.push('\n');
    let sent = async {
        if preamble {
            writing.write_all(&NDJSON_PREAMBLE).await?;
        }
        writing.write_all(request.as_bytes()).await?;
        writing.flush().await
    };
    sent.await
        .map_err(|e| Miss::Final(format!("cannot send to {name}: {e}")))?;

    let mut line = Vec::new();
    let mut reader = BufReader::new(reading.take(PEER_ANSWER_BYTES));
    tokio::time::timeout(PEER_PATIENCE, reader.read_until(b'\n', &mut line))
        .await
        .map_err(|_| {
            Miss::Final(format!(
                "{name} did not answer {method} within {} seconds.",
                PEER_PATIENCE.as_secs()
            ))
        })?
        .map_err(|e| Miss::Final(format!("cannot read {name}'s answer: {e}")))?;

    // Hung up without a word, or answered with something that is not JSON:
    // a primal that took the preamble for part of the request.
    let Ok(reply) = serde_json::from_slice::<Value>(&line) else {
        return Err(Miss::NotRead(format!(
            "{name} did not understand the request for {method}."
        )));
    };
    if let Some(error) = reply.get("error").filter(|e| !e.is_null()) {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("no reason given");
        let code = error.get("code").and_then(Value::as_i64).unwrap_or(0);
        let why = format!("{name} refused {method}: {message}");
        return Err(
            if code == -32700 || message.to_lowercase().contains("parse error") {
                Miss::NotRead(why)
            } else {
                Miss::Final(why)
            },
        );
    }
    reply
        .get("result")
        .cloned()
        .ok_or_else(|| Miss::Final(format!("{name} answered {method} without a result.")))
}

/// Primals speak over unix sockets, which this platform does not have.
#[cfg(not(unix))]
async fn peer_exchange(
    _socket: &Path,
    name: &str,
    _method: &str,
    _params: &Value,
    _preamble: bool,
) -> Result<Value, Miss> {
    Err(Miss::Final(format!(
        "{name} is reached over a unix socket, which this platform does not have."
    )))
}

// ───────────────────────── Cursor's agent ─────────────────────────

/// Cursor's command-line agent, when it is installed on this device.
pub fn cursor_agent() -> Option<PathBuf> {
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("cursor-agent"))
            .find(|candidate| candidate.is_file())
    });
    on_path.or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(home.join(".local/bin/cursor-agent")).filter(|candidate| candidate.is_file())
    })
}

/// Whether Cursor's agent is signed in. `None` when it would not say.
async fn signed_in(agent: &Path) -> Option<bool> {
    let mut cmd = tokio::process::Command::new(agent);
    cmd.arg("status")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .ok()?
        .ok()?;
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_lowercase();
    if said.contains("not logged in") {
        Some(false)
    } else if said.contains("logged in") {
        Some(true)
    } else {
        None
    }
}

async fn ask_cursor(ctx: &ToolCtx, args: &Value) -> Result<Done, String> {
    let agent = ctx
        .cursor
        .as_deref()
        .ok_or("Cursor's agent is not installed on this device")?;
    let prompt = text(args, "prompt");
    if prompt.is_empty() {
        return Err("missing 'prompt'".to_string());
    }

    let mut cmd = tokio::process::Command::new(agent);
    // Print the answer and end; `ask` mode reads and explains and cannot
    // edit or run anything. Nothing here forces or pre-approves.
    cmd.args(["--print", "--mode", "ask", "--output-format", "text"])
        .arg("--workspace")
        .arg(&ctx.workspace)
        .arg(prompt)
        .current_dir(&ctx.workspace)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let child = cmd
        .spawn()
        .map_err(|e| format!("cannot start Cursor's agent: {e}"))?;
    let mut group = GroupGuard(child.id());
    let out = match tokio::time::timeout(CURSOR_PATIENCE, child.wait_with_output()).await {
        Ok(Ok(out)) => out,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => {
            return Err(format!(
                "Cursor's agent was stopped after {} seconds without an answer.",
                CURSOR_PATIENCE.as_secs()
            ));
        }
    };
    group.0 = None;

    let said = String::from_utf8_lossy(&out.stdout);
    let errors = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() || said.trim().is_empty() {
        let why = if errors.trim().is_empty() {
            said.trim()
        } else {
            errors.trim()
        };
        return Err(clip(
            &format!(
                "Cursor's agent gave no answer: {}",
                if why.is_empty() {
                    "it said nothing"
                } else {
                    why
                }
            ),
            1500,
            500,
        ));
    }
    Ok(Done::text(format!(
        "{}\n\n(answered by Cursor's cloud agent, not by a model on this device)",
        clip(said.trim(), 8000, 2000)
    )))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gaia-ide-reach-{tag}-{}-{}",
            std::process::id(),
            crate::guard::new_token().get(..8).unwrap_or("x")
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn ctx(dir: &Path, squirrel: Option<PathBuf>, cursor: Option<PathBuf>) -> ToolCtx {
        ToolCtx {
            roots: vec![dir.to_path_buf()],
            workspace: dir.to_path_buf(),
            squirrel,
            cursor,
            worker: None,
            engine: None,
            mcp: None,
        }
    }

    /// A socket that answers each connection from a script: `(must the
    /// request start with the preamble, reply)`. Returns what was asked.
    fn scripted(
        path: &Path,
        script: Vec<(bool, Value)>,
    ) -> tokio::task::JoinHandle<Vec<(bool, String)>> {
        let listener = tokio::net::UnixListener::bind(path).unwrap();
        tokio::spawn(async move {
            let mut asked = Vec::new();
            for (wants_preamble, reply) in script {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut line = Vec::new();
                BufReader::new(&mut stream)
                    .read_until(b'\n', &mut line)
                    .await
                    .unwrap();
                let had_preamble = line.starts_with(&[0xEC, 0x01]);
                let body = if had_preamble { &line[2..] } else { &line[..] };
                let method = serde_json::from_slice::<Value>(body)
                    .ok()
                    .and_then(|v| v["method"].as_str().map(str::to_string))
                    .unwrap_or_default();
                asked.push((had_preamble, method));
                // A primal that cannot parse the preamble says so.
                let reply = if had_preamble && !wants_preamble {
                    json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "Parse error" } })
                } else {
                    reply
                };
                let mut out = reply.to_string();
                out.push('\n');
                stream.write_all(out.as_bytes()).await.unwrap();
                let _ = stream.read(&mut [0u8; 1]).await;
            }
            asked
        })
    }

    fn ok(result: &Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "result": result })
    }

    #[tokio::test]
    async fn a_primal_that_cannot_parse_the_preamble_is_asked_again_without_it() {
        let dir = scratch("plain");
        let sock = dir.join("beardog.sock");
        // Two connections: the first is refused as unparseable, the second answers.
        let peer = scripted(
            &sock,
            vec![(false, Value::Null), (false, ok(&json!({ "alive": true })))],
        );
        let got = peer_rpc(&sock, "beardog", "health.check", &json!({}))
            .await
            .unwrap();
        assert_eq!(got, json!({ "alive": true }));
        assert_eq!(
            peer.await.unwrap(),
            [
                (true, "health.check".to_string()),
                (false, "health.check".to_string())
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_method_that_ran_is_never_sent_twice() {
        let dir = scratch("once");
        // The method's own error: final, one connection only.
        let sock = dir.join("nestgate.sock");
        let peer = scripted(
            &sock,
            vec![(
                true,
                json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": -32000, "message": "no such bucket" } }),
            )],
        );
        let err = peer_rpc(&sock, "nestgate", "storage.put", &json!({ "k": 1 }))
            .await
            .unwrap_err();
        assert!(
            err.contains("nestgate refused storage.put: no such bucket"),
            "{err}"
        );
        assert_eq!(peer.await.unwrap().len(), 1);

        // An answer with neither result nor error: it may have run. Final.
        let sock = dir.join("odd.sock");
        let peer = scripted(&sock, vec![(true, json!({ "jsonrpc": "2.0", "id": 1 }))]);
        let err = peer_rpc(&sock, "odd", "thing.do", &json!({}))
            .await
            .unwrap_err();
        assert!(err.contains("without a result"), "{err}");
        assert_eq!(peer.await.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn primals_are_listed_and_a_call_is_checked_before_the_user_is_asked() {
        let dir = scratch("primals");
        let peer_sock = dir.join("skunkbat.sock");
        let hub_sock = dir.join("squirrel.sock");
        let peers = ok(&json!({ "peers": [
            { "id": "skunkbat.sock", "socket": peer_sock, "capabilities": ["health.check", "defense.status", "threat.report"] },
            { "id": "beardog.sock", "socket": dir.join("beardog.sock"), "capabilities": ["crypto.sign", "health.check"] },
        ]}));
        // Squirrel is asked once; the list is kept for the calls that follow.
        let hub = scripted(&hub_sock, vec![(false, peers)]);
        let ctx = ctx(&dir, Some(hub_sock), None);

        let all = run(&ctx, "primal_methods", &json!({})).await.unwrap().text;
        assert!(
            all.starts_with("2 primals answer on this device, with 5 methods in all:"),
            "{all}"
        );
        assert!(
            all.contains("beardog — 2 methods\nskunkbat — 3 methods"),
            "{all}"
        );
        let some = run(
            &ctx,
            "primal_methods",
            &json!({ "primal": "SkunkBat", "query": "stat" }),
        )
        .await
        .unwrap()
        .text;
        assert!(
            some.contains("1 containing 'stat':\ndefense.status"),
            "{some}"
        );

        let no_primal = precheck(
            &ctx,
            "primal_call",
            &json!({ "primal": "toad", "method": "x" }),
        )
        .await
        .unwrap_err();
        assert!(
            no_primal.contains("The primals are: beardog, skunkbat."),
            "{no_primal}"
        );
        let no_method = precheck(
            &ctx,
            "primal_call",
            &json!({ "primal": "skunkbat", "method": "health.status" }),
        )
        .await
        .unwrap_err();
        assert!(
            no_method.contains("Close to it: health.check, defense.status."),
            "{no_method}"
        );
        precheck(
            &ctx,
            "primal_call",
            &json!({ "primal": "skunkbat", "method": "health.check" }),
        )
        .await
        .unwrap();

        let peer = scripted(
            &peer_sock,
            vec![(true, ok(&json!({ "status": "Healthy" })))],
        );
        let done = run(&ctx, "primal_call", &json!({ "primal": "skunkbat", "method": "health.check", "params": "{\"deep\": true}" }))
            .await
            .unwrap();
        assert!(
            done.text.contains("\"status\": \"Healthy\""),
            "{}",
            done.text
        );
        assert_eq!(peer.await.unwrap(), [(true, "health.check".to_string())]);
        assert_eq!(hub.await.unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn calls_that_leave_the_workspace_are_allowed_one_at_a_time_and_say_why() {
        for name in ["primal_call", "ask_cursor"] {
            assert!(once_only(name) && owns(name), "{name}");
            assert!(crate::tools::needs_approval(name), "{name}");
        }
        assert!(!once_only("primal_methods") && !crate::tools::needs_approval("primal_methods"));
        assert!(!once_only("run_command"));

        let cloud = warning("ask_cursor", &json!({ "prompt": "x" })).unwrap();
        assert!(cloud.contains("leaves the device"), "{cloud}");
        let keys = warning(
            "primal_call",
            &json!({ "primal": "beardog", "method": "crypto.Sign" }),
        )
        .unwrap();
        assert!(keys.contains("\"sign\""), "{keys}");
        assert_eq!(
            warning(
                "primal_call",
                &json!({ "primal": "skunkbat", "method": "health.check" })
            ),
            None
        );
        assert_eq!(warning("run_command", &json!({ "command": "ls" })), None);

        assert_eq!(
            summary(
                "primal_call",
                &json!({ "primal": "beardog", "method": "crypto.sign", "params": { "m": "hi" } })
            ),
            "beardog: crypto.sign {\"m\":\"hi\"}"
        );
        assert_eq!(
            summary(
                "primal_call",
                &json!({ "primal": "skunkbat", "method": "health.check" })
            ),
            "skunkbat: health.check"
        );
        assert_eq!(
            summary("primal_methods", &json!({})),
            "list the primals on this device"
        );
        assert_eq!(
            summary("ask_cursor", &json!({ "prompt": "why?" })),
            "ask Cursor: why?"
        );
        assert_eq!(definitions(true, true).len(), 3);
        assert_eq!(definitions(true, false).len(), 2);
        assert!(definitions(false, false).is_empty());
    }

    /// A stand-in for `cursor-agent`: a shell script.
    ///
    /// Written by a child process rather than by this one: a file this
    /// process had open for writing can still be open in another test's
    /// half-started child, and then cannot be run ("text file busy").
    fn fake_agent(dir: &Path, body: &str) -> PathBuf {
        use std::io::Write as _;
        let path = dir.join("cursor-agent");
        let mut writer = std::process::Command::new("sh")
            .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
            .arg(&path)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        writer
            .stdin
            .take()
            .unwrap()
            .write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
            .unwrap();
        assert!(writer.wait().unwrap().success());
        path
    }

    #[tokio::test]
    async fn cursor_is_asked_read_only_and_only_when_signed_in() {
        let dir = scratch("cursor");
        let out_of = fake_agent(&dir, "echo ' ✗ Not logged in'");
        let ctx_out = ctx(&dir, None, Some(out_of));
        let refused = precheck(&ctx_out, "ask_cursor", &json!({ "prompt": "why?" }))
            .await
            .unwrap_err();
        assert!(
            refused.contains("not signed in") && refused.contains("cursor-agent login"),
            "{refused}"
        );

        // Signed in: the answer comes back, and the flags are the careful ones.
        let dir2 = scratch("cursor-in");
        let signed = fake_agent(
            &dir2,
            "if [ \"$1\" = status ]; then echo ' ✓ Logged in as k@example.invalid'; exit 0; fi\necho \"args: $*\"\necho \"cwd: $(pwd)\"",
        );
        let ctx_in = ctx(&dir2, None, Some(signed));
        precheck(&ctx_in, "ask_cursor", &json!({ "prompt": "why?" }))
            .await
            .unwrap();
        let said = run(
            &ctx_in,
            "ask_cursor",
            &json!({ "prompt": "why is the sky blue" }),
        )
        .await
        .unwrap()
        .text;
        assert!(
            said.contains(&format!(
                "args: --print --mode ask --output-format text --workspace {} why is the sky blue",
                dir2.display()
            )),
            "{said}"
        );
        assert!(said.contains(&format!("cwd: {}", dir2.display())), "{said}");
        assert!(
            said.ends_with("(answered by Cursor's cloud agent, not by a model on this device)"),
            "{said}"
        );
        for flag in ["--force", "--yolo", "--trust", "--approve-mcps"] {
            assert!(!said.contains(flag), "{flag} must never be passed");
        }

        // No program, no prompt, or a failing run: plain words, nothing sent.
        let none = ctx(&dir, None, None);
        assert!(
            precheck(&none, "ask_cursor", &json!({ "prompt": "x" }))
                .await
                .unwrap_err()
                .contains("not installed")
        );
        assert!(
            precheck(&ctx_in, "ask_cursor", &json!({ "prompt": "  " }))
                .await
                .unwrap_err()
                .contains("missing 'prompt'")
        );
        let dir3 = scratch("cursor-fail");
        let failing = fake_agent(&dir3, "echo 'rate limited' >&2; exit 3");
        let err = run(
            &ctx(&dir3, None, Some(failing)),
            "ask_cursor",
            &json!({ "prompt": "x" }),
        )
        .await
        .unwrap_err();
        assert!(err.contains("gave no answer: rate limited"), "{err}");
        for d in [dir, dir2, dir3] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}
