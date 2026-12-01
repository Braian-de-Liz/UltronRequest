//! Portas `ToolRuntime` e `Sleeper` para o Native Engine (TDD.md, seção 3 e Fase 3).

use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use ultron_providers::{LlmImage, ToolDefinition};
use uuid::Uuid;

/// Chamada de ferramenta já autorizada pelo Policy Engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolExecution {
    pub correlation_id: Uuid,
    pub call_id: String,
    pub call_hash: String,
    pub tool: String,
    pub input: Value,
}

/// Resultado observável de uma ferramenta nativa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    /// Imagens para o modelo ver (captura de tela). Vão só para a rodada
    /// atual: não ficam no histórico salvo nem nos eventos.
    pub images: Vec<LlmImage>,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            images: Vec::new(),
        }
    }

    pub fn with_image(mut self, image: LlmImage) -> Self {
        self.images.push(image);
        self
    }

    pub fn err(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            images: Vec::new(),
        }
    }
}

/// Porta de execução de ferramentas nativas. Nunca deve ser chamada sem decisão
/// `Allow` prévia e auditada do Policy Engine.
#[async_trait]
pub trait ToolRuntime: Send + Sync + std::fmt::Debug {
    async fn run(&self, call: ToolExecution) -> ToolOutput;

    /// Ferramentas oferecidas ao modelo. Oferecer não autoriza nada.
    fn definitions(&self) -> Vec<ToolDefinition> {
        Vec::new()
    }
}

/// Porta de espera para backoff de retries (permite testar `Retry-After` sem
/// `sleep` real, avançando `ManualClock`).
#[async_trait]
pub trait Sleeper: Send + Sync + std::fmt::Debug {
    async fn sleep(&self, duration: Duration);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TokioSleeper;

#[async_trait]
impl Sleeper for TokioSleeper {
    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}
