//! Nomes canônicos dos eventos centrais (Plano Diretor, seção 12).

pub const SYSTEM_STARTED: &str = "system.started";
pub const SYSTEM_STOPPED: &str = "system.stopped";

pub const SESSION_CREATED: &str = "session.created";
pub const SESSION_STARTED: &str = "session.started";
pub const SESSION_UPDATED: &str = "session.updated";
pub const SESSION_COMPLETED: &str = "session.completed";
pub const SESSION_FAILED: &str = "session.failed";

pub const MESSAGE_CREATED: &str = "message.created";

pub const AGENT_SESSION_CREATED: &str = "agent.session_created";
pub const AGENT_SESSION_RESUMED: &str = "agent.session_resumed";
pub const AGENT_TEXT_DELTA: &str = "agent.text_delta";
pub const AGENT_TOOL_STARTED: &str = "agent.tool_started";
pub const AGENT_TOOL_COMPLETED: &str = "agent.tool_completed";
pub const AGENT_TURN_COMPLETED: &str = "agent.turn_completed";
pub const AGENT_TURN_FAILED: &str = "agent.turn_failed";
pub const AGENT_TURN_CANCELLED: &str = "agent.turn_cancelled";
pub const AGENT_DIED: &str = "agent.died";
/// Rodada de ferramentas do Native Engine (texto, chamadas e resultados),
/// usada para reconstruir o histórico enviado ao modelo.
pub const AGENT_TOOL_ROUND: &str = "agent.tool_round";
pub const AGENT_PROCESS_STARTED: &str = "agent.process_started";
pub const AGENT_PROCESS_EXITED: &str = "agent.process_exited";

pub const HOOK_PRE_TOOL_USE: &str = "hook.pre_tool_use";
pub const HOOK_POST_TOOL_USE: &str = "hook.post_tool_use";
pub const HOOK_SESSION_START: &str = "hook.session_start";
pub const HOOK_SESSION_END: &str = "hook.session_end";
pub const HOOK_NOTIFICATION: &str = "hook.notification";
pub const HOOK_STOP: &str = "hook.stop";

pub const APPROVAL_REQUESTED: &str = "approval.requested";
pub const APPROVAL_RESOLVED: &str = "approval.resolved";
/// Aprovada sozinha por uma aprovação com prazo que o usuário deu.
pub const APPROVAL_AUTO: &str = "approval.auto_approved";
