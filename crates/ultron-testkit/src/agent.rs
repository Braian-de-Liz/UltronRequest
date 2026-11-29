//! `ScriptedAgent`: agente falso que reproduz turnos programados.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use ultron_providers::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentMessage, AgentProvider, AgentSession,
    ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};

/// Um turno do roteiro, consumido a cada `send_message`.
#[derive(Debug, Clone)]
pub enum ScriptedTurn {
    /// Emite os eventos e mantém a sessão viva.
    Reply(Vec<AgentEvent>),
    /// Emite os eventos e fecha o canal, como um processo que morreu.
    DieAfter(Vec<AgentEvent>),
}

impl ScriptedTurn {
    /// Atalho: deltas de texto seguidos de `TurnCompleted`.
    pub fn text(parts: &[&str]) -> Self {
        let mut events: Vec<_> = parts
            .iter()
            .map(|p| AgentEvent::TextDelta {
                text: (*p).to_owned(),
            })
            .collect();
        events.push(AgentEvent::TurnCompleted);
        ScriptedTurn::Reply(events)
    }
}

#[derive(Debug, Default)]
struct Inner {
    turns: VecDeque<ScriptedTurn>,
    senders: HashMap<String, AgentEventSender>,
    received: Vec<(String, AgentMessage)>,
    created: Vec<SessionConfig>,
    resumed: Vec<String>,
    cancelled: Vec<String>,
    next_session: u64,
}

#[derive(Debug)]
pub struct ScriptedAgent {
    id: String,
    capabilities: AgentCapabilities,
    fail_initialize: bool,
    inner: Mutex<Inner>,
}

