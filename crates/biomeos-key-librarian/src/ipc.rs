//! Local, one-request-per-connection JSON-RPC transport.
//!
//! The transport deliberately has no logging hooks: custody parameters may
//! contain secrets. Each request and response is one newline-delimited JSON
//! value. A fresh local connection is used for every call so trailing frames
//! cannot be mistaken for a future response.

use std::io;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use thiserror::Error;
use tokio::time::timeout;

use crate::custodian::{CustodianHandler, IdentityVerifier};
use crate::custody::SecretCustody;
use crate::custody::{
    BearDogTransport, CustodyError, CustodyFuture, JsonRpcRequest, JsonRpcResponse,
};

const JSONRPC_VERSION: &str = "2.0";
static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

/// Platform-specific local endpoint.
#[derive(Clone, PartialEq, Eq)]
pub enum LocalEndpoint {
    #[cfg(unix)]
    Unix(PathBuf),
    #[cfg(windows)]
    NamedPipe(String),
}

/// Limits applied independently to connection setup and the complete exchange.
#[derive(Clone)]
pub struct IpcConfig {
    pub endpoint: LocalEndpoint,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_request_bytes: usize,
    pub max_response_bytes: usize,
}

impl IpcConfig {
    pub fn validate(&self) -> Result<(), IpcError> {
        if self.connect_timeout.is_zero() || self.request_timeout.is_zero() {
            return Err(IpcError::InvalidConfiguration);
        }
        if self.max_request_bytes == 0 || self.max_response_bytes == 0 {
            return Err(IpcError::InvalidConfiguration);
        }
        #[cfg(unix)]
        if matches!(&self.endpoint, LocalEndpoint::Unix(path) if path.as_os_str().is_empty()) {
            return Err(IpcError::InvalidConfiguration);
        }
        #[cfg(windows)]
        if matches!(
            &self.endpoint,
            LocalEndpoint::NamedPipe(name)
                if !name.starts_with(r"\\.\pipe\")
                    || name.len() <= r"\\.\pipe\".len()
                    || name.contains('/')
        ) {
            return Err(IpcError::InvalidConfiguration);
        }
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("invalid IPC configuration")]
    InvalidConfiguration,
    #[error("request ID space exhausted")]
    RequestIdsExhausted,
    #[error("IPC request is too large")]
    RequestTooLarge,
    #[error("IPC response is too large")]
    ResponseTooLarge,
    #[error("IPC operation timed out")]
    Timeout,
    #[error("IPC service unavailable")]
    Unavailable,
    #[error("invalid IPC response")]
    InvalidResponse,
}

/// JSON-RPC transport for a local custodian process.
pub struct LocalJsonRpcTransport {
    config: IpcConfig,
}

impl LocalJsonRpcTransport {
    pub fn new(config: IpcConfig) -> Result<Self, IpcError> {
        config.validate()?;
        Ok(Self { config })
    }

    async fn call_inner(&self, mut request: JsonRpcRequest) -> Result<JsonRpcResponse, IpcError> {
        let id = next_request_id()?;
        JSONRPC_VERSION.clone_into(&mut request.jsonrpc);
        request.id = id;

        let mut frame = serde_json::to_vec(&request).map_err(|_| IpcError::InvalidResponse)?;
        if frame.len() >= self.config.max_request_bytes {
            return Err(IpcError::RequestTooLarge);
        }
        frame.push(b'\n');

        let stream = timeout(self.config.connect_timeout, connect(&self.config.endpoint))
            .await
            .map_err(|_| IpcError::Timeout)?
            .map_err(|_| IpcError::Unavailable)?;

        let response = timeout(
            self.config.request_timeout,
            exchange(&stream, &frame, self.config.max_response_bytes),
        )
        .await
        .map_err(|_| IpcError::Timeout)??;

        let response: JsonRpcResponse =
            serde_json::from_slice(&response).map_err(|_| IpcError::InvalidResponse)?;
        if response.jsonrpc != JSONRPC_VERSION
            || response.id != id
            || response.result.is_some() == response.error.is_some()
        {
            return Err(IpcError::InvalidResponse);
        }
        Ok(response)
    }
}

impl BearDogTransport for LocalJsonRpcTransport {
    fn call(&self, request: JsonRpcRequest) -> CustodyFuture<'_, JsonRpcResponse> {
        Box::pin(async move {
            self.call_inner(request).await.map_err(|error| match error {
                IpcError::Unavailable | IpcError::Timeout => CustodyError::Unavailable,
                other => CustodyError::Protocol(other.to_string()),
            })
        })
    }
}

