//! Agent Ecosystem: observação de processos e ingestão de hooks externos em
//! eventos tipados do Ultron (Plano Diretor 5; TDD.md, Fase 5 — FR-011, FR-012, FR-023).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ultron_events::{Event, EventSource, types};
use uuid::Uuid;

use crate::{CoreError, UltronCore};

/// Observador de ciclo de vida de processos de agentes externos.
#[derive(Debug, Clone)]
pub struct ProcessObserver {
    core: UltronCore,
}

impl ProcessObserver {
    pub fn new(core: UltronCore) -> Self {
        Self { core }
    }

    pub async fn record_started(
        &self,
        session_id: Uuid,
        agent_id: &str,
        pid: u32,
        command: &str,
    ) -> Result<(), CoreError> {
        self.emit(
            session_id,
            agent_id,
            types::AGENT_PROCESS_STARTED,
            json!({
                "pid": pid,
                "command": command,
            }),
        )
        .await
    }

    pub async fn record_exited(
        &self,
        session_id: Uuid,
        agent_id: &str,
        pid: u32,
        exit_code: Option<i32>,
    ) -> Result<(), CoreError> {
        self.emit(
            session_id,
            agent_id,
            types::AGENT_PROCESS_EXITED,
            json!({
                "pid": pid,
                "exit_code": exit_code,
            }),
        )
        .await
    }

    /// Observa um processo filho real do início ao fim, emitindo
    /// `agent.process_started` e `agent.process_exited`.
    pub async fn observe_child(
        &self,
        session_id: Uuid,
        agent_id: &str,
        command: &str,
        mut child: tokio::process::Child,
    ) -> Result<Option<i32>, CoreError> {
        let pid = child.id().unwrap_or(0);
        self.record_started(session_id, agent_id, pid, command)
            .await?;
        let status = child.wait().await?;
        let exit_code = status.code();
        self.record_exited(session_id, agent_id, pid, exit_code)
            .await?;
        Ok(exit_code)
    }

    async fn emit(
        &self,
        session_id: Uuid,
        agent_id: &str,
        event_type: &str,
        payload: Value,
    ) -> Result<(), CoreError> {
        let event = Event::new(
            self.core.ports().ids.new_id(),
            event_type,
            self.core.ports().clock.now(),
            session_id,
            EventSource::Provider {
                id: agent_id.to_owned(),
            },
            payload,
        );
        self.core.store().append_event(event.clone()).await?;
        self.core.events().publish(event);
        Ok(())
    }
}

/// Evento tipado produzido a partir de um hook de agente externo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HookEvent {
    PreToolUse {
        tool_name: String,
        tool_input: Value,
    },
    PostToolUse {
        tool_name: String,
        tool_response: Value,
    },
    SessionStart {
        source: Option<String>,
    },
    SessionEnd {
        reason: Option<String>,
    },
    Notification {
        message: String,
    },
    Stop {
        stop_hook_active: bool,
    },
}

impl HookEvent {
    pub fn event_type(&self) -> &'static str {
        match self {
            Self::PreToolUse { .. } => types::HOOK_PRE_TOOL_USE,
            Self::PostToolUse { .. } => types::HOOK_POST_TOOL_USE,
            Self::SessionStart { .. } => types::HOOK_SESSION_START,
            Self::SessionEnd { .. } => types::HOOK_SESSION_END,
            Self::Notification { .. } => types::HOOK_NOTIFICATION,
            Self::Stop { .. } => types::HOOK_STOP,
        }
    }
}

/// Ingestor de payloads de hooks externos. Payloads malformados ou desconhecidos
/// são registrados em log e descartados sem derrubar o Core.
#[derive(Debug, Clone)]
pub struct HookIngestor {
    core: UltronCore,
}

impl HookIngestor {
    pub fn new(core: UltronCore) -> Self {
        Self { core }
    }

    /// Converte um payload JSON cru em `HookEvent`, persiste e publica no barramento.
    /// Retorna `Ok(None)` quando o payload é malformado ou desconhecido.
    pub async fn ingest_raw(
        &self,
        session_id: Uuid,
        agent_id: &str,
        raw_json: &str,
    ) -> Result<Option<HookEvent>, CoreError> {
        let parsed = match parse_hook_payload(raw_json) {
            Some(ev) => ev,
            None => {
                tracing::warn!(
                    session_id = %session_id,
                    agent_id = %agent_id,
                    "payload de hook malformado ou desconhecido descartado"
                );
                return Ok(None);
            }
        };

        let payload = serde_json::to_value(&parsed).unwrap_or_else(|_| json!({}));
        let event = Event::new(
            self.core.ports().ids.new_id(),
            parsed.event_type(),
            self.core.ports().clock.now(),
            session_id,
            EventSource::Provider {
                id: agent_id.to_owned(),
            },
            payload,
        );
        self.core.store().append_event(event.clone()).await?;
        self.core.events().publish(event);
        Ok(Some(parsed))
    }
}

fn parse_hook_payload(raw_json: &str) -> Option<HookEvent> {
    let value: Value = serde_json::from_str(raw_json).ok()?;
    let obj = value.as_object()?;
    let name = obj.get("hook_event_name")?.as_str()?;

    match name {
        "PreToolUse" => {
            let tool_name = obj.get("tool_name")?.as_str()?.to_owned();
            let tool_input = obj.get("tool_input").cloned().unwrap_or_else(|| json!({}));
            Some(HookEvent::PreToolUse {
                tool_name,
                tool_input,
            })
        }
        "PostToolUse" => {
            let tool_name = obj.get("tool_name")?.as_str()?.to_owned();
            let tool_response = obj
                .get("tool_response")
                .cloned()
                .unwrap_or_else(|| json!({}));
            Some(HookEvent::PostToolUse {
                tool_name,
                tool_response,
            })
        }
        "SessionStart" => Some(HookEvent::SessionStart {
            source: obj.get("source").and_then(Value::as_str).map(str::to_owned),
        }),
        "SessionEnd" => Some(HookEvent::SessionEnd {
            reason: obj.get("reason").and_then(Value::as_str).map(str::to_owned),
        }),
        "Notification" => {
            let message = obj.get("message")?.as_str()?.to_owned();
            Some(HookEvent::Notification { message })
        }
        "Stop" => Some(HookEvent::Stop {
            stop_hook_active: obj
                .get("stop_hook_active")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }),
        _ => None,
    }
}
