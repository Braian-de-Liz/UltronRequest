//! Transporte HTTP em loopback com autenticação local obrigatória para o
//! MCP Server do Ultron (TDD.md, Fase 5 — FR-012 / FR-013).
//!
//! Invariantes:
//! 1. Só aceita endereços de loopback (`127.0.0.1` ou `::1`).
//! 2. Exige token não vazio em `Authorization: Bearer <token>` (comparação em
//!    tempo constante); ausência ou divergência devolve `401 Unauthorized` sem
//!    acionar o `McpServer`.

use std::net::SocketAddr;
use std::sync::Arc;

use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::McpServer;

const MAX_HTTP_BODY_BYTES: usize = 1 << 20;

#[derive(Debug, Error)]
pub enum LoopbackError {
    #[error("endereço fora de loopback não é permitido: {0}")]
    NonLoopbackAddress(SocketAddr),
    #[error("token de autenticação local não pode ser vazio")]
    EmptyToken,
    #[error("erro de I/O no servidor loopback: {0}")]
    Io(#[from] std::io::Error),
}

/// Servidor MCP local em loopback com autenticação por token Bearer.
pub struct LoopbackMcpServer {
    listener: TcpListener,
    local_addr: SocketAddr,
    server: Arc<McpServer>,
    auth_token: String,
}

impl LoopbackMcpServer {
    /// Vincula o servidor exclusivamente em loopback e valida o token local.
    pub async fn bind(
        addr: SocketAddr,
        auth_token: impl Into<String>,
        server: Arc<McpServer>,
    ) -> Result<Self, LoopbackError> {
        if !addr.ip().is_loopback() {
            return Err(LoopbackError::NonLoopbackAddress(addr));
        }
        let auth_token = auth_token.into();
        if auth_token.trim().is_empty() {
            return Err(LoopbackError::EmptyToken);
        }
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;
        Ok(Self {
            listener,
            local_addr,
            server,
            auth_token,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Executa o loop de atendimento até o sinal de shutdown.
    pub async fn serve(self, mut shutdown: watch::Receiver<bool>) -> Result<(), LoopbackError> {
        let token = Arc::new(self.auth_token);
        loop {
            tokio::select! {
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                }
                accepted = self.listener.accept() => {
                    let (stream, _peer) = accepted?;
                    let server = self.server.clone();
                    let token = token.clone();
                    tokio::spawn(async move {
                        let _ = handle_connection(stream, &server, &token).await;
                    });
                }
            }
        }
        Ok(())
    }
}

async fn handle_connection(
    stream: TcpStream,
    server: &McpServer,
    expected_token: &str,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).await? == 0 {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");

    let mut content_length: usize = 0;
    let mut auth_header: Option<String> = None;

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).await?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let lower = name.trim().to_ascii_lowercase();
            let val = value.trim();
            if lower == "content-length" {
                content_length = val.parse().unwrap_or(0);
            } else if lower == "authorization" {
                auth_header = Some(val.to_owned());
            }
        }
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        return write_http_response(
            reader.into_inner(),
            "413 Payload Too Large",
            "{\"error\":\"payload too large\"}",
        )
        .await;
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).await?;
    }
    let stream = reader.into_inner();

    if method != "POST" || path != "/mcp" {
        return write_http_response(stream, "404 Not Found", "{\"error\":\"not found\"}").await;
    }

    let authorized = auth_header
        .as_deref()
        .and_then(|h| h.strip_prefix("Bearer "))
        .is_some_and(|provided| constant_time_eq(provided.as_bytes(), expected_token.as_bytes()));

    if !authorized {
        return write_http_response(stream, "401 Unauthorized", "{\"error\":\"unauthorized\"}")
            .await;
    }

    let Ok(rpc_req) = serde_json::from_slice::<Value>(&body) else {
        return write_http_response(
            stream,
            "400 Bad Request",
            "{\"jsonrpc\":\"2.0\",\"id\":null,\"error\":{\"code\":-32700,\"message\":\"JSON inválido\"}}",
        )
        .await;
    };

    match server.handle(rpc_req).await {
        Some(resp) => {
            let payload = resp.to_string();
            write_http_response(stream, "200 OK", &payload).await
        }
        None => write_http_response(stream, "202 Accepted", "").await,
    }
}

async fn write_http_response(
    mut stream: TcpStream,
    status: &str,
    body: &str,
) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
