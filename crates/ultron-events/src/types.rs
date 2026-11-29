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
