use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use ultron_events::{Event, EventBus, EventSource, types};
use ultron_storage::{SessionRecord, Store};
use uuid::Uuid;

use crate::{CoreError, Ports, Session, SessionCommand, SessionState};

/// Cria, lista, retoma e encerra sessões. Cada mudança de estado é gravada
/// junto com seu evento (mesma transação) e depois publicada no bus.
///
/// Os eventos de uma sessão usam o id da sessão como `correlation_id`.
#[derive(Debug, Clone)]
pub struct SessionManager {
    store: Store,
    bus: EventBus,
    ports: Ports,
    /// Serializa transições para que duas chamadas concorrentes não leiam o
    /// mesmo estado antigo.
    transitions: Arc<Mutex<()>>,
}

impl SessionManager {
    pub fn new(store: Store, bus: EventBus, ports: Ports) -> Self {
        Self {
            store,
            bus,
            ports,
            transitions: Arc::new(Mutex::new(())),
        }
    }

    pub async fn create(&self, title: impl Into<String>) -> Result<Session, CoreError> {
        let now = self.ports.clock.now();
        let session = Session {
            id: self.ports.ids.new_id(),
            title: title.into(),
            state: SessionState::Created,
            created_at: now,
            updated_at: now,
        };
        let event = self.event(
            types::SESSION_CREATED,
            session.id,
            now,
            json!({
                "session_id": session.id.to_string(),
                "title": session.title,
                "state": session.state.as_str(),
            }),
        );
        self.store
            .save_session(to_record(&session), Some(event.clone()))
            .await?;
        self.bus.publish(event);
        tracing::info!(session_id = %session.id, "sessão criada");
        Ok(session)
    }

    pub async fn start(&self, id: Uuid) -> Result<Session, CoreError> {
        self.apply(id, SessionCommand::Start, json!({})).await
    }

    pub async fn interrupt(&self, id: Uuid, reason: &str) -> Result<Session, CoreError> {
        self.apply(id, SessionCommand::Interrupt, json!({ "reason": reason }))
            .await
    }

    pub async fn resume(&self, id: Uuid) -> Result<Session, CoreError> {
        self.apply(id, SessionCommand::Resume, json!({})).await
    }

    pub async fn complete(&self, id: Uuid) -> Result<Session, CoreError> {
        self.apply(id, SessionCommand::Complete, json!({})).await
    }

    pub async fn fail(&self, id: Uuid, reason: &str) -> Result<Session, CoreError> {
        self.apply(id, SessionCommand::Fail, json!({ "reason": reason }))
            .await
    }

    pub async fn get(&self, id: Uuid) -> Result<Option<Session>, CoreError> {
        self.store
            .get_session(id)
            .await?
            .map(from_record)
            .transpose()
    }

    /// Sessões em ordem de criação.
    pub async fn list(&self) -> Result<Vec<Session>, CoreError> {
        self.store
            .list_sessions()
            .await?
            .into_iter()
            .map(from_record)
            .collect()
    }

    /// Marca como interrompidas as sessões que estavam ativas. Usado na
    /// inicialização: se o Core caiu, nenhuma sessão está realmente ativa.
    pub(crate) async fn interrupt_active(&self, reason: &str) -> Result<Vec<Uuid>, CoreError> {
        let mut interrupted = Vec::new();
        for session in self.list().await? {
            if session.state == SessionState::Active {
                self.interrupt(session.id, reason).await?;
                interrupted.push(session.id);
            }
        }
        Ok(interrupted)
    }

    async fn apply(
        &self,
        id: Uuid,
        command: SessionCommand,
        extra: Value,
    ) -> Result<Session, CoreError> {
        let _guard = self.transitions.lock().await;

        let current = self.get(id).await?.ok_or(CoreError::SessionNotFound(id))?;
        let next = current.state.apply(command)?;
        let now = self.ports.clock.now();
        let updated = Session {
            state: next,
            updated_at: now,
            ..current.clone()
        };

        let mut payload = json!({
            "session_id": id.to_string(),
            "state": next.as_str(),
            "from": current.state.as_str(),
        });
        if let (Some(target), Value::Object(fields)) = (payload.as_object_mut(), extra) {
            target.extend(fields);
        }

        let event = self.event(command.event_type(), id, now, payload);
        self.store
            .save_session(to_record(&updated), Some(event.clone()))
            .await?;
        self.bus.publish(event);
        tracing::info!(
            session_id = %id,
            from = current.state.as_str(),
            to = next.as_str(),
            "transição de sessão"
        );
        Ok(updated)
    }

    fn event(
        &self,
        event_type: &str,
        session_id: Uuid,
        at: DateTime<Utc>,
        payload: Value,
    ) -> Event {
        Event::new(
            self.ports.ids.new_id(),
            event_type,
            at,
            session_id,
            EventSource::SessionManager,
            payload,
        )
    }
}

fn to_record(session: &Session) -> SessionRecord {
    SessionRecord {
        id: session.id,
        title: session.title.clone(),
        state: session.state.as_str().to_owned(),
        created_at: session.created_at,
        updated_at: session.updated_at,
    }
}

fn from_record(record: SessionRecord) -> Result<Session, CoreError> {
    let state = SessionState::parse(&record.state).ok_or_else(|| {
        CoreError::InvalidData(format!(
            "sessão {} com estado desconhecido {:?}",
            record.id, record.state
        ))
    })?;
    Ok(Session {
        id: record.id,
        title: record.title,
        state,
        created_at: record.created_at,
        updated_at: record.updated_at,
    })
}
