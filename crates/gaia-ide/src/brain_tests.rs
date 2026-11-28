// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

#![allow(clippy::unwrap_used, reason = "tests")]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

use super::*;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gaia-ide-brain-{tag}-{}-{}",
        std::process::id(),
        crate::guard::new_token().get(..8).unwrap_or("x")
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A stand-in squirrel: for each connection in turn, read the request and
/// write that connection's lines. `"HANG UP"` as a line closes at once;
/// otherwise the connection is held until the caller leaves. Returns the
/// requests it was sent.
fn squirrel_says(path: &Path, script: Vec<Vec<Value>>) -> tokio::task::JoinHandle<Vec<Value>> {
    let listener = tokio::net::UnixListener::bind(path).unwrap();
    tokio::spawn(async move {
        let mut asked = Vec::new();
        for lines in script {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            BufReader::new(&mut stream)
                .read_until(b'\n', &mut request)
                .await
                .unwrap();
            asked.push(serde_json::from_slice(&request).unwrap_or(Value::Null));
            let mut hang_up = false;
            for line in lines {
                if line == "HANG UP" {
                    hang_up = true;
                    break;
                }
                stream
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .unwrap();
            }
            if !hang_up {
                let _ = stream.read(&mut [0u8; 1]).await;
            }
        }
        asked
    })
}

fn piece(text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": "ai.chat.delta", "params": { "text": text } })
}

fn result(result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "result": result })
}

fn refused(code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": code, "message": message } })
}

/// A stand-in model engine that answers every chat with `said`, and counts
/// how often it was asked.
async fn engine_says(said: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    tokio::spawn(async move {
        loop {
            let Ok((mut peer, _)) = listener.accept().await else {
                return;
            };
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                if let Some(head_end) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&seen[..head_end]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if seen.len() >= head_end + 4 + length {
                        break;
                    }
                }
                match peer.read(&mut buf).await {
                    Ok(n) if n > 0 => seen.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            count.fetch_add(1, Ordering::SeqCst);
            let body = format!(
                "{}\n{}\n",
                json!({ "message": { "role": "assistant", "content": said }, "done": false }),
                json!({ "message": { "role": "assistant", "content": "" }, "done": true }),
            );
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            peer.write_all(reply.as_bytes()).await.ok();
            peer.shutdown().await.ok();
        }
    });
    (url, asked)
}

fn question() -> Value {
    json!({
        "model": "gaia:latest",
        "messages": [{ "role": "user", "content": "what is in src?" }],
        "tools": [{ "type": "function", "function": { "name": "list_dir" } }],
        "stream": true,
        "options": { "num_ctx": 16384, "temperature": 0.2 },
        "speaker": "human",
    })
}

#[test]
fn who_wrote_the_message_is_for_squirrel_and_not_for_the_engine() {
    let asked = question();
    let plain = for_the_engine(&asked);
    assert!(plain.get("speaker").is_none());
    assert_eq!(plain["messages"], asked["messages"]);
    assert_eq!(plain["options"], asked["options"]);

    let already = json!({ "model": "m", "messages": [] });
    assert_eq!(*for_the_engine(&already), already);
}

/// Everything sent on `events` so far.
fn drain(told: &mut mpsc::Receiver<Value>) -> Vec<Value> {
    let mut all = Vec::new();
    while let Ok(event) = told.try_recv() {
        all.push(event);
    }
    all
}

