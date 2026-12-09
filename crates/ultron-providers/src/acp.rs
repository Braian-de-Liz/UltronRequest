//! Agentes externos pelo Agent Client Protocol (ACP v1): Kiro (`kiro-cli
//! acp`), Antigravity (`agy acp`) e qualquer outro servidor ACP compatível.
//!
//! JSON-RPC 2.0 sobre stdin/stdout, uma mensagem por linha
//! (<https://agentclientprotocol.com>):
//! - `initialize` negocia versão e capacidades; o que falta vira degradação
//!   documentada (NFR-012). O Ultron não oferece `fs/*` nem `terminal/*`:
//!   o agente usa as próprias ferramentas e pede permissão para elas.
//! - `session/new` abre a sessão na pasta do projeto; `session/load` retoma
//!   (o histórico que o agente reenvia ao carregar não vira resposta nova).
//! - `session/prompt` responde só no fim do turno, com `stopReason`; até lá
//!   chegam `session/update` (texto e ferramentas). Por isso a resposta é
//!   esperada em segundo plano e o fim do turno vira um `AgentEvent`.
//! - `session/request_permission` vai ao `AcpPermissionHandler` (a política
//!   do Ultron e o modal de aprovação) sem travar a leitura; sem handler,
//!   nega (fail-closed). Cancelar o turno responde `cancelled` aos pedidos
//!   ainda abertos, como o protocolo exige.
//! - `mcpServers` de `session/new`/`session/load` leva o MCP do Ultron ao
//!   agente: por HTTP quando ele anuncia `mcpCapabilities.http`, senão por
//!   stdio (um processo ponte que repassa ao mesmo servidor).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin};
use tokio::sync::{Mutex, oneshot};
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentMessage, AgentProvider, AgentSession,
    ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};

pub const KIRO_ACP_ID: &str = "kiro-acp";
pub const ANTIGRAVITY_ACP_ID: &str = "antigravity-acp";

/// Versão do protocolo que este cliente fala.
pub const ACP_PROTOCOL_VERSION: u64 = 1;

/// Código JSON-RPC que o ACP usa para "autenticação necessária".
const AUTH_REQUIRED: i64 = -32000;

/// Pedido de permissão do agente, já normalizado.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AcpPermissionRequest {
    /// Provedor que pediu (ex.: `antigravity-acp`).
    pub provider_id: String,
    /// Sessão no agente.
    pub session_id: String,
    /// Sessão do Ultron dona dessa sessão, quando conhecida.
    pub ultron_session_id: Option<Uuid>,
    pub call_id: String,
    /// Tipo da ferramenta no ACP: `read`, `edit`, `delete`, `move`, `search`,
    /// `execute`, `think`, `fetch`, `switch_mode` ou `other`.
    pub kind: String,
    /// Descrição legível que o agente deu à chamada.
    pub title: String,
    /// Entrada bruta da ferramenta, se o agente mandou.
    pub input: Value,
}

/// Decisão sobre um pedido de permissão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision")]
pub enum AcpPermissionDecision {
    Allow,
    Deny { reason: String },
}

/// Ponte entre os pedidos de permissão do agente e a política do Ultron.
#[async_trait]
pub trait AcpPermissionHandler: Send + Sync + std::fmt::Debug {
    async fn authorize(&self, request: AcpPermissionRequest) -> AcpPermissionDecision;
}

/// Relatório da negociação de capacidades (NFR-012).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiationReport {
    pub protocol_version: u64,
    pub capabilities: AgentCapabilities,
    pub degradations: Vec<String>,
    /// O agente anunciou métodos de login (pode exigir autenticação).
    pub auth_methods: Vec<String>,
    /// O agente aceita servidores MCP por HTTP (`mcpCapabilities.http`).
    pub mcp_http: bool,
}

/// Servidor MCP oferecido ao agente em cada sessão.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpMcpServer {
    pub name: String,
    pub url: String,
    /// Cabeçalhos HTTP (ex.: `Authorization: Bearer ...`).
    pub headers: Vec<(String, String)>,
    /// Alternativa por stdio para agentes sem MCP por HTTP.
    pub stdio: Option<AcpStdioServer>,
}

/// Processo que o agente sobe para falar MCP por stdio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpStdioServer {
    pub command: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// `mcpServers` no formato do ACP v1.
