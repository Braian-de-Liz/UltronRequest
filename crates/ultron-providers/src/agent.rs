use std::path::PathBuf;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use uuid::Uuid;

pub type ProviderResult<T> = Result<T, ProviderError>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("provedor indisponível: {0}")]
    Unavailable(String),
    #[error("operação não suportada pelo provedor: {0}")]
    Unsupported(&'static str),
    #[error("sessão do provedor não encontrada: {0}")]
    SessionNotFound(String),
    #[error("erro de protocolo: {0}")]
    Protocol(String),
    #[error("processo do agente falhou: {0}")]
    Process(String),
}

/// Como o Ultron se relaciona com a sessão (Plano Diretor, 4.5). Uma
/// integração só observada nunca é apresentada como controlável.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderMode {
    Managed,
    Connected,
    Observed,
}

/// Capacidades declaradas pelo agente. Todas opcionais: o Core consulta
/// antes de usar (NFR-012).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    pub streaming: bool,
    pub session_resume: bool,
    pub interactive_input: bool,
    pub permission_requests: bool,
    pub structured_events: bool,
    pub image_input: bool,
    pub tool_observation: bool,
    pub hooks: bool,
    pub mcp_support: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionConfig {
    /// Sessão do Ultron que originou a sessão do agente.
    pub ultron_session_id: Uuid,
    pub working_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMessage {
    pub text: String,
}

/// Evento normalizado emitido por um agente durante um turno.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum AgentEvent {
    TextDelta {
        text: String,
    },
    ToolStarted {
        call_id: String,
        name: String,
        input: serde_json::Value,
    },
    ToolCompleted {
        call_id: String,
        output: serde_json::Value,
        is_error: bool,
    },
    /// Fim normal do turno.
    TurnCompleted,
    /// O turno foi cancelado a pedido do Core; o processo foi encerrado.
    Cancelled,
    /// O agente reportou falha do turno.
    Failed {
        message: String,
    },
}

pub type AgentEventSender = mpsc::Sender<AgentEvent>;
pub type AgentEventStream = mpsc::Receiver<AgentEvent>;

/// Canal padrão de eventos de uma sessão de agente. O fechamento do canal
/// sem `TurnCompleted` significa que o agente morreu.
pub fn event_channel(capacity: usize) -> (AgentEventSender, AgentEventStream) {
    mpsc::channel(capacity.max(1))
}

/// Sessão aberta em um agente.
#[derive(Debug)]
pub struct AgentSession {
    /// Identificador da sessão no provedor (usado para retomar).
    pub session_id: String,
    pub events: AgentEventStream,
}

#[async_trait]
pub trait AgentProvider: Send + Sync + std::fmt::Debug {
    /// Identificador estável do provedor (ex.: `claude-code`).
    fn id(&self) -> &str;

    fn mode(&self) -> ProviderMode;

    async fn initialize(&self) -> ProviderResult<()>;

    async fn capabilities(&self) -> ProviderResult<AgentCapabilities>;

    async fn create_session(&self, config: SessionConfig) -> ProviderResult<AgentSession>;

    async fn send_message(&self, session_id: &str, message: AgentMessage) -> ProviderResult<()>;

    async fn cancel(&self, session_id: &str) -> ProviderResult<()>;

    async fn resume(&self, session_id: &str) -> ProviderResult<AgentSession>;

    async fn shutdown(&self) -> ProviderResult<()>;

    /// Informa a qual sessão do Ultron a sessão do provedor pertence (inclusive
    /// depois de retomar). Provedores que repassam a sessão a hooks usam isso.
    fn bind_ultron_session(&self, _provider_session_id: &str, _ultron_session_id: Uuid) {}
}
