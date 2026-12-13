//! Conversa com agentes (Agent Provider Mode, Plano Diretor 8.1).
//!
//! O Core não faz nenhuma chamada a LLM neste modo: repassa a mensagem ao
//! agente, normaliza e persiste os eventos que voltam. Todos os eventos de
//! um turno usam a sessão do Ultron como `correlation_id` e a mensagem do
//! usuário como `causation_id`.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use ultron_events::{Event, EventBus, EventSource, types};
use ultron_providers::{
    AgentCapabilities, AgentEvent, AgentEventStream, AgentMessage, AgentProvider, LlmProvider,
    ProviderError, SessionConfig,
};
use ultron_storage::{AgentSessionRecord, MessageRecord, Store};
use uuid::Uuid;

use crate::{CoreError, Ports, SessionManager, SessionState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Role::User, Role::Assistant]
            .into_iter()
            .find(|r| r.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: Uuid,
    pub session_id: Uuid,
    pub role: Role,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

/// Resultado de um turno concluído.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOutcome {
    pub reply: String,
    pub user_message_id: Uuid,
    pub assistant_message_id: Uuid,
}

#[derive(Debug, Clone)]
struct RegisteredAgent {
    provider: Arc<dyn AgentProvider>,
    capabilities: AgentCapabilities,
}

/// Sessão do agente aberta nesta execução do Core.
#[derive(Debug)]
struct LiveSession {
    provider_session_id: String,
    events: AgentEventStream,
}

/// Um slot por par (sessão do Ultron, provedor). O lock do slot serializa
/// os turnos dessa conversa sem bloquear as outras.
type Slot = Arc<Mutex<Option<LiveSession>>>;

#[derive(Debug)]
struct Inner {
    store: Store,
    bus: EventBus,
    ports: Ports,
    sessions: SessionManager,
    turn_timeout: Duration,
    agents: RwLock<HashMap<String, RegisteredAgent>>,
    llms: RwLock<HashMap<String, Arc<dyn LlmProvider>>>,
    slots: std::sync::Mutex<HashMap<(Uuid, String), Slot>>,
    /// Turno em andamento por (sessão, provedor). Permite cancelar sem pegar
    /// o lock do slot, que fica preso durante todo o turno.
    active: std::sync::Mutex<HashMap<(Uuid, String), String>>,
}

/// Remove o turno ativo ao sair de `send`, inclusive em erro ou cancelamento.
struct ActiveTurn<'a> {
    active: &'a std::sync::Mutex<HashMap<(Uuid, String), String>>,
    key: (Uuid, String),
}

impl<'a> ActiveTurn<'a> {
    fn new(
        active: &'a std::sync::Mutex<HashMap<(Uuid, String), String>>,
        session_id: Uuid,
        provider_id: &str,
        provider_session_id: String,
    ) -> Self {
        let key = (session_id, provider_id.to_owned());
        active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.clone(), provider_session_id);
        Self { active, key }
    }
}

impl Drop for ActiveTurn<'_> {
    fn drop(&mut self) {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
}

#[derive(Debug, Clone)]
pub struct ChatService {
    inner: Arc<Inner>,
}

/// Contexto de um turno em andamento.
struct Turn<'a> {
    session_id: Uuid,
    provider_id: &'a str,
    cause: Uuid,
}