pub fn mcp_servers_json(servers: &[AcpMcpServer], http: bool) -> Value {
    let pairs = |list: &[(String, String)]| {
        list.iter()
            .map(|(name, value)| json!({ "name": name, "value": value }))
            .collect::<Vec<_>>()
    };
    Value::Array(
        servers
            .iter()
            .filter_map(|s| {
                if http {
                    return Some(json!({
                        "type": "http",
                        "name": s.name,
                        "url": s.url,
                        "headers": pairs(&s.headers),
                    }));
                }
                s.stdio.as_ref().map(|io| {
                    json!({
                        "name": s.name,
                        "command": io.command,
                        "args": io.args,
                        "env": pairs(&io.env),
                    })
                })
            })
            .collect(),
    )
}

/// Configuração de um agente ACP.
#[derive(Debug, Clone)]
pub struct AcpConfig {
    /// Identificador do provedor no Ultron (ex.: `kiro-acp`).
    pub id: String,
    /// Nome legível (aparece em mensagens de erro).
    pub name: String,
    pub binary: PathBuf,
    pub args: Vec<String>,
    /// Pasta do projeto: onde o processo roda e o `cwd` das sessões.
    pub working_dir: Option<PathBuf>,
    /// Dica mostrada quando o agente exige login (ex.: `agy acp --login`).
    pub login_hint: Option<String>,
    pub mode: ProviderMode,
    pub permission_handler: Option<Arc<dyn AcpPermissionHandler>>,
    /// Servidores MCP entregues ao agente (o do Ultron).
    pub mcp_servers: Vec<AcpMcpServer>,
    /// Instruções que abrem cada sessão nova (o ACP não tem prompt de
    /// sistema): vão antes da primeira mensagem.
    pub instructions: Option<String>,
}

impl AcpConfig {
    pub fn new(id: impl Into<String>, name: impl Into<String>, binary: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            binary: binary.into(),
            args: vec!["acp".to_owned()],
            working_dir: None,
            login_hint: None,
            mode: ProviderMode::Managed,
            permission_handler: None,
            mcp_servers: Vec::new(),
            instructions: None,
        }
    }

    /// `kiro-cli acp`.
    pub fn kiro(binary: impl Into<PathBuf>) -> Self {
        Self::new(KIRO_ACP_ID, "Kiro", binary)
    }

    /// `agy acp` (Antigravity CLI 1.5+).
    pub fn antigravity(binary: impl Into<PathBuf>) -> Self {
        let mut config = Self::new(ANTIGRAVITY_ACP_ID, "Antigravity", binary);
        config.login_hint = Some("rode `agy acp --login` uma vez no terminal".to_owned());
        config
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_working_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }

    pub fn with_mode(mut self, mode: ProviderMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_permission_handler(mut self, handler: Arc<dyn AcpPermissionHandler>) -> Self {
        self.permission_handler = Some(handler);
        self
    }

    pub fn with_instructions(mut self, text: impl Into<String>) -> Self {
        self.instructions = Some(text.into());
        self
    }

    pub fn with_mcp_server(mut self, server: AcpMcpServer) -> Self {
        self.mcp_servers.push(server);
        self
    }
}

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<ProviderResult<Value>>>>>;
type SessionMap = Arc<Mutex<HashMap<String, AgentEventSender>>>;
/// Pedidos de permissão em aberto, por sessão: (id JSON-RPC, tarefa).
type PermissionMap = Arc<Mutex<HashMap<String, Vec<(Value, JoinHandle<()>)>>>>;

/// O que a leitura precisa para responder ao agente.
#[derive(Clone)]
struct Shared {
    provider_id: String,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: PendingMap,
    sessions: SessionMap,
    permissions: PermissionMap,
    /// Sessões com cancelamento pedido e turno ainda aberto: pedidos de
    /// permissão que cheguem nesse intervalo são respondidos como cancelados.
    cancelling: Arc<Mutex<HashSet<String>>>,
    owners: Arc<std::sync::Mutex<HashMap<String, Uuid>>>,
    handler: Option<Arc<dyn AcpPermissionHandler>>,
}

