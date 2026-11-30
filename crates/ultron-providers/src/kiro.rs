//! Adaptador Kiro via Agent Client Protocol (ACP) — Plano Diretor 4.4, FR-015, NFR-012.
//!
//! Comunica-se com `kiro-cli acp` (ou servidor ACP compatível) via JSON-RPC 2.0
//! sobre stdin/stdout (uma mensagem JSON por linha):
//! - Negocia capacidades em `initialize` e degrada de forma documentada quando
//!   uma capacidade opcional está ausente (NFR-012).
//! - Encaminha solicitações `session/request_permission` do servidor ACP para o
//!   `KiroPermissionHandler` (tipicamente ligado ao `PolicyEngine`), com falha
//!   fechada (`Deny`) se nenhum handler estiver configurado.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex, oneshot};

use crate::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentMessage, AgentProvider, AgentSession,
    ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};

pub const KIRO_ACP_ID: &str = "kiro-acp";

const ACP_PROTOCOL_VERSION: &str = "1.0";

/// Solicitação de permissão enviada pelo servidor ACP antes de executar uma ação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KiroPermissionRequest {
    pub session_id: String,
    pub call_id: String,
    pub tool: String,
    pub input: Value,
}

/// Decisão devolvida ao servidor ACP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "decision")]
pub enum KiroPermissionDecision {
    Allow,
    Deny { reason: String },
}

/// Ponte para encaminhar pedidos de permissão do Kiro ao `PolicyEngine` do Ultron.
#[async_trait]
pub trait KiroPermissionHandler: Send + Sync + std::fmt::Debug {
    async fn authorize(&self, request: KiroPermissionRequest) -> KiroPermissionDecision;
}

/// Relatório da negociação de capacidades (NFR-012).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NegotiationReport {
    pub protocol_version: String,
    pub capabilities: AgentCapabilities,
    pub degradations: Vec<String>,
}

/// Configuração do adaptador Kiro ACP.
#[derive(Debug, Clone)]
pub struct KiroAcpConfig {
    pub binary: PathBuf,
    pub args: Vec<String>,
    pub mode: ProviderMode,
    pub permission_handler: Option<Arc<dyn KiroPermissionHandler>>,
}

impl KiroAcpConfig {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            args: vec!["acp".to_owned()],
            mode: ProviderMode::Managed,
            permission_handler: None,
        }
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args = args.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_mode(mut self, mode: ProviderMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_permission_handler(mut self, handler: Arc<dyn KiroPermissionHandler>) -> Self {
        self.permission_handler = Some(handler);
        self
    }
}

type PendingMap = Arc<Mutex<HashMap<u64, oneshot::Sender<ProviderResult<Value>>>>>;

struct AcpTransport {
    child: Child,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: PendingMap,
    sessions: Arc<Mutex<HashMap<String, AgentEventSender>>>,
    next_id: AtomicU64,
    reader_task: tokio::task::JoinHandle<()>,
}

impl std::fmt::Debug for AcpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpTransport").finish_non_exhaustive()
    }
}

impl AcpTransport {
    async fn call(&self, method: &str, params: Value) -> ProviderResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(id, tx);

        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let mut line = serde_json::to_string(&payload)
            .map_err(|err| ProviderError::Protocol(err.to_string()))?;
        line.push('\n');

        {
            let mut stdin = self.stdin.lock().await;
            if let Err(err) = stdin.write_all(line.as_bytes()).await {
                self.pending.lock().await.remove(&id);
                return Err(ProviderError::Process(format!(
                    "falha ao escrever no stdin ACP: {err}"
                )));
            }
            if let Err(err) = stdin.flush().await {
                self.pending.lock().await.remove(&id);
                return Err(ProviderError::Process(format!(
                    "falha ao dar flush no stdin ACP: {err}"
                )));
            }
        }

        rx.await.map_err(|_| {
            ProviderError::Process("canal de resposta ACP encerrado inesperadamente".to_owned())
        })?
    }
}

