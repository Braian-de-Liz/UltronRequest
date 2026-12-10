//! Servidor MCP local do Ultron (Plano Diretor, 5.3).
//!
//! Expõe as ferramentas do Ultron a agentes externos (Claude Code, Kiro) por
//! JSON-RPC 2.0 sobre stdio, com escopo por projeto e permissões explícitas
//! por ferramenta. Sem regra aplicável, a ferramenta não aparece em
//! `tools/list` e a chamada é negada.
//!
//! O transporte é stdio porque o processo é iniciado pelo próprio agente: o
//! limite de processo é a autenticação local. Transporte em loopback com token
//! e conformidade completa com a especificação ficam para a Fase 5 (TDD.md).

mod client;
mod loopback;
mod scope;
mod server;
mod tools;

pub use client::{ExternalToolSpec, McpClient, McpClientError, parse_response, parse_tool_list};
pub use loopback::{LoopbackError, LoopbackMcpServer};
pub use scope::ProjectScope;
pub use server::{BUILTIN_TOOLS, McpServer, PROTOCOL_VERSION, SUPPORTED_PROTOCOL_VERSIONS};
pub use tools::{
    AGENT_SESSION_STATUS, AgentSessionStatusTool, PROJECT_CONTEXT, ProjectContextTool, Tool,
    ToolError, ToolOutput, ToolSpec,
};