/// Serve the strict custodian RPC surface on protected local IPC.
#[cfg(unix)]
pub async fn serve_custodian<C, V>(
    path: PathBuf,
    handler: Arc<CustodianHandler<C, V>>,
    max_request_bytes: usize,
) -> Result<(), IpcError>
where
    C: SecretCustody + 'static,
    V: IdentityVerifier + 'static,
{
    use std::os::unix::fs::PermissionsExt;

    if path.exists() || max_request_bytes == 0 {
        return Err(IpcError::InvalidConfiguration);
    }
    let listener = tokio::net::UnixListener::bind(&path).map_err(|_| IpcError::Unavailable)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        .map_err(|_| IpcError::Unavailable)?;
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| IpcError::Unavailable)?;
        let handler = Arc::clone(&handler);
        tokio::spawn(async move {
            let _ = handle_server_connection(&mut stream, handler, max_request_bytes).await;
        });
    }
}

/// Serve the strict custodian RPC surface on a Windows named pipe.
#[cfg(windows)]
pub async fn serve_custodian<C, V>(
    name: String,
    handler: Arc<CustodianHandler<C, V>>,
    max_request_bytes: usize,
) -> Result<(), IpcError>
where
    C: SecretCustody + 'static,
    V: IdentityVerifier + 'static,
{
    use tokio::net::windows::named_pipe::ServerOptions;

    let endpoint = LocalEndpoint::NamedPipe(name.clone());
    IpcConfig {
        endpoint,
        connect_timeout: Duration::from_secs(1),
        request_timeout: Duration::from_secs(1),
        max_request_bytes,
        max_response_bytes: 1,
    }
    .validate()?;
    loop {
        let mut server = ServerOptions::new()
            .create(&name)
            .map_err(|_| IpcError::Unavailable)?;
        server.connect().await.map_err(|_| IpcError::Unavailable)?;
        let handler = Arc::clone(&handler);
        tokio::spawn(async move {
            let _ = handle_server_connection(&mut server, handler, max_request_bytes).await;
        });
    }
}

async fn handle_server_connection<S, C, V>(
    stream: &mut S,
    handler: Arc<CustodianHandler<C, V>>,
    max_request_bytes: usize,
) -> Result<(), IpcError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    C: SecretCustody,
    V: IdentityVerifier,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut frame = Vec::with_capacity(max_request_bytes.min(8192));
    loop {
        let byte = stream.read_u8().await.map_err(|_| IpcError::Unavailable)?;
        if byte == b'\n' {
            break;
        }
        if frame.len() >= max_request_bytes {
            return Err(IpcError::RequestTooLarge);
        }
        frame.push(byte);
    }
    let request = serde_json::from_slice(&frame).map_err(|_| IpcError::InvalidResponse)?;
    let response = handler.handle(request).await;
    let mut encoded = serde_json::to_vec(&response).map_err(|_| IpcError::InvalidResponse)?;
    encoded.push(b'\n');
    stream
        .write_all(&encoded)
        .await
        .map_err(|_| IpcError::Unavailable)?;
    stream.shutdown().await.map_err(|_| IpcError::Unavailable)
}

fn next_request_id() -> Result<u64, IpcError> {
    let mut current = NEXT_REQUEST_ID.load(Ordering::Relaxed);
    loop {
        let next = current
            .checked_add(1)
            .ok_or(IpcError::RequestIdsExhausted)?;
        match NEXT_REQUEST_ID.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return Ok(current),
            Err(observed) => current = observed,
        }
    }
}