/// Adaptador `AgentProvider` para o Kiro via ACP (JSON-RPC 2.0 sobre stdio).
#[derive(Debug)]
pub struct KiroAcpProvider {
    config: KiroAcpConfig,
    transport: Mutex<Option<AcpTransport>>,
    negotiation: Mutex<Option<NegotiationReport>>,
}

impl KiroAcpProvider {
    pub fn new(config: KiroAcpConfig) -> Self {
        Self {
            config,
            transport: Mutex::new(None),
            negotiation: Mutex::new(None),
        }
    }

    /// Retorna o relatório de negociação de capacidades após `initialize`.
    pub async fn negotiation_report(&self) -> Option<NegotiationReport> {
        self.negotiation.lock().await.clone()
    }

    async fn ensure_transport(&self) -> ProviderResult<()> {
        let guard = self.transport.lock().await;
        if guard.is_none() {
            return Err(ProviderError::Unavailable(
                "provedor Kiro ACP não inicializado; chame initialize() antes".to_owned(),
            ));
        }
        Ok(())
    }

    async fn rpc(&self, method: &str, params: Value) -> ProviderResult<Value> {
        self.ensure_transport().await?;
        let guard = self.transport.lock().await;
        let transport = guard
            .as_ref()
            .ok_or_else(|| ProviderError::Unavailable("transporte ACP indisponível".to_owned()))?;
        transport.call(method, params).await
    }
}

fn negotiate_capabilities(result: &Value) -> NegotiationReport {
    let protocol_version = result
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or(ACP_PROTOCOL_VERSION)
        .to_owned();

    let raw = result.get("capabilities").cloned().unwrap_or(Value::Null);
    let flag = |name: &str, default_val: bool| -> bool {
        raw.get(name)
            .and_then(Value::as_bool)
            .unwrap_or(default_val)
    };

    let caps = AgentCapabilities {
        streaming: flag("streaming", false),
        session_resume: flag("session_resume", false),
        interactive_input: flag("interactive_input", false),
        permission_requests: flag("permission_requests", false),
        structured_events: flag("structured_events", true),
        image_input: flag("image_input", false),
        tool_observation: flag("tool_observation", false),
        hooks: flag("hooks", false),
        mcp_support: flag("mcp_support", false),
    };

    let mut degradations = Vec::new();
    if !caps.streaming {
        degradations
            .push("streaming indisponível: respostas chegam apenas ao fim do turno".to_owned());
    }
    if !caps.session_resume {
        degradations.push("session_resume indisponível: retomada de sessão desativada".to_owned());
    }
    if !caps.permission_requests {
        degradations.push(
            "permission_requests indisponível: servidor ACP não negocia permissões interativas"
                .to_owned(),
        );
    }
    if !caps.mcp_support {
        degradations
            .push("mcp_support indisponível: ferramentas MCP do Ultron não injetadas".to_owned());
    }
    if !caps.tool_observation {
        degradations.push(
            "tool_observation indisponível: eventos detalhados de tools desativados".to_owned(),
        );
    }

    NegotiationReport {
        protocol_version,
        capabilities: caps,
        degradations,
    }
}