#[tokio::test]
async fn a_chat_goes_through_squirrel_piece_by_piece() {
    let dir = scratch("through");
    let sock = dir.join("squirrel.sock");
    let hub = squirrel_says(
        &sock,
        vec![vec![
            piece("Let me "),
            piece("look."),
            result(&json!({
                "message": {
                    "role": "assistant", "content": "Let me look.",
                    "tool_calls": [{ "function": { "name": "list_dir", "arguments": { "path": "src" } } }],
                },
                "model": "gaia:latest", "provider": "local-ai",
                "note": "The graphics card was full, so big:14b was unloaded to make room for gaia:latest.",
            })),
        ]],
    );
    let (engine, engine_asked) = engine_says("never").await;
    let mut brain = Brain {
        squirrel: Some(sock),
        engine: Some(engine),
    };
    let (events, mut told) = mpsc::channel(16);

    let turn = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();

    assert_eq!(turn.content, "Let me look.");
    assert_eq!(turn.tool_calls.len(), 1);
    assert_eq!(turn.tool_calls[0]["function"]["name"], "list_dir");
    assert_eq!(
        drain(&mut told),
        [
            json!({ "t": "delta", "text": "Let me " }),
            json!({ "t": "delta", "text": "look." }),
            json!({ "t": "note", "text": "The graphics card was full, so big:14b was unloaded to make room for gaia:latest." }),
        ]
    );
    drop(brain);
    drop(events);

    let asked = hub.await.unwrap();
    assert_eq!(asked[0]["method"], "ai.chat");
    let params = &asked[0]["params"];
    assert_eq!(params["stream"], true);
    assert_eq!(params["model"], "gaia:latest");
    assert_eq!(params["messages"][0]["content"], "what is in src?");
    assert_eq!(params["tools"][0]["function"]["name"], "list_dir");
    assert_eq!(params["options"]["num_ctx"], 16384);
    assert_eq!(params["speaker"], "human");
    assert_eq!(
        engine_asked.load(Ordering::SeqCst),
        0,
        "the engine itself is not asked"
    );
}

#[tokio::test]
async fn an_older_squirrel_is_passed_by_and_the_user_told_once() {
    let dir = scratch("older");
    let sock = dir.join("squirrel.sock");
    // One connection only: after its refusal squirrel is not asked again.
    let hub = squirrel_says(
        &sock,
        vec![vec![refused(
            -32602,
            "Invalid parameters: Failed to deserialize JSON-RPC parameters",
        )]],
    );
    let (engine, engine_asked) = engine_says("straight from the engine").await;
    let mut brain = Brain {
        squirrel: Some(sock),
        engine: Some(engine),
    };
    let (events, mut told) = mpsc::channel(16);

    let first = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();
    let second = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();

    assert_eq!(first.content, "straight from the engine");
    assert_eq!(second.content, "straight from the engine");
    assert_eq!(engine_asked.load(Ordering::SeqCst), 2);
    let notes: Vec<Value> = drain(&mut told)
        .into_iter()
        .filter(|e| e["t"] == "note")
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    let note = notes[0]["text"].as_str().unwrap();
    assert!(note.contains("older one that takes one prompt"), "{note}");
    assert!(
        note.contains("the model engine is asked directly"),
        "{note}"
    );
    assert_eq!(hub.await.unwrap().len(), 1);
}

