//! Servidores MCP externos ligados ao próprio Ultron (Gmail, GitHub,
//! Spotify...). As ferramentas deles entram na lista do Ultron e valem para
//! todos os cérebros: o motor Nativo as chama direto e os agentes externos
//! pelo gateway. Cada chamada passa pela política do Ultron.
//!
//! Segurança:
//! - Toda ferramenta externa é L2 com efeito externo (aprovação em qualquer
//!   perfil), a não ser as que o usuário marcou em `allow` (L1, auditadas).
//! - Nome e descrição vindos do servidor são dados não confiáveis: o nome
//!   é saneado e a descrição vai marcada como vinda do servidor externo.
//! - Um servidor que cai ou demora não derruba o Ultron: a chamada falha
//!   com o motivo.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::Mutex;
use ultron_mcp::{
    ExternalToolSpec, McpClient, McpClientError, PROTOCOL_VERSION, parse_response, parse_tool_list,
};
use ultron_providers::ToolDefinition;
use ultron_security::{RiskLevel, ToolRule};

use crate::config::McpServerSettings;

/// Prefixo das ferramentas externas no Ultron.
pub const EXTERNAL_PREFIX: &str = "ext_";
/// Limite de nome das APIs de modelo.
const MAX_TOOL_NAME: usize = 64;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_RESULT_BYTES: usize = 64 * 1024;

/// Nome da ferramenta no Ultron: `ext_<servidor>_<ferramenta>`, só
/// `[a-z0-9_]`, no máximo 64 caracteres.
pub fn tool_name(server: &str, tool: &str) -> String {
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect()
    };
    let mut name = format!("{EXTERNAL_PREFIX}{}_{}", clean(server), clean(tool));
    name.truncate(MAX_TOOL_NAME);
    name
}

/// Nome de servidor aceito: letras, números, `-` e `_`, até 24.
pub fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 24
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Troca `${VAR}` pelo valor da variável de ambiente (vazio se não existe).
pub fn expand_env(value: &str, get: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                out.push_str(&get(&after[..end]).unwrap_or_default());
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Transporte de um servidor conectado.
enum Transport {
    Stdio {
        client: Box<McpClient<ChildStdout, ChildStdin>>,
        _child: Child,
    },
    Http(HttpTransport),
}

impl Transport {
    async fn call(&self, tool: &str, arguments: Value) -> Result<Value, McpClientError> {
        match self {
            Self::Stdio { client, .. } => client.call_tool(tool, arguments).await,
            Self::Http(http) => {
                http.request(
                    "tools/call",
                    json!({ "name": tool, "arguments": arguments }),
                )
                .await
            }
        }
    }
}

/// MCP por HTTP ("streamable HTTP"): cada mensagem é um POST; a resposta
/// vem em JSON ou em SSE.
struct HttpTransport {
    url: String,
    headers: BTreeMap<String, String>,
    client: reqwest::Client,
    session: Mutex<Option<String>>,
    next_id: std::sync::atomic::AtomicU64,
}

impl HttpTransport {
    async fn post(&self, body: &Value) -> Result<reqwest::Response, McpClientError> {
        let mut request = self
            .client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL_VERSION);
        for (name, value) in &self.headers {
            request = request.header(name, value);
        }
        if let Some(session) = self.session.lock().await.as_ref() {
            request = request.header("mcp-session-id", session);
        }
        let response = request
            .json(body)
            .send()
            .await
            .map_err(|e| McpClientError::Protocol(format!("HTTP: {e}")))?;
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            *self.session.lock().await = Some(session.to_owned());
        }
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(McpClientError::Protocol(format!(
                "HTTP {status}: o servidor pediu login; configure o token em \"headers\""
            )));
        }
        if !status.is_success() {
            return Err(McpClientError::Protocol(format!("HTTP {status}")));
        }
        Ok(response)
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, McpClientError> {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let response = self
            .post(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        let is_sse = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/event-stream"));
        let text = response
            .text()
            .await
            .map_err(|e| McpClientError::Protocol(format!("HTTP: {e}")))?;
        let message = if is_sse {
            sse_response(&text, id)
                .ok_or_else(|| McpClientError::Protocol(String::from("SSE sem a resposta")))?
        } else {
            serde_json::from_str(&text)
                .map_err(|e| McpClientError::Protocol(format!("JSON inválido: {e}")))?
        };
        parse_response(&message)
    }

    async fn notify(&self, method: &str) -> Result<(), McpClientError> {
        self.post(&json!({ "jsonrpc": "2.0", "method": method, "params": {} }))
            .await
            .map(|_| ())
    }
}