async fn handle_server_message(
    msg: Value,
    stdin: &Arc<Mutex<ChildStdin>>,
    pending: &PendingMap,
    sessions: &Arc<Mutex<HashMap<String, AgentEventSender>>>,
    permission_handler: &Option<Arc<dyn KiroPermissionHandler>>,
) {
    // 1. Resposta a uma chamada nossa (possui `id` e não possui `method`).
    if msg.get("method").is_none()
        && let Some(id) = msg.get("id").and_then(Value::as_u64)
    {
        if let Some(tx) = pending.lock().await.remove(&id) {
            let outcome = if let Some(err) = msg.get("error") {
                let message = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("erro JSON-RPC")
                    .to_owned();
                let code = err.get("code").and_then(Value::as_i64).unwrap_or(-32000);
                if code == -32004 {
                    Err(ProviderError::SessionNotFound(message))
                } else {
                    Err(ProviderError::Protocol(message))
                }
            } else {
                Ok(msg.get("result").cloned().unwrap_or(Value::Null))
            };
            let _ = tx.send(outcome);
        }
        return;
    }

    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        return;
    };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);

    // 2. Pedido bidirecional do servidor ACP (`session/request_permission`).
    if method == "session/request_permission"
        && let Some(req_id) = msg.get("id").cloned()
    {
        let decision = match serde_json::from_value::<KiroPermissionRequest>(params) {
            Ok(req) => match permission_handler {
                Some(handler) => handler.authorize(req).await,
                None => KiroPermissionDecision::Deny {
                    reason: "nenhum PolicyEngine/handler de permissão configurado (fail-closed)"
                        .to_owned(),
                },
            },
            Err(err) => KiroPermissionDecision::Deny {
                reason: format!("payload de permissão ACP inválido: {err}"),
            },
        };

        let response = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": decision,
        });
        if let Ok(mut line) = serde_json::to_string(&response) {
            line.push('\n');
            let mut writer = stdin.lock().await;
            let _ = writer.write_all(line.as_bytes()).await;
            let _ = writer.flush().await;
        }
        return;
    }

    // 3. Notificação `session/update` -> normaliza para `AgentEvent`.
    if method == "session/update" {
        let Some(session_id) = params.get("sessionId").and_then(Value::as_str) else {
            return;
        };
        let Some(update) = params.get("update") else {
            return;
        };
        let Some(event) = parse_session_update(update) else {
            return;
        };

        let tx_opt = sessions.lock().await.get(session_id).cloned();
        if let Some(tx) = tx_opt {
            let _ = tx.send(event).await;
        }
    }
}

