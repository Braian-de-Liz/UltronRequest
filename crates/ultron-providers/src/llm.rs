//! Contrato `LlmProvider` para o Native Engine (Plano Diretor 4.1 e 8.1; TDD.md, Fases 2 e 3).
//!
//! No modo agente (Claude Code, Kiro), o Core nunca invoca `LlmProvider` — essa
//! separação garante a "camada fina" sobre provedores de agente.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::mpsc;

/// Capacidades declaradas por um provedor de modelo (Plano Diretor, 4.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub streaming: bool,
    pub tool_calling: bool,
    pub vision: bool,
    pub structured_output: bool,
    pub reasoning_effort: bool,
    pub context_window: Option<u64>,
}

impl Default for ModelCapabilities {
    fn default() -> Self {
        Self {
            streaming: true,
            tool_calling: true,
            vision: false,
            structured_output: false,
            reasoning_effort: false,
            context_window: None,
        }
    }
}

/// Papel de uma mensagem enviada ao modelo de linguagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Bloco de chamada de ferramenta solicitado pelo modelo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolUseCall {
    pub call_id: String,
    pub name: String,
    pub input: Value,
}

/// Imagem enviada ao modelo (captura de tela devolvida por uma ferramenta).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmImage {
    /// `image/png`, `image/jpeg`...
    pub media_type: String,
    /// Bytes da imagem em base64 padrão (com `=`).
    pub data: String,
}

impl std::fmt::Debug for LlmImage {
    // Sem despejar megabytes de base64 nos logs.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LlmImage")
            .field("media_type", &self.media_type)
            .field("base64_len", &self.data.len())
            .finish()
    }
}

/// Mensagem no histórico enviado a um `LlmProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: LlmRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub is_error: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolUseCall>,
    /// Imagens junto do resultado de uma ferramenta (só em `LlmRole::Tool`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<LlmImage>,
}

impl LlmMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::System,
            content: content.into(),
            tool_call_id: None,
            is_error: false,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::User,
            content: content.into(),
            tool_call_id: None,
            is_error: false,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolUseCall>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content: content.into(),
            tool_call_id: None,
            is_error: false,
            tool_calls,
            images: Vec::new(),
        }
    }

    pub fn tool_result(
        call_id: impl Into<String>,
        content: impl Into<String>,
        is_error: bool,
    ) -> Self {
        Self {
            role: LlmRole::Tool,
            content: content.into(),
            tool_call_id: Some(call_id.into()),
            is_error,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }
    }

    /// Resultado de ferramenta com imagens (ex.: captura de tela).
    pub fn with_images(mut self, images: Vec<LlmImage>) -> Self {
        self.images = images;
        self
    }
}

/// Ferramenta oferecida ao modelo: nome, descrição e JSON Schema da entrada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Requisição para um turno de inferência no Native Engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LlmRequest {
    pub model: String,
    pub messages: Vec<LlmMessage>,
    pub max_tokens: Option<u32>,
    /// Ferramentas que o modelo pode chamar. Oferecer não autoriza: toda
    /// chamada ainda passa pelo `PolicyEngine`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDefinition>,
}

/// Motivo de término de uma resposta em streaming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    StopSequence,
}

/// Erros tipados de um `LlmProvider` (TDD.md, Fase 3).
#[derive(Debug, Clone, PartialEq, Eq, Error, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LlmError {
    #[error("credenciais inválidas (401)")]
    Unauthorized,
    #[error("limite de taxa atingido (429)")]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("erro do servidor ({status}): {message}")]
    ServerError { status: u16, message: String },
    #[error("limite de contexto excedido")]
    ContextLengthExceeded,
    #[error("stream interrompido antes do evento de término")]
    StreamTruncated,
    #[error("JSON de ferramenta incompleto ou inválido para '{name}' ({call_id})")]
    InvalidToolJson {
        call_id: String,
        name: String,
        raw: String,
    },
    #[error("resposta vazia do modelo")]
    EmptyResponse,
    #[error("erro de protocolo: {0}")]
    Protocol(String),
}

impl LlmError {
    /// Mapeia código HTTP + cabeçalho `Retry-After` + corpo em erro tipado.
    pub fn from_http_status(status: u16, retry_after_header: Option<&str>, body: &str) -> Self {
        if status == 401 {
            return Self::Unauthorized;
        }
        if status == 429 {
            let retry_after_secs = retry_after_header
                .map(str::trim)
                .and_then(|v| v.parse::<u64>().ok());
            return Self::RateLimited { retry_after_secs };
        }
        let lower = body.to_lowercase();
        if status == 400
            && (lower.contains("context_length_exceeded")
                || lower.contains("maximum context length")
                || lower.contains("prompt is too long")
                || lower.contains("too many tokens"))
        {
            return Self::ContextLengthExceeded;
        }
        if (500..=599).contains(&status) {
            return Self::ServerError {
                status,
                message: body.trim().to_owned(),
            };
        }
        Self::Protocol(format!("HTTP {status}: {}", body.trim()))
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::ServerError { .. })
    }
}

/// Evento emitido em streaming por um `LlmProvider`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LlmEvent {
    TextDelta {
        text: String,
    },
    ThinkingDelta {
        text: String,
    },
    ToolUse {
        call_id: String,
        name: String,
        input: Value,
    },
    Done {
        stop_reason: StopReason,
    },
    Error {
        error: LlmError,
    },
}

pub type LlmEventStream = mpsc::Receiver<LlmEvent>;
pub type LlmEventSender = mpsc::Sender<LlmEvent>;
pub type LlmResult<T> = Result<T, LlmError>;

pub fn llm_event_channel(capacity: usize) -> (LlmEventSender, LlmEventStream) {
    mpsc::channel(capacity)
}

/// Porta de provedor LLM direto (Anthropic, OpenAI-compatible) usada apenas no
/// Native Engine.
#[async_trait]
pub trait LlmProvider: Send + Sync + std::fmt::Debug {
    fn id(&self) -> &str;
    fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities::default()
    }
    async fn stream(&self, request: LlmRequest) -> LlmResult<LlmEventStream>;
}