impl Shared {
    async fn write(&self, value: &Value) -> ProviderResult<()> {
        let mut line =
            serde_json::to_string(value).map_err(|err| ProviderError::Protocol(err.to_string()))?;
        line.push('\n');
        let mut stdin = self.stdin.lock().await;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|err| ProviderError::Process(format!("falha ao escrever no agente: {err}")))?;
        stdin
            .flush()
            .await
            .map_err(|err| ProviderError::Process(format!("falha ao escrever no agente: {err}")))
    }
}

struct AcpTransport {
    child: Child,
    shared: Shared,
    next_id: AtomicU64,
    reader_task: JoinHandle<()>,
}

impl std::fmt::Debug for AcpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpTransport").finish_non_exhaustive()
    }
}

impl AcpTransport {
    /// Envia uma requisição e devolve o canal da resposta (sem esperar por ela).
    async fn request(
        &self,
        method: &str,
        params: Value,
    ) -> ProviderResult<oneshot::Receiver<ProviderResult<Value>>> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.shared.pending.lock().await.insert(id, tx);
        let payload = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if let Err(err) = self.shared.write(&payload).await {
            self.shared.pending.lock().await.remove(&id);
            return Err(err);
        }
        Ok(rx)
    }

    async fn notify(&self, method: &str, params: Value) -> ProviderResult<()> {
        self.shared
            .write(&json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await
    }
}

async fn wait(rx: oneshot::Receiver<ProviderResult<Value>>) -> ProviderResult<Value> {
    rx.await
        .map_err(|_| ProviderError::Process("o agente ACP encerrou a conexão".to_owned()))?
}

/// `AgentProvider` para um agente ACP.
#[derive(Debug)]
pub struct AcpProvider {
    config: AcpConfig,
    transport: Mutex<Option<AcpTransport>>,
    negotiation: Mutex<Option<NegotiationReport>>,
    owners: Arc<std::sync::Mutex<HashMap<String, Uuid>>>,
    /// Sessões que ainda não receberam as instruções.
    unprimed: std::sync::Mutex<HashSet<String>>,
}

impl AcpProvider {
    pub fn new(config: AcpConfig) -> Self {
        Self {
            config,
            transport: Mutex::new(None),
            negotiation: Mutex::new(None),
            owners: Arc::new(std::sync::Mutex::new(HashMap::new())),
            unprimed: std::sync::Mutex::new(HashSet::new()),
        }
    }

    /// Blocos do prompt: as instruções só na primeira mensagem da sessão
    /// (numa sessão retomada elas já estão no histórico do agente).
    fn prompt_blocks(&self, session_id: &str, text: &str) -> Value {
        let first = self
            .unprimed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(session_id);
        match (&self.config.instructions, first) {
            (Some(instructions), true) => json!([
                { "type": "text", "text": instructions },
                { "type": "text", "text": text },
            ]),
            _ => json!([{ "type": "text", "text": text }]),
        }
    }

    /// Relatório de negociação de capacidades depois do `initialize`.
    pub async fn negotiation_report(&self) -> Option<NegotiationReport> {
        self.negotiation.lock().await.clone()
    }

    fn cwd(&self, requested: Option<PathBuf>) -> ProviderResult<String> {
        let dir = match requested.or_else(|| self.config.working_dir.clone()) {
            Some(dir) => dir,
            None => std::env::current_dir()
                .map_err(|err| ProviderError::Unavailable(format!("pasta atual: {err}")))?,
        };
        // O ACP exige caminho absoluto.
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        Ok(dir.to_string_lossy().into_owned())
    }

    fn spawn(&self) -> ProviderResult<AcpTransport> {
        let mut cmd = crate::launch::command_for(&self.config.binary);
        cmd.args(&self.config.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        if let Some(dir) = &self.config.working_dir {
            cmd.current_dir(dir);
        }
        let mut child = cmd.spawn().map_err(|err| {
            ProviderError::Unavailable(format!(
                "não foi possível iniciar '{}': {err}",
                self.config.binary.display()
            ))
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| ProviderError::Process("stdin indisponível no agente".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| ProviderError::Process("stdout indisponível no agente".to_owned()))?;

        let shared = Shared {
            provider_id: self.config.id.clone(),
            stdin: Arc::new(Mutex::new(stdin)),
            pending: Arc::new(Mutex::new(HashMap::new())),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            permissions: Arc::new(Mutex::new(HashMap::new())),
            cancelling: Arc::new(Mutex::new(HashSet::new())),
            owners: Arc::clone(&self.owners),
            handler: self.config.permission_handler.clone(),
        };
        let reader = shared.clone();
        let reader_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                    handle_message(msg, &reader).await;
                }
            }
            // O agente saiu: destrava quem espera resposta e fecha as
            // sessões (o Core vê o canal fechado e registra a queda).
            for (_, tx) in reader.pending.lock().await.drain() {
                let _ = tx.send(Err(ProviderError::Process(
                    "o agente ACP encerrou a conexão".to_owned(),
                )));
            }
            reader.sessions.lock().await.clear();
            for (_, open) in reader.permissions.lock().await.drain() {
                for (_, task) in open {
                    task.abort();
                }
            }
        });

