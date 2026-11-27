// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! A client for squirrel, the organism's tool hub: one JSON-RPC 2.0 request
//! per connection, one line each way, over squirrel's unix socket.

use std::path::{Path, PathBuf};

use serde_json::Value;

/// Squirrel's socket, when squirrel is running on this device.
pub fn socket() -> Option<PathBuf> {
    let path = crate::config::runtime_dir().join("squirrel.sock");
    path.exists().then_some(path)
}

/// Call one squirrel method and return its result.
#[cfg(unix)]
pub async fn rpc(socket: &Path, method: &str, params: Value) -> Result<Value, String> {
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    /// Longest one call may take. Squirrel's own scan of its peers takes
    /// about thirty seconds, so this is twice that.
    const PATIENCE: Duration = Duration::from_secs(60);
    /// Largest answer accepted.
    const MAX_ANSWER: u64 = 4 * 1024 * 1024;

    let exchange = async {
        let stream = tokio::net::UnixStream::connect(socket)
            .await
            .map_err(|e| format!("cannot reach squirrel: {e}"))?;
        let (reading, mut writing) = stream.into_split();

        let request =
            serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut line = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
        line.push(b'\n');
        writing
            .write_all(&line)
            .await
            .map_err(|e| format!("cannot send to squirrel: {e}"))?;

        let mut answer = String::new();
        BufReader::new(reading)
            .take(MAX_ANSWER)
            .read_line(&mut answer)
            .await
            .map_err(|e| format!("cannot read squirrel's answer: {e}"))?;
        if answer.trim().is_empty() {
            return Err("squirrel closed the connection without answering".to_string());
        }
        let answer: Value = serde_json::from_str(&answer)
            .map_err(|e| format!("squirrel's answer was not valid JSON: {e}"))?;
        if let Some(error) = answer.get("error").filter(|e| !e.is_null()) {
            let why = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no reason given");
            return Err(format!("squirrel refused {method}: {why}"));
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    };

    tokio::time::timeout(PATIENCE, exchange)
        .await
        .map_err(|_| {
            format!(
                "squirrel did not answer {method} within {} seconds",
                PATIENCE.as_secs()
            )
        })?
}

/// Squirrel speaks over a unix socket, which this platform does not have.
#[cfg(not(unix))]
pub async fn rpc(_socket: &Path, _method: &str, _params: Value) -> Result<Value, String> {
    Err("squirrel is reached over a unix socket, which this platform does not have".to_string())
}