fn parse_session_update(update: &Value) -> Option<AgentEvent> {
    let kind = update.get("type").and_then(Value::as_str)?;
    match kind {
        "agent_message_chunk" => Some(AgentEvent::TextDelta {
            text: update
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        "tool_call" => Some(AgentEvent::ToolStarted {
            call_id: update
                .get("callId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            name: update
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            input: update.get("input").cloned().unwrap_or(Value::Null),
        }),
        "tool_call_update" => Some(AgentEvent::ToolCompleted {
            call_id: update
                .get("callId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            output: update.get("output").cloned().unwrap_or(Value::Null),
            is_error: update
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }),
        "turn_completed" => Some(AgentEvent::TurnCompleted),
        "cancelled" => Some(AgentEvent::Cancelled),
        "failed" => Some(AgentEvent::Failed {
            message: update
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("falha reportada pelo agente ACP")
                .to_owned(),
        }),
        _ => None,
    }
}

#[async_trait]
impl AgentProvider for KiroAcpProvider {
    fn id(&self) -> &str {
        KIRO_ACP_ID
    }

    fn mode(&self) -> ProviderMode {
        self.config.mode
    }

    async fn initialize(&self) -> ProviderResult<()> {
        {
            let mut guard = self.transport.lock().await;
            if guard.is_none() {
                let mut cmd = Command::new(&self.config.binary);
                cmd.args(&self.config.args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());

                let mut child = cmd.spawn().map_err(|err| {
                    ProviderError::Unavailable(format!(
                        "não foi possível iniciar '{}': {err}",
                        self.config.binary.display()
                    ))
                })?;

                let stdin = child.stdin.take().ok_or_else(|| {
                    ProviderError::Process("stdin indisponível no processo ACP".to_owned())
                })?;
                let stdout = child.stdout.take().ok_or_else(|| {
                    ProviderError::Process("stdout indisponível no processo ACP".to_owned())
                })?;

                let stdin = Arc::new(Mutex::new(stdin));
                let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
                let sessions: Arc<Mutex<HashMap<String, AgentEventSender>>> =
                    Arc::new(Mutex::new(HashMap::new()));

                let reader_stdin = Arc::clone(&stdin);
                let reader_pending = Arc::clone(&pending);
                let reader_sessions = Arc::clone(&sessions);
                let perm_handler = self.config.permission_handler.clone();

                let reader_task = tokio::spawn(async move {
                    let mut lines = BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(msg) = serde_json::from_str::<Value>(trimmed) {
                            handle_server_message(
                                msg,
                                &reader_stdin,
                                &reader_pending,
                                &reader_sessions,
                                &perm_handler,
                            )
                            .await;
                        }
                    }
                    // Processo encerrou: desbloqueia chamadas pendentes.
                    let mut map = reader_pending.lock().await;
                    for (_, tx) in map.drain() {
                        let _ = tx.send(Err(ProviderError::Process(
                            "servidor ACP encerrou a conexão".to_owned(),
                        )));
                    }
                });

                *guard = Some(AcpTransport {
                    child,
                    stdin,
                    pending,
                    sessions,
                    next_id: AtomicU64::new(1),
                    reader_task,
                });
            }
        }

        let result = self
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": ACP_PROTOCOL_VERSION,
                    "clientInfo": { "name": "ultron", "version": env!("CARGO_PKG_VERSION") },
                }),
            )
            .await?;

        let report = negotiate_capabilities(&result);
        *self.negotiation.lock().await = Some(report);
        Ok(())
    }

    async fn capabilities(&self) -> ProviderResult<AgentCapabilities> {
        let guard = self.negotiation.lock().await;
        Ok(guard.as_ref().map(|r| r.capabilities).unwrap_or_default())
    }

    async fn create_session(&self, config: SessionConfig) -> ProviderResult<AgentSession> {
        let result = self
            .rpc(
                "session/new",
                json!({
                    "ultronSessionId": config.ultron_session_id,
                    "workingDir": config.working_dir,
                }),
            )
            .await?;

        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| ProviderError::Protocol("session/new sem sessionId".to_owned()))?
            .to_owned();

        let (tx, rx) = event_channel(64);
        if let Some(transport) = self.transport.lock().await.as_ref() {
            transport
                .sessions
                .lock()
                .await
                .insert(session_id.clone(), tx);
        }

        Ok(AgentSession {
            session_id,
            events: rx,
        })
    }

    async fn send_message(&self, session_id: &str, message: AgentMessage) -> ProviderResult<()> {
        let _ = self
            .rpc(
                "session/prompt",
                json!({
                    "sessionId": session_id,
                    "text": message.text,
                }),
            )
            .await?;
        Ok(())
    }

    async fn cancel(&self, session_id: &str) -> ProviderResult<()> {
        let _ = self
            .rpc(
                "session/cancel",
                json!({
                    "sessionId": session_id,
                }),
            )
            .await?;
        Ok(())
    }

    async fn resume(&self, session_id: &str) -> ProviderResult<AgentSession> {
        let caps = self.capabilities().await?;
        if !caps.session_resume {
            return Err(ProviderError::Unsupported("session_resume"));
        }

        let _ = self
            .rpc(
                "session/resume",
                json!({
                    "sessionId": session_id,
                }),
            )
            .await?;

        let (tx, rx) = event_channel(64);
        if let Some(transport) = self.transport.lock().await.as_ref() {
            transport
                .sessions
                .lock()
                .await
                .insert(session_id.to_owned(), tx);
        }

        Ok(AgentSession {
            session_id: session_id.to_owned(),
            events: rx,
        })
    }

    async fn shutdown(&self) -> ProviderResult<()> {
        let mut guard = self.transport.lock().await;
        if let Some(mut transport) = guard.take() {
            transport.sessions.lock().await.clear();
            transport.reader_task.abort();
            let _ = transport.child.kill().await;
            let _ = transport.child.wait().await;
        }
        Ok(())
    }
}
