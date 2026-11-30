//! Contratos de provedores (Plano Diretor, seção 4).
//!
//! O contrato de agente é independente do protocolo (CLI, ACP, SDK). Os
//! eventos chegam por um canal assíncrono, não como retorno de texto.

mod agent;
mod claude_code;
mod http;
mod kiro;
mod llm;
mod sse;

pub use agent::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentEventStream, AgentMessage, AgentProvider,
    AgentSession, ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};
pub use claude_code::{CLAUDE_CODE_ID, ClaudeCodeConfig, ClaudeCodeProvider};
pub use http::{HttpApi, HttpLlmConfig, HttpLlmProvider, anthropic_body, openai_body};
pub use kiro::{
    KIRO_ACP_ID, KiroAcpConfig, KiroAcpProvider, KiroPermissionDecision, KiroPermissionHandler,
    KiroPermissionRequest, NegotiationReport,
};
pub use llm::{
    LlmError, LlmEvent, LlmEventSender, LlmEventStream, LlmMessage, LlmProvider, LlmRequest,
    LlmResult, LlmRole, ModelCapabilities, StopReason, ToolDefinition, ToolUseCall,
    llm_event_channel,
};
pub use sse::{SseDecoder, SseFixtureProvider, SseFormat, decode_anthropic_sse, decode_openai_sse};