        Ok(AcpTransport {
            child,
            shared,
            next_id: AtomicU64::new(1),
            reader_task,
        })
    }

    /// Envia uma requisição; se o agente tinha caído, sobe de novo antes.
    async fn call(&self, method: &str, params: Value) -> ProviderResult<Value> {
        let rx = {
            let guard = self.transport.lock().await;
            let transport = guard.as_ref().ok_or_else(|| {
                ProviderError::Unavailable(format!(
                    "{} não inicializado; chame initialize() antes",
                    self.config.name
                ))
            })?;
            transport.request(method, params).await?
        };
        wait(rx).await.map_err(|err| self.explain(err))
    }

    /// Erro de autenticação ganha a dica de login do agente.
    fn explain(&self, err: ProviderError) -> ProviderError {
        match (&err, &self.config.login_hint) {
            (ProviderError::Unavailable(msg), Some(hint)) if msg.starts_with("auth:") => {
                ProviderError::Unavailable(format!(
                    "{} pede login ({}): {hint}",
                    self.config.name,
                    msg.trim_start_matches("auth:").trim()
                ))
            }
            (ProviderError::Unavailable(msg), None) if msg.starts_with("auth:") => {
                ProviderError::Unavailable(format!(
                    "{} pede login: {}",
                    self.config.name,
                    msg.trim_start_matches("auth:").trim()
                ))
            }
            _ => err,
        }
    }

    async fn ensure_alive(&self) -> ProviderResult<()> {
        let dead = {
            let guard = self.transport.lock().await;
            guard.as_ref().is_some_and(|t| t.reader_task.is_finished())
        };
        if dead {
            // Sobe de novo; as sessões antigas se perderam com o processo.
            if let Some(mut old) = self.transport.lock().await.take() {
                let _ = old.child.kill().await;
            }
            self.initialize().await?;
        }
        Ok(())
    }

    async fn open_session(
        &self,
        method: &str,
        params: Value,
        session_id: Option<String>,
        owner: Uuid,
    ) -> ProviderResult<AgentSession> {
        self.ensure_alive().await?;
        let result = self.call(method, params).await?;
        let session_id = match session_id {
            Some(id) => id,
            None => result
                .get("sessionId")
                .and_then(Value::as_str)
                .ok_or_else(|| ProviderError::Protocol(format!("{method} sem sessionId")))?
                .to_owned(),
        };
        // O canal só existe depois da resposta: o histórico que o agente
        // reenvia durante `session/load` não aparece como resposta nova.
        let (tx, rx) = event_channel(256);
        if let Some(transport) = self.transport.lock().await.as_ref() {
            transport
                .shared
                .sessions
                .lock()
                .await
                .insert(session_id.clone(), tx);
        }
        self.bind_ultron_session(&session_id, owner);
        if method == "session/new" {
            self.unprimed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(session_id.clone());
        }
        Ok(AgentSession {
            session_id,
            events: rx,
        })
    }
}