/// A mensagem com o `id` pedido dentro de um corpo SSE.
pub fn sse_response(body: &str, id: u64) -> Option<Value> {
    let mut data = String::new();
    let mut found = None;
    let mut flush = |data: &mut String| {
        if !data.is_empty() {
            if let Ok(message) = serde_json::from_str::<Value>(data)
                && message.get("id").and_then(Value::as_u64) == Some(id)
            {
                found = Some(message);
            }
            data.clear();
        }
    };
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.trim_start());
        } else if line.trim().is_empty() {
            flush(&mut data);
        }
    }
    flush(&mut data);
    found
}

/// Servidor conectado e as ferramentas dele.
struct Server {
    name: String,
    transport: Transport,
    allow: Vec<String>,
    tools: Vec<ExternalToolSpec>,
}

/// Estado de cada servidor, para as Configurações.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerStatus {
    pub name: String,
    pub connected: bool,
    pub tools: usize,
    pub detail: String,
}

/// Todos os servidores externos.
#[derive(Default)]
pub struct ExternalMcps {
    servers: Vec<Arc<Server>>,
    status: Vec<ServerStatus>,
}

impl std::fmt::Debug for ExternalMcps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExternalMcps")
            .field("status", &self.status)
            .finish()
    }
}

impl ExternalMcps {
    /// Conecta os servidores ligados, em paralelo; o que falhar fica no
    /// status com o motivo.
    pub async fn connect(settings: &[McpServerSettings], cwd: &Path) -> Self {
        let attempts = settings.iter().filter(|s| s.enabled).map(|s| async move {
            let result = tokio::time::timeout(CONNECT_TIMEOUT, connect_one(s, cwd))
                .await
                .unwrap_or_else(|_| Err(String::from("não respondeu em 30 s")));
            (s.name.clone(), result)
        });
        let mut external = Self::default();
        let mut seen = std::collections::BTreeSet::new();
        for (name, result) in futures_util::future::join_all(attempts).await {
            match result {
                Ok(server) if seen.insert(server.name.clone()) => {
                    external.status.push(ServerStatus {
                        name: name.clone(),
                        connected: true,
                        tools: server.tools.len(),
                        detail: String::new(),
                    });
                    external.servers.push(Arc::new(server));
                }
                Ok(_) => external.status.push(ServerStatus {
                    name,
                    connected: false,
                    tools: 0,
                    detail: String::from("nome repetido"),
                }),
                Err(detail) => external.status.push(ServerStatus {
                    name,
                    connected: false,
                    tools: 0,
                    detail,
                }),
            }
        }
        external
    }

    pub fn status(&self) -> &[ServerStatus] {
        &self.status
    }

    fn find(&self, name: &str) -> Option<(&Arc<Server>, &ExternalToolSpec)> {
        self.servers.iter().find_map(|server| {
            server
                .tools
                .iter()
                .find(|t| tool_name(&server.name, &t.remote_name) == name)
                .map(|t| (server, t))
        })
    }

    pub fn is_external(&self, name: &str) -> bool {
        name.starts_with(EXTERNAL_PREFIX) && self.find(name).is_some()
    }

    /// Regras: L2 com efeito externo; L1 para as liberadas em `allow`.
    pub fn rules(&self) -> Vec<ToolRule> {
        let mut rules = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for server in &self.servers {
            for tool in &server.tools {
                let name = tool_name(&server.name, &tool.remote_name);
                if !seen.insert(name.clone()) {
                    continue;
                }
                let allowed = server.allow.iter().any(|a| a == &tool.remote_name);
                rules.push(ToolRule {
                    tool: name,
                    risk: if allowed {
                        RiskLevel::L1
                    } else {
                        RiskLevel::L2
                    },
                    external_effect: !allowed,
                });
            }
        }
        rules
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        let mut seen = std::collections::BTreeSet::new();
        self.servers
            .iter()
            .flat_map(|server| {
                server.tools.iter().map(move |tool| {
                    let description: String = tool.description.chars().take(1000).collect();
                    ToolDefinition {
                        name: tool_name(&server.name, &tool.remote_name),
                        description: format!(
                            "[MCP externo '{}', ferramenta {}] {description}",
                            server.name, tool.remote_name
                        ),
                        input_schema: if tool.input_schema.is_object() {
                            tool.input_schema.clone()
                        } else {
                            json!({ "type": "object" })
                        },
                    }
                })
            })
            .filter(|def| seen.insert(def.name.clone()))
            .collect()
    }

    /// Chama a ferramenta e devolve o texto do resultado.
    pub async fn call(&self, name: &str, arguments: Value) -> Result<String, String> {
        let (server, tool) = self
            .find(name)
            .ok_or_else(|| format!("ferramenta externa desconhecida: {name}"))?;
        let result = tokio::time::timeout(
            CALL_TIMEOUT,
            server.transport.call(&tool.remote_name, arguments),
        )
        .await
        .map_err(|_| format!("'{}' não respondeu em 120 s", server.name))?
        .map_err(|e| format!("'{}': {e}", server.name))?;
        let text = result_text(&result);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(text)
    }
}

