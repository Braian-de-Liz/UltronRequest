//! Camada de aplicação do Ultron.
//!
//! Liga o `UltronCore` ao mundo real: dados persistentes, Claude Code com a
//! política do Ultron (hook) e a memória por MCP, Kiro, motor Nativo com
//! provedor HTTP e ferramentas reais, aprovação pela interface, memória do
//! vault no contexto, operador de sistema e voz. Não depende de Tauri.

pub mod acp_policy;
pub mod agenda;
mod app;
mod approval_server;
mod approvals;
pub mod bookmarks;
pub mod cli_anything;
pub mod commands;
pub mod config;
pub mod dto;
pub mod external_mcp;
pub mod gateway;
pub mod input_policy;
pub mod memory;
pub mod piper_setup;
pub mod procedures;
mod process;
pub mod recall;
pub mod scope;
pub mod timeline;
pub mod tools;
pub mod voice;
pub mod voice_setup;

pub use app::{
    AppError, EVENT_PIPER_DONE, EVENT_PIPER_PROGRESS, EVENT_REMINDER, EVENT_TASK_DONE,
    EVENT_TASK_STARTED, EVENT_VOICE_DONE, EVENT_VOICE_PROGRESS, NATIVE_ID, PERSONA, UltronApp,
    claude_tool_rules, parse_profile, which,
};
pub use approvals::{GRANT_MINUTES, UiApprovalGate};
pub use config::AppConfig;