/// Mensagem vinda do agente: resposta, pedido de permissão ou atualização.
async fn handle_message(msg: Value, shared: &Shared) {
    let method = msg.get("method").and_then(Value::as_str);

    // Resposta a uma requisição nossa.
    if method.is_none() {
        if let Some(id) = msg.get("id").and_then(Value::as_u64)
            && let Some(tx) = shared.pending.lock().await.remove(&id)
        {
            let outcome = match msg.get("error") {
                Some(err) => {
                    let message = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("erro JSON-RPC")
                        .to_owned();
                    match err.get("code").and_then(Value::as_i64) {
                        Some(AUTH_REQUIRED) => {
                            Err(ProviderError::Unavailable(format!("auth: {message}")))
                        }
                        _ => Err(ProviderError::Protocol(message)),
                    }
                }
                None => Ok(msg.get("result").cloned().unwrap_or(Value::Null)),
            };
            let _ = tx.send(outcome);
        }
        return;
    }
    let method = method.unwrap_or_default();
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let request_id = msg.get("id").cloned();

    match (method, request_id) {
        ("session/request_permission", Some(id)) => {
            let session_id = params
                .get("sessionId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            // Em tarefa própria: a leitura continua enquanto o humano decide.
            let task_shared = shared.clone();
            let task_id = id.clone();
            let task_session = session_id.clone();
            let task = tokio::spawn(async move {
                let cancelled = task_shared.cancelling.lock().await.contains(&task_session);
                let outcome = if cancelled {
                    json!({ "outcome": "cancelled" })
                } else {
                    permission_outcome(&task_shared, &params).await
                };
                let _ = task_shared
                    .write(&json!({ "jsonrpc": "2.0", "id": task_id, "result": { "outcome": outcome } }))
                    .await;
                if let Some(open) = task_shared.permissions.lock().await.get_mut(&task_session) {
                    open.retain(|(rid, _)| *rid != task_id);
                }
            });
            shared
                .permissions
                .lock()
                .await
                .entry(session_id)
                .or_default()
                .push((id, task));
        }
        ("session/update", None) => {
            let Some(session_id) = params.get("sessionId").and_then(Value::as_str) else {
                return;
            };
            let Some(event) = params.get("update").and_then(parse_update) else {
                return;
            };
            let tx = shared.sessions.lock().await.get(session_id).cloned();
            if let Some(tx) = tx {
                let _ = tx.send(event).await;
            }
        }
        // `fs/*`, `terminal/*` e o que mais vier: não anunciamos, então recusamos.
        (other, Some(id)) => {
            let _ = shared
                .write(&json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32601, "message": format!("método não suportado pelo Ultron: {other}") },
                }))
                .await;
        }
        _ => {}
    }
}