impl ChatService {
    pub(crate) fn new(
        store: Store,
        bus: EventBus,
        ports: Ports,
        sessions: SessionManager,
        turn_timeout: Duration,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                store,
                bus,
                ports,
                sessions,
                turn_timeout,
                agents: RwLock::new(HashMap::new()),
                llms: RwLock::new(HashMap::new()),
                slots: std::sync::Mutex::new(HashMap::new()),
                active: std::sync::Mutex::new(HashMap::new()),
            }),
        }
    }

    /// Inicializa e registra o provedor. Um provedor que falha não afeta o Core.
    pub async fn register_agent(
        &self,
        provider: Arc<dyn AgentProvider>,
    ) -> Result<AgentCapabilities, CoreError> {
        let id = provider.id().to_owned();
        let wrap = |source| CoreError::Provider {
            provider: id.clone(),
            source,
        };
        provider.initialize().await.map_err(wrap)?;
        let capabilities = provider.capabilities().await.map_err(wrap)?;
        self.inner
            .agents
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id.clone(),
                RegisteredAgent {
                    provider,
                    capabilities,
                },
            );
        tracing::info!(provider_id = %id, ?capabilities, "agente registrado");
        Ok(capabilities)
    }

    /// Registra um `LlmProvider` (usado apenas no Native Engine; nunca invocado
    /// em turnos de `AgentProvider`).
    pub fn register_llm(&self, provider: Arc<dyn LlmProvider>) {
        let id = provider.id().to_owned();
        self.inner
            .llms
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, provider);
    }

    /// Envia a mensagem do usuário ao agente e aguarda o fim do turno.
    pub async fn send(
        &self,
        session_id: Uuid,
        provider_id: &str,
        text: &str,
    ) -> Result<TurnOutcome, CoreError> {
        let agent = self.agent(provider_id)?;
        let slot = self.slot(session_id, provider_id);
        let mut live = slot.lock().await;

        let session = self
            .inner
            .sessions
            .get(session_id)
            .await?
            .ok_or(CoreError::SessionNotFound(session_id))?;
        match session.state {
            SessionState::Completed | SessionState::Failed => {
                return Err(CoreError::SessionClosed(session_id));
            }
            SessionState::Created => {
                self.inner.sessions.start(session_id).await?;
            }
            SessionState::Interrupted => {
                self.inner.sessions.resume(session_id).await?;
            }
            SessionState::Active => {}
        }

        let user_message_id = self.inner.ports.ids.new_id();
        let user_event = self.build(
            types::MESSAGE_CREATED,
            session_id,
            None,
            json!({ "message_id": user_message_id.to_string(), "role": Role::User.as_str() }),
        );
        self.inner
            .store
            .append_message(
                self.message(user_message_id, session_id, Role::User, text),
                vec![user_event.clone()],
            )
            .await?;
        self.inner.bus.publish(user_event.clone());

        let turn = Turn {
            session_id,
            provider_id,
            cause: user_event.event_id,
        };

        let open = match live.take() {
            Some(open) => open,
            None => {
                let opened = self.open_agent_session(&turn, &agent).await?;
                agent
                    .provider
                    .bind_ultron_session(&opened.provider_session_id, session_id);
                opened
            }
        };
        let open = live.insert(open);
        let _active = ActiveTurn::new(
            &self.inner.active,
            session_id,
            provider_id,
            open.provider_session_id.clone(),
        );

        let message = AgentMessage {
            text: text.to_owned(),
        };
        if let Err(source) = agent
            .provider
            .send_message(&open.provider_session_id, message)
            .await
        {
            // A sessão do provedor pode estar perdida: reabre no próximo turno.
            *live = None;
            self.persist_partial(
                &turn,
                "",
                &format!("o provedor recusou a mensagem ({source})"),
            )
            .await?;
            return Err(CoreError::Provider {
                provider: provider_id.to_owned(),
                source,
            });
        }

        let provider_session_id = open.provider_session_id.clone();
        let deadline = tokio::time::Instant::now() + self.inner.turn_timeout;
        let mut reply = String::new();
        loop {
            let base = json!({ "provider_id": provider_id });
            let next = match tokio::time::timeout_at(deadline, open.events.recv()).await {
                Ok(next) => next,
                Err(_) => {
                    // Provedor travado: cancela, registra o que veio e libera a sessão.
                    let _ = agent.provider.cancel(&provider_session_id).await;
                    *live = None;
                    let after_secs = self.inner.turn_timeout.as_secs();
                    self.persist_partial(&turn, &reply, "o turno passou do tempo limite")
                        .await?;
                    self.emit(
                        &turn,
                        types::AGENT_TURN_FAILED,
                        with(
                            base,
                            json!({ "message": "timeout", "after_secs": after_secs }),
                        ),
                    )
                    .await?;
                    self.inner
                        .sessions
                        .interrupt(session_id, "turn_timeout")
                        .await?;
                    return Err(CoreError::TurnTimedOut {
                        session_id,
                        after_secs,
                    });
                }
            };
            match next {
                Some(AgentEvent::TextDelta { text }) => {
                    reply.push_str(&text);
                    self.emit(
                        &turn,
                        types::AGENT_TEXT_DELTA,
                        with(base, json!({ "text": text })),
                    )
                    .await?;
                }
                Some(AgentEvent::ToolStarted {
                    call_id,
                    name,
                    input,
                }) => {
                    let fields = json!({ "call_id": call_id, "name": name, "input": input });
                    self.emit(&turn, types::AGENT_TOOL_STARTED, with(base, fields))
                        .await?;
                }
                Some(AgentEvent::ToolCompleted {
                    call_id,
                    output,
                    is_error,
                }) => {
                    let fields =
                        json!({ "call_id": call_id, "output": output, "is_error": is_error });
                    self.emit(&turn, types::AGENT_TOOL_COMPLETED, with(base, fields))
                        .await?;
                }
                Some(AgentEvent::TurnCompleted) => {
                    let assistant_message_id = self.finish_turn(&turn, &reply, base).await?;
                    return Ok(TurnOutcome {
                        reply,
                        user_message_id,
                        assistant_message_id,
                    });
                }
                Some(AgentEvent::Cancelled) => {
                    *live = None;
                    self.persist_partial(&turn, &reply, "turno cancelado")
                        .await?;
                    self.emit(&turn, types::AGENT_TURN_CANCELLED, base).await?;
                    self.inner
                        .sessions
                        .interrupt(session_id, "agent_cancelled")
                        .await?;
                    return Err(CoreError::TurnCancelled(session_id));
                }
                Some(AgentEvent::Failed { message }) => {
                    self.persist_partial(&turn, &reply, &format!("o agente falhou: {message}"))
                        .await?;
                    let fields = json!({ "message": message });
                    self.emit(&turn, types::AGENT_TURN_FAILED, with(base, fields))
                        .await?;
                    return Err(CoreError::AgentTurnFailed(message));
                }
                None => {
                    // Canal fechado sem fim de turno: o agente morreu.
                    *live = None;
                    self.persist_partial(&turn, &reply, "o agente encerrou no meio do turno")
                        .await?;
                    self.emit(&turn, types::AGENT_DIED, base).await?;
                    self.inner
                        .sessions
                        .interrupt(session_id, "agent_died")
                        .await?;
                    tracing::warn!(session_id = %session_id, provider_id, "agente encerrou no meio do turno");
                    return Err(CoreError::AgentDied {
                        session_id,
                        provider: provider_id.to_owned(),
                    });
                }
            }
        }
    }

    /// Cancela o turno em andamento da conversa. Sem turno ativo, não há o
    /// que cancelar e a chamada é bem-sucedida.
    pub async fn cancel(&self, session_id: Uuid, provider_id: &str) -> Result<(), CoreError> {
        let agent = self.agent(provider_id)?;
        let target = self
            .inner
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(session_id, provider_id.to_owned()))
            .cloned();
        let Some(provider_session_id) = target else {
            return Ok(());
        };
        match agent.provider.cancel(&provider_session_id).await {
            Ok(()) | Err(ProviderError::SessionNotFound(_)) => Ok(()),
            Err(source) => Err(CoreError::Provider {
                provider: provider_id.to_owned(),
                source,
            }),
        }
    }

    /// Cancela todos os turnos em andamento, de todas as conversas e agentes
    /// (parada de emergência). Devolve quantos pedidos de cancelamento foram
    /// enviados; uma falha num agente não impede os outros.
    pub async fn cancel_all(&self) -> usize {
        let targets: Vec<(Uuid, String)> = self
            .inner
            .active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect();
        let mut sent = 0;
        for (session_id, provider_id) in targets {
            match self.cancel(session_id, &provider_id).await {
                Ok(()) => sent += 1,
                Err(err) => {
                    tracing::warn!(%session_id, provider_id, error = %err, "parada de emergência: cancelamento falhou");
                }
            }
        }
        sent
    }

    pub async fn messages(&self, session_id: Uuid) -> Result<Vec<ChatMessage>, CoreError> {
        self.inner
            .store
            .list_messages(session_id)
            .await?
            .into_iter()
            .map(|m| {
                let role = Role::parse(&m.role).ok_or_else(|| {
                    CoreError::InvalidData(format!("mensagem {} com papel {:?}", m.id, m.role))
                })?;
                Ok(ChatMessage {
                    id: m.id,
                    session_id: m.session_id,
                    role,
                    content: m.content,
                    created_at: m.created_at,
                })
            })
            .collect()
    }

    fn agent(&self, provider_id: &str) -> Result<RegisteredAgent, CoreError> {
        self.inner
            .agents
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(provider_id)
            .cloned()
            .ok_or_else(|| CoreError::ProviderNotFound(provider_id.to_owned()))
    }

    fn slot(&self, session_id: Uuid, provider_id: &str) -> Slot {
        self.inner
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry((session_id, provider_id.to_owned()))
            .or_default()
            .clone()
    }

    /// Retoma a sessão salva quando o provedor suporta; senão cria uma nova.
    async fn open_agent_session(
        &self,
        turn: &Turn<'_>,
        agent: &RegisteredAgent,
    ) -> Result<LiveSession, CoreError> {
        let wrap = |source: ProviderError| CoreError::Provider {
            provider: turn.provider_id.to_owned(),
            source,
        };
        let saved = self
            .inner
            .store
            .get_agent_session(turn.session_id, turn.provider_id)
            .await?;

        if let Some(saved) = &saved
            && agent.capabilities.session_resume
        {
            match agent.provider.resume(&saved.provider_session_id).await {
                Ok(session) => {
                    self.record_agent_session(turn, &session.session_id, saved.created_at)
                        .await?;
                    self.emit(
                        turn,
                        types::AGENT_SESSION_RESUMED,
                        json!({
                            "provider_id": turn.provider_id,
                            "provider_session_id": session.session_id,
                        }),
                    )
                    .await?;
                    return Ok(LiveSession {
                        provider_session_id: session.session_id,
                        events: session.events,
                    });
                }
                Err(err) => {
                    tracing::warn!(provider_id = turn.provider_id, %err, "retomada falhou; criando nova sessão");
                }
            }
        }

        let session = agent
            .provider
            .create_session(SessionConfig {
                ultron_session_id: turn.session_id,
                working_dir: None,
            })
            .await
            .map_err(wrap)?;
        let created_at = saved
            .map(|s| s.created_at)
            .unwrap_or_else(|| self.inner.ports.clock.now());
        self.record_agent_session(turn, &session.session_id, created_at)
            .await?;
        self.emit(
            turn,
            types::AGENT_SESSION_CREATED,
            json!({
                "provider_id": turn.provider_id,
                "provider_session_id": session.session_id,
            }),
        )
        .await?;
        Ok(LiveSession {
            provider_session_id: session.session_id,
            events: session.events,
        })
    }

    async fn record_agent_session(
        &self,
        turn: &Turn<'_>,
        provider_session_id: &str,
        created_at: DateTime<Utc>,
    ) -> Result<(), CoreError> {
        self.inner
            .store
            .save_agent_session(AgentSessionRecord {
                session_id: turn.session_id,
                provider_id: turn.provider_id.to_owned(),
                provider_session_id: provider_session_id.to_owned(),
                created_at,
                updated_at: self.inner.ports.clock.now(),
            })
            .await?;
        Ok(())
    }

    /// Grava a resposta e o fim do turno na mesma transação.
    async fn finish_turn(
        &self,
        turn: &Turn<'_>,
        reply: &str,
        base: Value,
    ) -> Result<Uuid, CoreError> {
        let message_id = self.inner.ports.ids.new_id();
        let message_event = self.build(
            types::MESSAGE_CREATED,
            turn.session_id,
            Some(turn.cause),
            json!({ "message_id": message_id.to_string(), "role": Role::Assistant.as_str() }),
        );
        let completed = self.build(
            types::AGENT_TURN_COMPLETED,
            turn.session_id,
            Some(turn.cause),
            with(base, json!({ "message_id": message_id.to_string() })),
        );
        self.inner
            .store
            .append_message(
                self.message(message_id, turn.session_id, Role::Assistant, reply),
                vec![message_event.clone(), completed.clone()],
            )
            .await?;
        self.inner.bus.publish(message_event);
        self.inner.bus.publish(completed);
        Ok(message_id)
    }

    /// Grava como resposta o que o agente chegou a produzir, com o motivo da
    /// interrupção, para que a conversa nunca fique com uma pergunta sem
    /// resposta depois de recarregar (achado A6).
    async fn persist_partial(
        &self,
        turn: &Turn<'_>,
        partial: &str,
        reason: &str,
    ) -> Result<Uuid, CoreError> {
        let content = interrupted_reply(partial, reason);
        let message_id = self.inner.ports.ids.new_id();
        let event = self.build(
            types::MESSAGE_CREATED,
            turn.session_id,
            Some(turn.cause),
            json!({
                "message_id": message_id.to_string(),
                "role": Role::Assistant.as_str(),
                "provider_id": turn.provider_id,
                "partial": true,
            }),
        );
        self.inner
            .store
            .append_message(
                self.message(message_id, turn.session_id, Role::Assistant, &content),
                vec![event.clone()],
            )
            .await?;
        self.inner.bus.publish(event);
        Ok(message_id)
    }

    async fn emit(
        &self,
        turn: &Turn<'_>,
        event_type: &str,
        payload: Value,
    ) -> Result<(), CoreError> {
        let event = self.build(event_type, turn.session_id, Some(turn.cause), payload);
        self.inner.store.append_event(event.clone()).await?;
        self.inner.bus.publish(event);
        Ok(())
    }

    fn build(
        &self,
        event_type: &str,
        session_id: Uuid,
        cause: Option<Uuid>,
        payload: Value,
    ) -> Event {
        let mut event = Event::new(
            self.inner.ports.ids.new_id(),
            event_type,
            self.inner.ports.clock.now(),
            session_id,
            EventSource::Core,
            payload,
        );
        event.causation_id = cause;
        event
    }

    fn message(&self, id: Uuid, session_id: Uuid, role: Role, content: &str) -> MessageRecord {
        MessageRecord {
            id,
            session_id,
            role: role.as_str().to_owned(),
            content: content.to_owned(),
            created_at: self.inner.ports.clock.now(),
        }
    }
}

/// Marcador que encerra uma resposta interrompida.
pub const INTERRUPTED_MARKER: &str = "⚠ Turno interrompido:";

/// Texto gravado para um turno que não terminou normalmente.
pub fn interrupted_reply(partial: &str, reason: &str) -> String {
    let partial = partial.trim_end();
    if partial.is_empty() {
        format!("{INTERRUPTED_MARKER} {reason}.")
    } else {
        format!("{partial}\n\n{INTERRUPTED_MARKER} {reason}.")
    }
}

/// Junta os campos de `extra` no objeto `base`.
fn with(mut base: Value, extra: Value) -> Value {
    if let (Some(target), Value::Object(fields)) = (base.as_object_mut(), extra) {
        target.extend(fields);
    }
    base
}