impl ScriptedAgent {
    /// Agente gerenciado com streaming e eventos estruturados, sem retomada.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            capabilities: AgentCapabilities {
                streaming: true,
                structured_events: true,
                tool_observation: true,
                ..AgentCapabilities::default()
            },
            fail_initialize: false,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn with_capabilities(mut self, capabilities: AgentCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn with_session_resume(mut self) -> Self {
        self.capabilities.session_resume = true;
        self
    }

    pub fn failing_initialize(mut self) -> Self {
        self.fail_initialize = true;
        self
    }

    pub fn push_turn(&self, turn: ScriptedTurn) {
        self.lock().turns.push_back(turn);
    }

    /// Mensagens recebidas, com o id da sessão do provedor.
    pub fn received(&self) -> Vec<(String, AgentMessage)> {
        self.lock().received.clone()
    }

    pub fn created_sessions(&self) -> Vec<SessionConfig> {
        self.lock().created.clone()
    }

    pub fn resumed(&self) -> Vec<String> {
        self.lock().resumed.clone()
    }

    pub fn cancelled(&self) -> Vec<String> {
        self.lock().cancelled.clone()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn open(&self, session_id: String) -> AgentSession {
        let (tx, events) = event_channel(256);
        self.lock().senders.insert(session_id.clone(), tx);
        AgentSession { session_id, events }
    }
}

#[async_trait]
impl AgentProvider for ScriptedAgent {
    fn id(&self) -> &str {
        &self.id
    }

    fn mode(&self) -> ProviderMode {
        ProviderMode::Managed
    }

    async fn initialize(&self) -> ProviderResult<()> {
        if self.fail_initialize {
            return Err(ProviderError::Unavailable(format!(
                "{} não inicializou (roteiro)",
                self.id
            )));
        }
        Ok(())
    }

    async fn capabilities(&self) -> ProviderResult<AgentCapabilities> {
        Ok(self.capabilities)
    }

    async fn create_session(&self, config: SessionConfig) -> ProviderResult<AgentSession> {
        let session_id = {
            let mut inner = self.lock();
            inner.next_session += 1;
            inner.created.push(config);
            format!("{}-{}", self.id, inner.next_session)
        };
        Ok(self.open(session_id))
    }

    async fn send_message(&self, session_id: &str, message: AgentMessage) -> ProviderResult<()> {
        let (turn, sender) = {
            let mut inner = self.lock();
            if !inner.senders.contains_key(session_id) {
                return Err(ProviderError::SessionNotFound(session_id.to_owned()));
            }
            inner.received.push((session_id.to_owned(), message));
            let turn = inner
                .turns
                .pop_front()
                .ok_or_else(|| ProviderError::Protocol("roteiro esgotado".into()))?;
            let sender = match &turn {
                ScriptedTurn::Reply(_) => inner.senders.get(session_id).cloned(),
                // O canal fecha quando o último sender for descartado.
                ScriptedTurn::DieAfter(_) => inner.senders.remove(session_id),
            };
            (turn, sender)
        };
        let Some(sender) = sender else {
            return Err(ProviderError::SessionNotFound(session_id.to_owned()));
        };
        let events = match turn {
            ScriptedTurn::Reply(events) | ScriptedTurn::DieAfter(events) => events,
        };
        tokio::spawn(async move {
            for event in events {
                if sender.send(event).await.is_err() {
                    break;
                }
            }
        });
        Ok(())
    }

    async fn cancel(&self, session_id: &str) -> ProviderResult<()> {
        self.lock().cancelled.push(session_id.to_owned());
        Ok(())
    }

    async fn resume(&self, session_id: &str) -> ProviderResult<AgentSession> {
        if !self.capabilities.session_resume {
            return Err(ProviderError::Unsupported("session_resume"));
        }
        self.lock().resumed.push(session_id.to_owned());
        Ok(self.open(session_id.to_owned()))
    }

    async fn shutdown(&self) -> ProviderResult<()> {
        self.lock().senders.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn config() -> SessionConfig {
        SessionConfig {
            ultron_session_id: Uuid::from_u128(1),
            working_dir: None,
        }
    }

    fn msg(text: &str) -> AgentMessage {
        AgentMessage { text: text.into() }
    }

    #[tokio::test]
    async fn replays_turn_events_in_order() {
        let agent = ScriptedAgent::new("scripted");
        agent.push_turn(ScriptedTurn::text(&["a", "b"]));
        let mut session = agent.create_session(config()).await.unwrap();
        agent
            .send_message(&session.session_id, msg("oi"))
            .await
            .unwrap();

        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(session.events.recv().await.unwrap());
        }
        assert_eq!(
            got,
            match ScriptedTurn::text(&["a", "b"]) {
                ScriptedTurn::Reply(e) => e,
                ScriptedTurn::DieAfter(_) => unreachable!(),
            }
        );
        assert_eq!(agent.received(), vec![(session.session_id, msg("oi"))]);
    }

    #[tokio::test]
    async fn die_after_closes_the_channel() {
        let agent = ScriptedAgent::new("scripted");
        agent.push_turn(ScriptedTurn::DieAfter(vec![AgentEvent::TextDelta {
            text: "par".into(),
        }]));
        let mut session = agent.create_session(config()).await.unwrap();
        agent
            .send_message(&session.session_id, msg("x"))
            .await
            .unwrap();
        assert!(session.events.recv().await.is_some());
        assert!(session.events.recv().await.is_none());
    }

    #[tokio::test]
    async fn exhausted_script_is_a_protocol_error() {
        let agent = ScriptedAgent::new("scripted");
        let session = agent.create_session(config()).await.unwrap();
        assert!(matches!(
            agent.send_message(&session.session_id, msg("x")).await,
            Err(ProviderError::Protocol(_))
        ));
    }

    #[tokio::test]
    async fn resume_requires_capability() {
        let plain = ScriptedAgent::new("a");
        assert_eq!(
            plain.resume("a-1").await.unwrap_err(),
            ProviderError::Unsupported("session_resume")
        );
        let resumable = ScriptedAgent::new("b").with_session_resume();
        assert!(resumable.resume("b-1").await.is_ok());
        assert_eq!(resumable.resumed(), vec!["b-1".to_string()]);
    }
}