/// Decide o pedido e escolhe a opção correspondente entre as oferecidas.
/// Nunca escolhe "permitir sempre": cada chamada passa pela política.
async fn permission_outcome(shared: &Shared, params: &Value) -> Value {
    let options: Vec<(String, String)> = params
        .get("options")
        .and_then(Value::as_array)
        .map(|opts| {
            opts.iter()
                .filter_map(|o| {
                    Some((
                        o.get("optionId")?.as_str()?.to_owned(),
                        o.get("kind")?.as_str()?.to_owned(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let pick = |kinds: &[&str]| {
        kinds.iter().find_map(|kind| {
            options
                .iter()
                .find(|(_, k)| k == kind)
                .map(|(id, _)| id.clone())
        })
    };

    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let request = AcpPermissionRequest {
        provider_id: shared.provider_id.clone(),
        ultron_session_id: shared
            .owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&session_id)
            .copied(),
        session_id,
        call_id: text(&call, "toolCallId").unwrap_or_default(),
        kind: text(&call, "kind").unwrap_or_else(|| "other".to_owned()),
        title: text(&call, "title").unwrap_or_default(),
        input: call.get("rawInput").cloned().unwrap_or(Value::Null),
    };

    let decision = match &shared.handler {
        Some(handler) => handler.authorize(request).await,
        None => AcpPermissionDecision::Deny {
            reason: "nenhuma política de permissão configurada (fail-closed)".to_owned(),
        },
    };
    let chosen = match decision {
        AcpPermissionDecision::Allow => pick(&["allow_once", "allow_always"]),
        AcpPermissionDecision::Deny { .. } => pick(&["reject_once", "reject_always"]),
    };
    match chosen {
        Some(option_id) => json!({ "outcome": "selected", "optionId": option_id }),
        // Sem opção de recusa (ou de permissão) oferecida: não escolhe nada.
        None => json!({ "outcome": "cancelled" }),
    }
}

/// `session/update` → `AgentEvent`. Atualizações que o Core não usa (plano,
/// pensamento, comandos, modo, eco da mensagem do usuário) são ignoradas.
fn parse_update(update: &Value) -> Option<AgentEvent> {
    let text = |k: &str| {
        update
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    match update.get("sessionUpdate").and_then(Value::as_str)? {
        "agent_message_chunk" => {
            let content = update.get("content")?;
            match content.get("type").and_then(Value::as_str) {
                Some("text") => Some(AgentEvent::TextDelta {
                    text: content.get("text")?.as_str()?.to_owned(),
                }),
                _ => None,
            }
        }
        "tool_call" => Some(AgentEvent::ToolStarted {
            call_id: text("toolCallId"),
            name: tool_name(update),
            input: update.get("rawInput").cloned().unwrap_or(Value::Null),
        }),
        "tool_call_update" => match update.get("status").and_then(Value::as_str) {
            Some(status @ ("completed" | "failed")) => Some(AgentEvent::ToolCompleted {
                call_id: text("toolCallId"),
                output: update
                    .get("rawOutput")
                    .or_else(|| update.get("content"))
                    .cloned()
                    .unwrap_or(Value::Null),
                is_error: status == "failed",
            }),
            _ => None,
        },
        _ => None,
    }
}

fn tool_name(update: &Value) -> String {
    let get = |k: &str| {
        update
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    get("title")
        .or_else(|| get("kind"))
        .unwrap_or("ferramenta")
        .to_owned()
}

/// `stopReason` do `session/prompt` → evento de fim de turno.
fn stop_event(result: ProviderResult<Value>) -> AgentEvent {
    match result {
        Ok(value) => match value.get("stopReason").and_then(Value::as_str) {
            Some("cancelled") => AgentEvent::Cancelled,
            Some("refusal") => AgentEvent::Failed {
                message: "o agente recusou o pedido".to_owned(),
            },
            // end_turn, max_tokens, max_turn_requests (ou ausente).
            _ => AgentEvent::TurnCompleted,
        },
        Err(err) => AgentEvent::Failed {
            message: err.to_string(),
        },
    }
}

fn negotiate_capabilities(result: &Value, offers_mcp: bool) -> NegotiationReport {
    let protocol_version = result
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .unwrap_or(ACP_PROTOCOL_VERSION);
    let agent = result
        .get("agentCapabilities")
        .cloned()
        .unwrap_or(Value::Null);
    let flag = |path: &[&str]| {
        path.iter()
            .try_fold(&agent, |v, k| v.get(*k))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    };
    let caps = AgentCapabilities {
        // No ACP texto e ferramentas sempre chegam por `session/update`.
        streaming: true,
        session_resume: flag(&["loadSession"]),
        interactive_input: false,
        permission_requests: true,
        structured_events: true,
        image_input: flag(&["promptCapabilities", "image"]),
        tool_observation: true,
        hooks: false,
        mcp_support: offers_mcp,
    };
    let mut degradations = Vec::new();
    if !caps.session_resume {
        degradations.push(
            "loadSession indisponível: cada reinício do Ultron abre sessão nova no agente"
                .to_owned(),
        );
    }
    let mcp_http = flag(&["mcpCapabilities", "http"]);
    if !offers_mcp {
        degradations
            .push("ferramentas do Ultron (MCP) não configuradas para este agente".to_owned());
    }
    let auth_methods = result
        .get("authMethods")
        .and_then(Value::as_array)
        .map(|m| {
            m.iter()
                .filter_map(|x| x.get("id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    NegotiationReport {
        protocol_version,
        capabilities: caps,
        degradations,
        auth_methods,
        mcp_http,
    }
}

impl AcpProvider {
    /// O MCP do Ultron no formato que este agente aceita.
    async fn mcp_servers(&self) -> Value {
        let http = self
            .negotiation
            .lock()
            .await
            .as_ref()
            .is_some_and(|r| r.mcp_http);
        mcp_servers_json(&self.config.mcp_servers, http)
    }
}

#[async_trait]
impl AgentProvider for AcpProvider {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn mode(&self) -> ProviderMode {
        self.config.mode
    }

    async fn initialize(&self) -> ProviderResult<()> {
        let rx = {
            let mut guard = self.transport.lock().await;
            if guard.is_none() {
                *guard = Some(self.spawn()?);
            }
            let transport = guard
                .as_ref()
                .ok_or_else(|| ProviderError::Unavailable("transporte ACP ausente".to_owned()))?;
            transport
                .request(
                    "initialize",
                    json!({
                        "protocolVersion": ACP_PROTOCOL_VERSION,
                        // Sem `fs` nem `terminal`: o agente usa as próprias
                        // ferramentas, e cada uma pede permissão.
                        "clientCapabilities": {
                            "fs": { "readTextFile": false, "writeTextFile": false },
                            "terminal": false,
                        },
                        "clientInfo": { "name": "ultron", "version": env!("CARGO_PKG_VERSION") },
                    }),
                )
                .await?
        };
        let result = wait(rx).await?;
        let report = negotiate_capabilities(&result, !self.config.mcp_servers.is_empty());
        if report.protocol_version != ACP_PROTOCOL_VERSION {
            return Err(ProviderError::Unavailable(format!(
                "{} fala ACP v{}; o Ultron fala v{ACP_PROTOCOL_VERSION}",
                self.config.name, report.protocol_version
            )));
        }
        *self.negotiation.lock().await = Some(report);
        Ok(())
    }

    async fn capabilities(&self) -> ProviderResult<AgentCapabilities> {
        let guard = self.negotiation.lock().await;
        Ok(guard.as_ref().map(|r| r.capabilities).unwrap_or_default())
    }

    async fn create_session(&self, config: SessionConfig) -> ProviderResult<AgentSession> {
        let cwd = self.cwd(config.working_dir)?;
        self.open_session(
            "session/new",
            json!({ "cwd": cwd, "mcpServers": self.mcp_servers().await }),
            None,
            config.ultron_session_id,
        )
        .await
    }

    async fn send_message(&self, session_id: &str, message: AgentMessage) -> ProviderResult<()> {
        self.ensure_alive().await?;
        let guard = self.transport.lock().await;
        let transport = guard
            .as_ref()
            .ok_or_else(|| ProviderError::Unavailable("transporte ACP ausente".to_owned()))?;
        let tx = transport
            .shared
            .sessions
            .lock()
            .await
            .get(session_id)
            .cloned()
            .ok_or_else(|| ProviderError::SessionNotFound(session_id.to_owned()))?;
        let cancelling = Arc::clone(&transport.shared.cancelling);
        cancelling.lock().await.remove(session_id);
        let owned_session = session_id.to_owned();
        let rx = transport
            .request(
                "session/prompt",
                json!({
                    "sessionId": session_id,
                    "prompt": self.prompt_blocks(session_id, &message.text),
                }),
            )
            .await?;
        // A resposta só vem no fim do turno: espera em segundo plano e
        // transforma o `stopReason` no evento final, depois do último update.
        tokio::spawn(async move {
            let end = stop_event(wait(rx).await);
            cancelling.lock().await.remove(&owned_session);
            let _ = tx.send(end).await;
        });
        Ok(())
    }

    async fn cancel(&self, session_id: &str) -> ProviderResult<()> {
        let guard = self.transport.lock().await;
        let Some(transport) = guard.as_ref() else {
            return Ok(());
        };
        // Pedidos de permissão abertos (e os que chegarem até o fim do turno)
        // são respondidos como cancelados.
        transport
            .shared
            .cancelling
            .lock()
            .await
            .insert(session_id.to_owned());
        let open = transport
            .shared
            .permissions
            .lock()
            .await
            .remove(session_id)
            .unwrap_or_default();
        for (id, task) in open {
            task.abort();
            let _ = transport
                .shared
                .write(&json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "cancelled" } } }))
                .await;
        }
        // Notificação: o agente encerra o turno com `stopReason: cancelled`.
        transport
            .notify("session/cancel", json!({ "sessionId": session_id }))
            .await
    }

    async fn resume(&self, session_id: &str) -> ProviderResult<AgentSession> {
        let caps = self.capabilities().await?;
        if !caps.session_resume {
            return Err(ProviderError::Unsupported("session_resume"));
        }
        let owner = self
            .owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(session_id)
            .copied()
            .unwrap_or_else(Uuid::nil);
        let cwd = self.cwd(None)?;
        self.open_session(
            "session/load",
            json!({ "sessionId": session_id, "cwd": cwd, "mcpServers": self.mcp_servers().await }),
            Some(session_id.to_owned()),
            owner,
        )
        .await
        .map_err(|err| match err {
            ProviderError::Protocol(msg) => ProviderError::SessionNotFound(msg),
            other => other,
        })
    }

    async fn shutdown(&self) -> ProviderResult<()> {
        let mut guard = self.transport.lock().await;
        if let Some(mut transport) = guard.take() {
            transport.shared.sessions.lock().await.clear();
            transport.reader_task.abort();
            let _ = transport.child.kill().await;
            let _ = transport.child.wait().await;
        }
        Ok(())
    }

    fn bind_ultron_session(&self, provider_session_id: &str, ultron_session_id: Uuid) {
        if ultron_session_id.is_nil() {
            return;
        }
        self.owners
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(provider_session_id.to_owned(), ultron_session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_e_ferramentas_viram_eventos() {
        let chunk = json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "oi" } });
        assert_eq!(
            parse_update(&chunk),
            Some(AgentEvent::TextDelta { text: "oi".into() })
        );
        let thought = json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "hmm" } });
        assert_eq!(parse_update(&thought), None);
        let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Ler main.rs", "kind": "read", "rawInput": { "path": "main.rs" } });
        assert_eq!(
            parse_update(&call),
            Some(AgentEvent::ToolStarted {
                call_id: "t1".into(),
                name: "Ler main.rs".into(),
                input: json!({ "path": "main.rs" }),
            })
        );
        let running = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "in_progress" });
        assert_eq!(parse_update(&running), None);
        let failed = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "failed", "rawOutput": "erro" });
        assert_eq!(
            parse_update(&failed),
            Some(AgentEvent::ToolCompleted {
                call_id: "t1".into(),
                output: json!("erro"),
                is_error: true,
            })
        );
    }

    #[test]
    fn stop_reason_vira_fim_de_turno() {
        assert_eq!(
            stop_event(Ok(json!({ "stopReason": "end_turn" }))),
            AgentEvent::TurnCompleted
        );
        assert_eq!(
            stop_event(Ok(json!({ "stopReason": "max_tokens" }))),
            AgentEvent::TurnCompleted
        );
        assert_eq!(
            stop_event(Ok(json!({ "stopReason": "cancelled" }))),
            AgentEvent::Cancelled
        );
        assert!(matches!(
            stop_event(Ok(json!({ "stopReason": "refusal" }))),
            AgentEvent::Failed { .. }
        ));
        assert!(matches!(
            stop_event(Err(ProviderError::Protocol("x".into()))),
            AgentEvent::Failed { .. }
        ));
    }

    #[test]
    fn capacidades_do_acp_v1() {
        let report = negotiate_capabilities(
            &json!({
                "protocolVersion": 1,
                "agentCapabilities": {
                    "loadSession": true,
                    "promptCapabilities": { "image": true },
                    "mcpCapabilities": { "http": true },
                },
                "authMethods": [{ "id": "google", "name": "Google" }],
            }),
            true,
        );
        assert!(report.mcp_http);
        assert!(report.capabilities.mcp_support);
        assert_eq!(report.protocol_version, 1);
        assert!(report.capabilities.session_resume);
        assert!(report.capabilities.image_input);
        assert_eq!(report.auth_methods, ["google"]);

        let bare = negotiate_capabilities(&json!({ "protocolVersion": 1 }), false);
        assert!(!bare.mcp_http);
        assert!(!bare.capabilities.session_resume);
        assert!(bare.degradations.iter().any(|d| d.contains("loadSession")));
    }

    #[test]
    fn mcp_do_ultron_vai_por_http_ou_por_stdio() {
        let server = AcpMcpServer {
            name: "ultron".into(),
            url: "http://127.0.0.1:9/mcp".into(),
            headers: vec![("Authorization".into(), "Bearer t".into())],
            stdio: Some(AcpStdioServer {
                command: PathBuf::from("/bin/ultron-hook"),
                args: vec!["mcp-proxy".into()],
                env: vec![("ULTRON_MCP_TOKEN".into(), "t".into())],
            }),
        };
        let http = mcp_servers_json(std::slice::from_ref(&server), true);
        assert_eq!(http[0]["type"], "http");
        assert_eq!(http[0]["headers"][0]["value"], "Bearer t");
        let stdio = mcp_servers_json(std::slice::from_ref(&server), false);
        assert_eq!(stdio[0]["command"], "/bin/ultron-hook");
        assert_eq!(stdio[0]["env"][0]["name"], "ULTRON_MCP_TOKEN");
        assert!(stdio[0].get("type").is_none());

        let http_only = AcpMcpServer {
            stdio: None,
            ..server
        };
        assert_eq!(mcp_servers_json(&[http_only], false), json!([]));
    }
}
