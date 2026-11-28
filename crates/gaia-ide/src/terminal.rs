// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The terminal panel: a real shell on a pty, carried over a WebSocket.
//!
//! Wire format:
//! - server → browser, binary frames: raw bytes from the shell
//! - server → browser, text frame: `{"t":"x","code":N}` when the shell ends
//! - browser → server, text frames:
//!   `{"t":"i","d":"..."}` keys typed, `{"t":"r","cols":C,"rows":R}` resize

use std::sync::Arc;

use axum::{
    extract::{Query, State, WebSocketUpgrade},
    response::Response,
};
use serde::Deserialize;

use crate::AppState;

/// Query parameters for a new terminal
#[derive(Deserialize)]
pub struct TermParams {
    /// Directory the shell starts in (inside a workspace root)
    cwd: Option<String>,
    /// Width in columns
    cols: Option<u16>,
    /// Height in rows
    rows: Option<u16>,
}

/// Open a shell and attach it to the WebSocket.
#[cfg(unix)]
pub async fn terminal(
    State(state): State<Arc<AppState>>,
    Query(params): Query<TermParams>,
    ws: WebSocketUpgrade,
) -> Response {
    use crate::filesystem::{Want, resolve};

    let cwd = params
        .cwd
        .as_deref()
        .and_then(|raw| resolve(&state.config.roots, raw, Want::Existing).ok())
        .filter(|p| p.is_dir())
        .or_else(|| state.config.roots.first().cloned())
        .unwrap_or_else(crate::config::home);
    let cols = params.cols.unwrap_or(120).clamp(2, 500);
    let rows = params.rows.unwrap_or(30).clamp(2, 300);
    let shell = state.config.shell.clone();

    ws.on_upgrade(move |socket| unix::session(socket, shell, cwd, cols, rows))
}

/// Terminals need a pty, which this platform does not offer here.
#[cfg(not(unix))]
pub async fn terminal(
    State(_state): State<Arc<AppState>>,
    Query(_params): Query<TermParams>,
    _ws: WebSocketUpgrade,
) -> Response {
    use axum::response::IntoResponse;
    (
        axum::http::StatusCode::NOT_IMPLEMENTED,
        "the terminal panel needs a unix pty",
    )
        .into_response()
}

#[cfg(unix)]
mod unix {
    use std::path::PathBuf;

    use axum::body::Bytes;
    use axum::extract::ws::{Message, WebSocket};
    use serde::Deserialize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tracing::{info, warn};

    /// A message from the browser.
    #[derive(Deserialize)]
    #[serde(tag = "t")]
    enum FromBrowser {
        /// Keys typed
        #[serde(rename = "i")]
        Input { d: String },
        /// Panel resized
        #[serde(rename = "r")]
        Resize { cols: u16, rows: u16 },
    }

    pub(super) async fn session(
        mut socket: WebSocket,
        shell: String,
        cwd: PathBuf,
        cols: u16,
        rows: u16,
    ) {
        let opened = pty_process::open().and_then(|(pty, pts)| {
            pty.resize(pty_process::Size::new(rows, cols))?;
            let child = pty_process::Command::new(&shell)
                .current_dir(&cwd)
                .env("TERM", "xterm-256color")
                .env("COLORTERM", "truecolor")
                .env("GAIA_IDE", "1")
                .kill_on_drop(true)
                .spawn(pts)?;
            Ok((pty, child))
        });
        let (pty, mut child) = match opened {
            Ok(pair) => pair,
            Err(e) => {
                warn!("terminal: cannot start {shell}: {e}");
                let note = format!("\r\ncannot start {shell}: {e}\r\n");
                let _ = socket.send(Message::Binary(Bytes::from(note))).await;
                return;
            }
        };
        info!(
            "terminal: {shell} started in {} (pid {:?})",
            cwd.display(),
            child.id()
        );

        let (mut from_shell, mut to_shell) = pty.into_split();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            tokio::select! {
                read = from_shell.read(&mut buf) => match read {
                    // The pty reports an error once the shell is gone.
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let Some(chunk) = buf.get(..n) else { break };
                        if socket.send(Message::Binary(Bytes::copy_from_slice(chunk))).await.is_err() {
                            break;
                        }
                    }
                },
                msg = socket.recv() => match msg {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(text.as_str()) {
                        Ok(FromBrowser::Input { d }) => {
                            if to_shell.write_all(d.as_bytes()).await.is_err() {
                                break;
                            }
                        }
                        Ok(FromBrowser::Resize { cols, rows }) => {
                            let size = pty_process::Size::new(rows.clamp(2, 300), cols.clamp(2, 500));
                            let _ = to_shell.resize(size);
                        }
                        Err(_) => {}
                    },
                    Some(Ok(Message::Binary(bytes))) => {
                        if to_shell.write_all(&bytes).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                },
            }
        }

        // Closing the pty hangs up the shell's session; then make sure it is gone.
        drop(to_shell);
        drop(from_shell);
        let _ = child.start_kill();
        let code = child.wait().await.ok().and_then(|s| s.code());
        info!("terminal: shell ended (code {code:?})");
        let bye = serde_json::json!({ "t": "x", "code": code }).to_string();
        let _ = socket.send(Message::Text(bye.into())).await;
        let _ = socket.send(Message::Close(None)).await;
    }
}
