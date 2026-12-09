//! Contratos de provedores (Plano Diretor, seção 4).
//!
//! O contrato de agente é independente do protocolo (CLI, ACP, SDK). Os
//! eventos chegam por um canal assíncrono, não como retorno de texto.

mod acp;
mod agent;
mod claude_code;
mod http;
mod launch;
mod llm;
mod sse;

pub use acp::{
    ACP_PROTOCOL_VERSION, ANTIGRAVITY_ACP_ID, AcpConfig, AcpMcpServer, AcpPermissionDecision,
    AcpPermissionHandler, AcpPermissionRequest, AcpProvider, AcpStdioServer, KIRO_ACP_ID,
    NegotiationReport, mcp_servers_json,
};
pub use agent::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentEventStream, AgentMessage, AgentProvider,
    AgentSession, ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};
pub use claude_code::{CLAUDE_CODE_ID, ClaudeCodeConfig, ClaudeCodeProvider};
pub use http::{HttpApi, HttpLlmConfig, HttpLlmProvider, anthropic_body, openai_body};
pub use launch::{command_for, launch_target};
pub use llm::{
    LlmError, LlmEvent, LlmEventSender, LlmEventStream, LlmImage, LlmMessage, LlmProvider,
    LlmRequest, LlmResult, LlmRole, ModelCapabilities, StopReason, ToolDefinition, ToolUseCall,
    llm_event_channel,
};
pub use sse::{SseDecoder, SseFixtureProvider, SseFormat, decode_anthropic_sse, decode_openai_sse};