/// Junta o texto de um resultado `tools/call` (conteúdo de texto; o resto
/// vira um aviso), truncado.
pub fn result_text(result: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(items) = result.get("content").and_then(Value::as_array) {
        for item in items {
            match item.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                        parts.push(text.to_owned());
                    }
                }
                Some(other) => parts.push(format!("[conteúdo {other} omitido]")),
                None => {}
            }
        }
    }
    if parts.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        parts.push(structured.to_string());
    }
    let mut text = parts.join("\n");
    if text.is_empty() {
        text = String::from("(sem conteúdo)");
    }
    if text.len() > MAX_RESULT_BYTES {
        let mut end = MAX_RESULT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text = format!("{}\n… [truncado]", &text[..end]);
    }
    text
}

async fn connect_one(settings: &McpServerSettings, cwd: &Path) -> Result<Server, String> {
    if !valid_server_name(&settings.name) {
        return Err(String::from(
            "nome inválido (use letras, números, - e _, até 24)",
        ));
    }
    let env = |key: &str| std::env::var(key).ok();
    let (transport, tools) = match (&settings.command, &settings.url) {
        (Some(command), None) => {
            let program = crate::app::which(command).unwrap_or_else(|| command.into());
            let mut cmd = ultron_providers::command_for(&program);
            cmd.args(&settings.args)
                .current_dir(cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            for (key, value) in &settings.env {
                cmd.env(key, expand_env(value, env));
            }
            let mut child = cmd
                .spawn()
                .map_err(|e| format!("não foi possível iniciar '{command}': {e}"))?;
            let stdin = child.stdin.take().ok_or("sem stdin")?;
            let stdout = child.stdout.take().ok_or("sem stdout")?;
            let client = McpClient::new(settings.name.clone(), stdout, stdin);
            client.initialize().await.map_err(|e| e.to_string())?;
            let tools = client.list_tools().await.map_err(|e| e.to_string())?;
            (
                Transport::Stdio {
                    client: Box::new(client),
                    _child: child,
                },
                tools,
            )
        }
        (None, Some(url)) => {
            if !(url.starts_with("https://")
                || url.starts_with("http://127.0.0.1")
                || url.starts_with("http://localhost"))
            {
                return Err(String::from("use https (http só para 127.0.0.1/localhost)"));
            }
            let http = HttpTransport {
                url: url.clone(),
                headers: settings
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), expand_env(v, env)))
                    .collect(),
                client: reqwest::Client::builder()
                    .timeout(CALL_TIMEOUT)
                    .build()
                    .map_err(|e| e.to_string())?,
                session: Mutex::new(None),
                next_id: std::sync::atomic::AtomicU64::new(1),
            };
            http.request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "ultron", "version": env!("CARGO_PKG_VERSION") },
                }),
            )
            .await
            .map_err(|e| e.to_string())?;
            http.notify("notifications/initialized")
                .await
                .map_err(|e| e.to_string())?;
            let list = http
                .request("tools/list", json!({}))
                .await
                .map_err(|e| e.to_string())?;
            let tools = parse_tool_list(&settings.name, &list).map_err(|e| e.to_string())?;
            (Transport::Http(http), tools)
        }
        _ => return Err(String::from("informe \"command\" ou \"url\" (só um)")),
    };
    Ok(Server {
        name: settings.name.clone(),
        transport,
        allow: settings.allow.clone(),
        tools,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_saneados_e_curtos() {
        assert_eq!(
            tool_name("github", "create_issue"),
            "ext_github_create_issue"
        );
        assert_eq!(tool_name("my-mail", "send.Email"), "ext_my_mail_send_email");
        assert!(tool_name("x", &"y".repeat(100)).len() <= 64);
        assert!(valid_server_name("github-2"));
        assert!(!valid_server_name("git hub"));
        assert!(!valid_server_name(""));
    }

    #[test]
    fn expande_variaveis_do_ambiente() {
        let get = |k: &str| (k == "TOKEN").then(|| String::from("abc"));
        assert_eq!(expand_env("Bearer ${TOKEN}", get), "Bearer abc");
        assert_eq!(expand_env("${NADA}x", get), "x");
        assert_eq!(expand_env("sem ${fim", get), "sem ${fim");
    }

    #[test]
    fn acha_a_resposta_no_sse() {
        let body = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"log\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":7,\"result\":{\"ok\":true}}\n\n";
        assert_eq!(sse_response(body, 7).unwrap()["result"]["ok"], true);
        assert!(sse_response(body, 8).is_none());
    }

    #[test]
    fn texto_do_resultado() {
        let r = json!({ "content": [
            { "type": "text", "text": "oi" },
            { "type": "image", "data": "..." },
        ]});
        assert_eq!(result_text(&r), "oi\n[conteúdo image omitido]");
        assert_eq!(result_text(&json!({})), "(sem conteúdo)");
    }
}
