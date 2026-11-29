use chrono::{DateTime, Utc};
use ultron_events::Event;
use uuid::Uuid;

/// Linha da tabela `sessions`. O estado é texto aqui; quem dá significado a
/// ele é o Session Manager no `ultron-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    pub id: Uuid,
    pub title: String,
    pub state: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Evento persistido, com a sequência atribuída pelo banco.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub sequence: u64,
    pub event: Event,
}

/// Linha da tabela `messages`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRecord {
    pub id: Uuid,
    pub session_id: Uuid,
    pub role: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

/// Linha da tabela `agent_sessions`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionRecord {
    pub session_id: Uuid,
    pub provider_id: String,
    pub provider_session_id: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