#[tokio::test]
async fn no_squirrel_here_means_the_engine() {
    let dir = scratch("absent");
    let (engine, engine_asked) = engine_says("hello").await;
    let (events, mut told) = mpsc::channel(16);

    // A socket path nobody listens on (squirrel stopped since the check).
    let mut gone = Brain {
        squirrel: Some(dir.join("squirrel.sock")),
        engine: Some(engine.clone()),
    };
    let turn = gone
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();
    assert_eq!(turn.content, "hello");
    let all = drain(&mut told);
    assert!(
        all.iter().any(|e| e["t"] == "note"
            && e["text"]
                .as_str()
                .unwrap()
                .contains("squirrel is not answering")),
        "{all:?}"
    );

    // No squirrel at all: nothing to tell.
    let mut without = Brain {
        squirrel: None,
        engine: Some(engine),
    };
    without
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();
    assert!(drain(&mut told).iter().all(|e| e["t"] != "note"));
    assert_eq!(engine_asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn what_was_refused_through_squirrel_is_not_asked_again_directly() {
    let dir = scratch("refused");
    let sock = dir.join("squirrel.sock");
    let _hub = squirrel_says(
        &sock,
        vec![
            vec![refused(
                -32603,
                "Operation failed: model 'nope:1b' not found",
            )],
            vec![refused(-32000, "Rate limit exceeded")],
        ],
    );
    let (engine, engine_asked) = engine_says("never").await;
    let mut brain = Brain {
        squirrel: Some(sock),
        engine: Some(engine),
    };
    let (events, _told) = mpsc::channel(16);

    let unknown = brain
        .chat(&question(), "nope:1b", &events)
        .await
        .unwrap_err();
    assert_eq!(
        unknown, "model 'nope:1b' not found",
        "the engine's own words"
    );
    let limited = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap_err();
    assert_eq!(limited, "Rate limit exceeded");
    assert_eq!(
        engine_asked.load(Ordering::SeqCst),
        0,
        "squirrel's no is not gone around"
    );
}

#[tokio::test]
async fn squirrel_leaving_in_the_middle_is_an_error_and_before_anything_a_detour() {
    let dir = scratch("leaving");
    let sock = dir.join("squirrel.sock");
    let _hub = squirrel_says(
        &sock,
        vec![
            vec![piece("Half an ans"), json!("HANG UP")],
            vec![json!("HANG UP")],
        ],
    );
    let (engine, engine_asked) = engine_says("the whole answer").await;
    let mut brain = Brain {
        squirrel: Some(sock),
        engine: Some(engine),
    };
    let (events, mut told) = mpsc::channel(16);

    // Text was already shown: asking again would show it twice.
    let broke = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap_err();
    assert!(broke.contains("in the middle of the answer"), "{broke}");
    assert_eq!(engine_asked.load(Ordering::SeqCst), 0);
    drain(&mut told);

    // Nothing was shown: the engine is asked instead.
    let turn = brain
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap();
    assert_eq!(turn.content, "the whole answer");
    assert!(
        drain(&mut told)[0]["text"]
            .as_str()
            .unwrap()
            .contains("closed the connection without answering")
    );
}

#[tokio::test]
async fn with_no_way_to_a_model_that_is_said() {
    let (events, _told) = mpsc::channel(16);
    let mut nothing = Brain {
        squirrel: None,
        engine: None,
    };
    assert!(!nothing.found());
    let err = nothing
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap_err();
    assert!(err.contains("No model engine was found"), "{err}");

    // Squirrel alone, and it cannot: there is nowhere else to ask.
    let dir = scratch("alone");
    let sock = dir.join("squirrel.sock");
    let _hub = squirrel_says(&sock, vec![vec![refused(-32601, "Method not found")]]);
    let mut alone = Brain {
        squirrel: Some(sock),
        engine: None,
    };
    assert!(alone.found());
    let err = alone
        .chat(&question(), "gaia:latest", &events)
        .await
        .unwrap_err();
    assert!(err.contains("this squirrel has no ai.chat"), "{err}");
    assert!(err.contains("no model engine was found"), "{err}");
}

#[tokio::test]
async fn the_models_are_squirrels_when_it_lists_them() {
    let dir = scratch("models");
    let sock = dir.join("squirrel.sock");
    let hub = squirrel_says(
        &sock,
        vec![vec![result(&json!({
            "models": [{ "id": "local-ai", "available_models": ["qwen2.5:7b", "gaia:latest"] }],
            "chat_models": [
                { "name": "qwen2.5:7b", "provider": "local-ai", "tools": true },
                { "name": "gaia:latest", "provider": "local-ai", "tools": true },
                { "name": "gemma2:2b", "provider": "north", "tools": false },
            ],
            "default_chat_model": "gaia:latest",
        }))]],
    );
    let brain = Brain {
        squirrel: Some(sock),
        engine: None,
    };
    let list = brain.models().await.unwrap();
    assert_eq!(list["via"], "squirrel");
    assert_eq!(list["providers"], json!(["local-ai", "north"]));
    assert_eq!(
        list["models"],
        json!([
            { "name": "gaia:latest", "tools": true, "provider": "local-ai" },
            { "name": "gemma2:2b", "tools": false, "provider": "north" },
            { "name": "qwen2.5:7b", "tools": true, "provider": "local-ai" },
        ])
    );
    let asked = hub.await.unwrap();
    assert_eq!(asked[0]["method"], "inference.models");
    assert_eq!(asked[0]["params"]["chat"], true);
}

#[test]
fn an_older_squirrels_list_is_not_taken_for_the_models() {
    let older = json!({ "models": [{ "id": "local-ai", "available_models": ["gaia:latest"] }] });
    assert!(through_squirrel(&older, None).is_none());
    assert!(through_squirrel(&json!({ "chat_models": [] }), None).is_none());
}

#[test]
fn the_plain_chat_is_written_as_the_page_reads_it() {
    let line = |event: &Value| plain_line(event).map(|b| String::from_utf8_lossy(&b).into_owned());
    assert_eq!(
        line(&json!({ "t": "delta", "text": "hi" })).unwrap(),
        "{\"message\":{\"content\":\"hi\",\"role\":\"assistant\"}}\n"
    );
    assert_eq!(
        line(&json!({ "t": "note", "text": "room was made" })).unwrap(),
        "{\"note\":\"room was made\"}\n"
    );
    assert!(line(&json!({ "t": "turn" })).is_none());
}