#[cfg(unix)]
type PlatformStream = tokio::net::UnixStream;
#[cfg(windows)]
type PlatformStream = tokio::net::windows::named_pipe::NamedPipeClient;

#[cfg(unix)]
async fn connect(endpoint: &LocalEndpoint) -> io::Result<PlatformStream> {
    let LocalEndpoint::Unix(path) = endpoint;
    tokio::net::UnixStream::connect(path).await
}

#[cfg(windows)]
async fn connect(endpoint: &LocalEndpoint) -> io::Result<PlatformStream> {
    use tokio::net::windows::named_pipe::ClientOptions;

    let LocalEndpoint::NamedPipe(name) = endpoint;
    ClientOptions::new().open(name)
}

async fn exchange(
    stream: &PlatformStream,
    request: &[u8],
    max_response_bytes: usize,
) -> Result<Vec<u8>, IpcError> {
    write_all(stream, request).await?;

    let mut response = Vec::with_capacity(max_response_bytes.min(8192));
    let mut chunk = [0_u8; 4096];
    loop {
        stream.readable().await.map_err(|_| IpcError::Unavailable)?;
        match stream.try_read(&mut chunk) {
            Ok(0) => return Err(IpcError::InvalidResponse),
            Ok(read) => {
                if let Some(newline) = chunk[..read].iter().position(|byte| *byte == b'\n') {
                    if chunk[newline + 1..read]
                        .iter()
                        .any(|byte| !byte.is_ascii_whitespace())
                    {
                        return Err(IpcError::InvalidResponse);
                    }
                    if response.len().saturating_add(newline) > max_response_bytes {
                        return Err(IpcError::ResponseTooLarge);
                    }
                    response.extend_from_slice(&chunk[..newline]);
                    if response.last() == Some(&b'\r') {
                        response.pop();
                    }
                    return if response.is_empty() {
                        Err(IpcError::InvalidResponse)
                    } else {
                        Ok(response)
                    };
                }
                if response.len().saturating_add(read) > max_response_bytes {
                    return Err(IpcError::ResponseTooLarge);
                }
                response.extend_from_slice(&chunk[..read]);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => return Err(IpcError::Unavailable),
        }
    }
}

async fn write_all(stream: &PlatformStream, mut bytes: &[u8]) -> Result<(), IpcError> {
    while !bytes.is_empty() {
        stream.writable().await.map_err(|_| IpcError::Unavailable)?;
        match stream.try_write(bytes) {
            Ok(0) => return Err(IpcError::Unavailable),
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => return Err(IpcError::Unavailable),
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::net::UnixStream;

    #[test]
    fn request_ids_are_unique() {
        let first = next_request_id().expect("request ID");
        let second = next_request_id().expect("request ID");
        assert_ne!(first, second);
    }

    #[tokio::test]
    async fn response_cap_is_enforced_before_parsing() {
        let (mut client, server) = UnixStream::pair().expect("socket pair");
        let server_task = tokio::spawn(async move {
            server.writable().await.expect("writable");
            let _ = server.try_write(b"12345\n");
        });
        let error = exchange(&mut client, b"{}\n", 4)
            .await
            .expect_err("oversize response");
        assert!(matches!(error, IpcError::ResponseTooLarge));
        server_task.await.expect("server task");
    }

    #[tokio::test]
    async fn trailing_frame_is_rejected() {
        let (mut client, server) = UnixStream::pair().expect("socket pair");
        let server_task = tokio::spawn(async move {
            server.writable().await.expect("writable");
            let _ = server.try_write(b"{}\n{\"second\":true}\n");
        });
        let error = exchange(&mut client, b"{}\n", 128)
            .await
            .expect_err("second frame");
        assert!(matches!(error, IpcError::InvalidResponse));
        server_task.await.expect("server task");
    }
}
