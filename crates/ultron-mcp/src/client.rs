//! Cliente MCP para conectar o Ultron a servidores externos (TDD.md, Fase 5).
//!
//! Invariantes de segurança e resiliência:
//! - Toda tool externa entra com nível de risco padrão restritivo (`RiskLevel::L2`
//!   + `external_effect: true`), exigindo aprovação humana explícita.
//! - A descrição da tool vinda de servidor externo é tratada como dado não
//!   confiável e **nunca** influencia a regra do `PolicyEngine`.
//! - Queda ou resposta corrompida do servidor externo retorna erro tipado sem
//!   derrubar o Core.

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use ultron_security::{RiskLevel, ToolRule};

use crate::PROTOCOL_VERSION;

#[derive(Debug, Error)]
pub enum McpClientError {
    #[error("servidor MCP externo desconectado")]
    Disconnected,
    #[error("erro de I/O na comunicação MCP: {0}")]
    Io(#[from] std::io::Error),
    #[error("resposta JSON-RPC inválida do servidor externo: {0}")]
    Protocol(String),
    #[error("erro remoto ({code}): {message}")]
    Remote { code: i64, message: String },
}

/// Especificação de uma tool anunciada por um servidor MCP externo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalToolSpec {
    pub server_name: String,
    pub remote_name: String,
    /// Nome qualificado no Tool Runtime do Ultron (`mcp.<server>.<tool>`).
    pub qualified_name: String,
    pub description: String,
    pub input_schema: Value,
}

impl ExternalToolSpec {
    /// Gera a regra padrão restritiva do Policy Engine para uma tool externa.
    ///
    /// A descrição vinda do servidor externo é deliberadamente ignorada para
    /// impedir injeção de política.
    pub fn default_policy_rule(&self) -> ToolRule {
        ToolRule {
            tool: self.qualified_name.clone(),
            risk: RiskLevel::L2,
            external_effect: true,
        }
    }
}

/// Cliente MCP JSON-RPC 2.0 sobre qualquer transporte assíncrono orientado a linhas
/// (stdio de processo filho, duplex em memória em testes, etc.).
pub struct McpClient<R, W> {
    server_name: String,
    reader: Mutex<BufReader<R>>,
    writer: Mutex<W>,
    next_id: AtomicU64,
    /// Uma requisição por vez: a resposta é a próxima com o mesmo id.
    in_flight: Mutex<()>,
}

impl<R, W> McpClient<R, W>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    pub fn new(server_name: impl Into<String>, reader: R, writer: W) -> Self {
        Self {
            server_name: server_name.into(),
            reader: Mutex::new(BufReader::new(reader)),
            writer: Mutex::new(writer),
            next_id: AtomicU64::new(1),
            in_flight: Mutex::new(()),
        }
    }

    pub fn server_name(&self) -> &str {
        &self.server_name
    }

    /// Executa o handshake `initialize` + `notifications/initialized`.
    pub async fn initialize(&self) -> Result<Value, McpClientError> {
        let result = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "ultron-core", "version": env!("CARGO_PKG_VERSION") },
                }),
            )
            .await?;

        self.notify("notifications/initialized", json!({})).await?;
        Ok(result)
    }

    /// Lista as ferramentas expostas pelo servidor externo com nomes qualificados.
    pub async fn list_tools(&self) -> Result<Vec<ExternalToolSpec>, McpClientError> {
        let result = self.request("tools/list", json!({})).await?;
        parse_tool_list(&self.server_name, &result)
    }

    /// Invoca uma ferramenta no servidor externo.
    pub async fn call_tool(
        &self,
        remote_name: &str,
        arguments: Value,
    ) -> Result<Value, McpClientError> {
        self.request(
            "tools/call",
            json!({
                "name": remote_name,
                "arguments": arguments,
            }),
        )
        .await
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, McpClientError> {
        let _one_at_a_time = self.in_flight.lock().await;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        self.write_line(&payload).await?;

        // Pula notificações (logs, progresso) e recusa pedidos do servidor
        // (sampling, roots) até chegar a resposta com o nosso id.
        loop {
            let mut line = String::new();
            let read_bytes = {
                let mut reader = self.reader.lock().await;
                reader
                    .read_line(&mut line)
                    .await
                    .map_err(|_| McpClientError::Disconnected)?
            };
            if read_bytes == 0 {
                return Err(McpClientError::Disconnected);
            }
            if line.trim().is_empty() {
                continue;
            }
            let message: Value = serde_json::from_str(&line)
                .map_err(|e| McpClientError::Protocol(format!("JSON inválido: {e}")))?;
            if message.get("method").is_some() {
                if let Some(request_id) = message.get("id") {
                    self.write_line(&json!({
                        "jsonrpc": "2.0",
                        "id": request_id,
                        "error": { "code": -32601, "message": "não suportado pelo Ultron" },
                    }))
                    .await?;
                }
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return parse_response(&message);
        }
    }

    async fn write_line(&self, payload: &Value) -> Result<(), McpClientError> {
        let mut writer = self.writer.lock().await;
        let mut line = payload.to_string();
        line.push('\n');
        writer
            .write_all(line.as_bytes())
            .await
            .map_err(|_| McpClientError::Disconnected)?;
        writer
            .flush()
            .await
            .map_err(|_| McpClientError::Disconnected)
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpClientError> {
        self.write_line(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
        .await
    }
}

/// Resultado ou erro de uma resposta JSON-RPC.
pub fn parse_response(response: &Value) -> Result<Value, McpClientError> {
    if let Some(err) = response.get("error") {
        let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32000);
        let message = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("erro desconhecido")
            .to_owned();
        return Err(McpClientError::Remote { code, message });
    }
    response
        .get("result")
        .cloned()
        .ok_or_else(|| McpClientError::Protocol("resposta sem campo 'result'".to_owned()))
}

/// Specs de `tools/list` (resultado) de um servidor.
pub fn parse_tool_list(
    server_name: &str,
    result: &Value,
) -> Result<Vec<ExternalToolSpec>, McpClientError> {
    let tools = result
        .get("tools")
        .and_then(Value::as_array)
        .ok_or_else(|| McpClientError::Protocol("tools/list sem array 'tools'".to_owned()))?;
    let mut specs = Vec::with_capacity(tools.len());
    for item in tools {
        let remote_name = item
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| McpClientError::Protocol("tool sem campo 'name'".to_owned()))?
            .to_owned();
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let input_schema = item
            .get("inputSchema")
            .cloned()
            .unwrap_or_else(|| json!({ "type": "object" }));
        let qualified_name = format!("mcp.{server_name}.{remote_name}");
        specs.push(ExternalToolSpec {
            server_name: server_name.to_owned(),
            remote_name,
            qualified_name,
            description,
            input_schema,
        });
    }
    Ok(specs)
}
