use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use ultron_storage::Store;

use crate::scope::ProjectScope;
use crate::tools::{
    AGENT_SESSION_STATUS, AgentSessionStatusTool, PROJECT_CONTEXT, ProjectContextTool, Tool,
    ToolError, ToolSpec,
};

/// Versão anunciada quando o cliente pede uma que não conhecemos.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

/// Versões de protocolo aceitas sem negociação. O servidor responde com a
/// versão pedida quando ela está nesta lista.
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 4] =
    ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

/// Limite de uma mensagem JSON-RPC. Uma linha maior fecha o transporte em vez
/// de consumir memória sem limite.
const MAX_MESSAGE_BYTES: usize = 1 << 20;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Servidor MCP local (Plano Diretor, 5.3).
///
/// Fala JSON-RPC 2.0 sobre stdio. O escopo do projeto decide quais ferramentas
/// aparecem em `tools/list` e quais podem ser chamadas: uma ferramenta fora do
/// escopo é indistinguível de uma inexistente, para não revelar capacidades.
pub struct McpServer {
    scope: ProjectScope,
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl McpServer {
    pub fn new(store: Store, scope: ProjectScope) -> Self {
        let mut server = Self {
            scope,
            tools: BTreeMap::new(),
        };
        server.register(Arc::new(ProjectContextTool::new(
            store.clone(),
            server.scope.project(),
        )));
        server.register(Arc::new(AgentSessionStatusTool::new(store)));
        server
    }

    /// Registra uma ferramenta adicional. O escopo continua valendo: registrar
    /// não concede permissão.
    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.spec().name.to_owned(), tool);
    }

    pub fn project(&self) -> &str {
        self.scope.project()
    }

    /// Ferramentas visíveis para este projeto, em ordem estável.
    pub fn tools(&self) -> Vec<ToolSpec> {
        self.tools
            .values()
            .filter(|tool| self.scope.allows(tool.spec().name))
            .map(|tool| tool.spec())
            .collect()
    }

    /// Trata uma mensagem já decodificada. Devolve `None` para notificações,
    /// que não têm resposta por definição.
    pub async fn handle(&self, request: Value) -> Option<Value> {
        let id = request.get("id").cloned();
        if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return id.map(|id| error(id, INVALID_REQUEST, "jsonrpc deve ser \"2.0\""));
        }
        let Some(method) = request.get("method").and_then(Value::as_str) else {
            return id.map(|id| error(id, INVALID_REQUEST, "requisição sem method"));
        };
        let params = request.get("params");

        // Notificação: nada a responder.
        let id = id?;

        match method {
            "initialize" => Some(success(id, self.initialize(params))),
            "ping" => Some(success(id, json!({}))),
            "tools/list" => Some(success(id, json!({ "tools": self.tools_json() }))),
            "tools/call" => Some(self.call_tool(id, params).await),
            other => Some(error(
                id,
                METHOD_NOT_FOUND,
                &format!("método desconhecido: {other}"),
            )),
        }
    }

    /// Serve mensagens delimitadas por linha até o cliente fechar o stream.
    pub async fn serve<R, W>(&self, reader: R, mut writer: W) -> std::io::Result<()>
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            let read = reader.read_until(b'\n', &mut buffer).await?;
            if read == 0 {
                return Ok(());
            }
            if buffer.len() > MAX_MESSAGE_BYTES {
                let response = error(
                    Value::Null,
                    INVALID_REQUEST,
                    "mensagem maior que o limite do servidor",
                );
                write_response(&mut writer, &response).await?;
                return Ok(());
            }
            let line = String::from_utf8_lossy(&buffer);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let response = match serde_json::from_str::<Value>(line) {
                Ok(request) => self.handle(request).await,
                Err(err) => Some(error(
                    Value::Null,
                    PARSE_ERROR,
                    &format!("JSON inválido: {err}"),
                )),
            };
            if let Some(response) = response {
                write_response(&mut writer, &response).await?;
            }
        }
    }

    fn initialize(&self, params: Option<&Value>) -> Value {
        let requested = params
            .and_then(|params| params.get("protocolVersion"))
            .and_then(Value::as_str);
        let version = requested
            .filter(|version| {
                SUPPORTED_PROTOCOL_VERSIONS
                    .iter()
                    .any(|supported| supported == version)
            })
            .unwrap_or(PROTOCOL_VERSION);
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": "ultron-mcp",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": "Ferramentas locais do Ultron. Cada ferramenta só existe dentro do escopo do projeto.",
        })
    }

    fn tools_json(&self) -> Vec<Value> {
        self.tools().iter().map(|spec| spec.to_json()).collect()
    }

    async fn call_tool(&self, id: Value, params: Option<&Value>) -> Value {
        let Some(params) = params.and_then(Value::as_object) else {
            return error(id, INVALID_PARAMS, "params deve ser um objeto");
        };
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return error(id, INVALID_PARAMS, "params.name ausente");
        };
        let Some(tool) = self.tools.get(name).filter(|_| self.scope.allows(name)) else {
            return error(
                id,
                INVALID_PARAMS,
                &format!("ferramenta fora do escopo do projeto: {name}"),
            );
        };
        let args = match params.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(value) => value.clone(),
        };
        if !args.is_object() {
            return error(id, INVALID_PARAMS, "arguments deve ser um objeto");
        }

        match tool.call(args).await {
            Ok(output) => success(id, output.to_json()),
            Err(ToolError::InvalidArguments(message)) => error(id, INVALID_PARAMS, &message),
            Err(err @ (ToolError::NotFound(_) | ToolError::Failed(_))) => {
                success(id, tool_failure(&err.to_string()))
            }
        }
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message },
    })
}

fn tool_failure(message: &str) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

async fn write_response<W>(writer: &mut W, response: &Value) -> std::io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    let mut bytes = serde_json::to_vec(response)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.flush().await
}

/// Nomes registrados por padrão, úteis para configurar o escopo.
pub const BUILTIN_TOOLS: [&str; 2] = [AGENT_SESSION_STATUS, PROJECT_CONTEXT];
