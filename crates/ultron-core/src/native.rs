//! Native Engine: loop de agente controlado pelo Ultron sobre `LlmProvider`
//! (Plano Diretor 8.1; TDD.md, Fase 3).
//!
//! Invariante central: **nenhuma ferramenta executa sem decisão `Allow` prévia
//! e auditada pelo `PolicyEngine`**. Resultados de ferramentas nunca alteram a
//! política nem o perfil de autonomia.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use thiserror::Error;
use tokio::sync::watch;
use ultron_events::{Event, EventSource, types};
use ultron_providers::{
    LlmError, LlmEvent, LlmEventStream, LlmMessage, LlmProvider, LlmRequest, StopReason,
    ToolUseCall,
};
use ultron_security::{AuditSink, PolicyDecision, PolicyEngine, PolicyRequest, ToolCall};
use ultron_storage::MessageRecord;
use uuid::Uuid;

use crate::{
    CoreError, Role, SessionCommand, SessionState, Sleeper, TokioSleeper, ToolExecution,
    ToolOutput, ToolRuntime, UltronCore,
};

/// Configuração do loop nativo.
#[derive(Debug, Clone)]
pub struct NativeConfig {
    pub model: String,
    pub project: String,
    pub root: PathBuf,
    pub max_iterations: usize,
    pub max_retries: usize,
    pub base_backoff_secs: u64,
    pub max_tokens: Option<u32>,
}

impl NativeConfig {
    pub fn new(model: impl Into<String>, root: impl Into<PathBuf>) -> Self {
        Self {
            model: model.into(),
            project: String::from("default"),
            root: root.into(),
            max_iterations: 8,
            max_retries: 3,
            base_backoff_secs: 1,
            max_tokens: None,
        }
    }
}

/// Erros do Native Engine.
#[derive(Debug, Error)]
pub enum NativeError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Llm(#[from] LlmError),
    #[error("limite máximo de iterações atingido ({0})")]
    MaxIterationsReached(usize),
    #[error("ciclo detectado na chamada da ferramenta '{tool}' ({call_hash})")]
    CycleDetected { tool: String, call_hash: String },
    #[error("turno cancelado na sessão {0}")]
    Cancelled(Uuid),
}

/// Resultado observável de um turno no Native Engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeOutcome {
    pub reply: String,
    pub thinking: String,
    pub stop_reason: StopReason,
    pub iterations: usize,
    pub user_message_id: Uuid,
    pub assistant_message_id: Uuid,
}

/// Engine nativo: orquestra `LlmProvider`, `PolicyEngine`, `ToolRuntime` e o
/// histórico persistido no `UltronCore`.
pub struct NativeEngine<A: AuditSink> {
    core: UltronCore,
    llm: Arc<dyn LlmProvider>,
    tools: Arc<dyn ToolRuntime>,
    policy: Mutex<PolicyEngine<A>>,
    sleeper: Arc<dyn Sleeper>,
    config: NativeConfig,
}

impl<A: AuditSink> NativeEngine<A> {
    pub fn new(
        core: UltronCore,
        llm: Arc<dyn LlmProvider>,
        tools: Arc<dyn ToolRuntime>,
        policy: PolicyEngine<A>,
        config: NativeConfig,
    ) -> Self {
        Self {
            core,
            llm,
            tools,
            policy: Mutex::new(policy),
            sleeper: Arc::new(TokioSleeper),
            config,
        }
    }

    pub fn with_sleeper(mut self, sleeper: Arc<dyn Sleeper>) -> Self {
        self.sleeper = sleeper;
        self
    }

    /// Envia uma mensagem do usuário e executa o loop nativo até a resposta final.
    pub async fn send(
        &self,
        session_id: Uuid,
        user_text: &str,
    ) -> Result<NativeOutcome, NativeError> {
        let (_tx, rx) = watch::channel(false);
        self.send_cancellable(session_id, user_text, rx).await
    }

    /// Envia uma mensagem do usuário com suporte a cancelamento em qualquer ponto do loop.
    pub async fn send_cancellable(
        &self,
        session_id: Uuid,
        user_text: &str,
        mut cancel: watch::Receiver<bool>,
    ) -> Result<NativeOutcome, NativeError> {
        self.ensure_session_active(session_id).await?;

        let user_message_id = self.persist_user_message(session_id, user_text).await?;
        let mut messages = self.load_history(session_id).await?;
        let mut seen_calls: HashSet<(String, String)> = HashSet::new();
        let mut total_thinking = String::new();

        for iteration in 1..=self.config.max_iterations {
            if self.is_cancelled(&cancel) {
                self.handle_cancellation(session_id, user_message_id)
                    .await?;
                return Err(NativeError::Cancelled(session_id));
            }

            let request = LlmRequest {
                model: self.config.model.clone(),
                messages: messages.clone(),
                max_tokens: self.config.max_tokens,
            };

            let mut stream = self
                .stream_with_retry(&request, session_id, user_message_id, &mut cancel)
                .await?;

            let mut turn_text = String::new();
            let mut tool_calls: Vec<ToolUseCall> = Vec::new();
            let mut stop_reason: Option<StopReason> = None;

            loop {
                if self.is_cancelled(&cancel) {
                    self.handle_cancellation(session_id, user_message_id)
                        .await?;
                    return Err(NativeError::Cancelled(session_id));
                }

                let next_event = tokio::select! {
                    biased;
                    _ = cancel.changed() => {
                        if self.is_cancelled(&cancel) {
                            self.handle_cancellation(session_id, user_message_id).await?;
                            return Err(NativeError::Cancelled(session_id));
                        }
                        continue;
                    }
                    ev = stream.recv() => ev,
                };

                let Some(event) = next_event else {
                    break;
                };

                match event {
                    LlmEvent::TextDelta { text } => {
                        turn_text.push_str(&text);
                        self.record_provider_event(
                            session_id,
                            user_message_id,
                            types::AGENT_TEXT_DELTA,
                            json!({ "text": text }),
                        )
                        .await?;
                    }
                    LlmEvent::ThinkingDelta { text } => {
                        total_thinking.push_str(&text);
                    }
                    LlmEvent::ToolUse {
                        call_id,
                        name,
                        input,
                    } => {
                        tool_calls.push(ToolUseCall {
                            call_id,
                            name,
                            input,
                        });
                    }
                    LlmEvent::Done { stop_reason: sr } => {
                        stop_reason = Some(sr);
                        break;
                    }
                    LlmEvent::Error { error } => {
                        return Err(NativeError::Llm(error));
                    }
                }
            }

            let Some(stop_reason) = stop_reason else {
                return Err(NativeError::Llm(LlmError::StreamTruncated));
            };

            if tool_calls.is_empty() {
                let assistant_message_id = self
                    .persist_assistant_message(session_id, user_message_id, &turn_text)
                    .await?;
                return Ok(NativeOutcome {
                    reply: turn_text,
                    thinking: total_thinking,
                    stop_reason,
                    iterations: iteration,
                    user_message_id,
                    assistant_message_id,
                });
            }

            messages.push(LlmMessage::assistant(turn_text, tool_calls.clone()));

            for call in tool_calls {
                if self.is_cancelled(&cancel) {
                    self.handle_cancellation(session_id, user_message_id)
                        .await?;
                    return Err(NativeError::Cancelled(session_id));
                }

                self.record_provider_event(
                    session_id,
                    user_message_id,
                    types::AGENT_TOOL_STARTED,
                    json!({
                        "call_id": call.call_id,
                        "name": call.name,
                    }),
                )
                .await?;

                let output = self
                    .evaluate_and_run_tool(session_id, &call, &mut seen_calls)
                    .await?;

                self.record_provider_event(
                    session_id,
                    user_message_id,
                    types::AGENT_TOOL_COMPLETED,
                    json!({
                        "call_id": call.call_id,
                        "output": output.content,
                        "is_error": output.is_error,
                    }),
                )
                .await?;

                messages.push(LlmMessage::tool_result(
                    call.call_id,
                    output.content,
                    output.is_error,
                ));
            }
        }

        Err(NativeError::MaxIterationsReached(
            self.config.max_iterations,
        ))
    }

    async fn evaluate_and_run_tool(
        &self,
        session_id: Uuid,
        call: &ToolUseCall,
        seen_calls: &mut HashSet<(String, String)>,
    ) -> Result<ToolOutput, NativeError> {
        let parsed = PolicyRequest::parse(ToolCall {
            session_id,
            provider_id: self.llm.id().to_owned(),
            project: self.config.project.clone(),
            tool: call.name.clone(),
            input: call.input.clone(),
            root: self.config.root.clone(),
        });

        let request = match parsed {
            Ok(req) => req,
            Err(_) => return Ok(ToolOutput::err("entrada malformada")),
        };

        let call_hash = request.call_hash().to_owned();
        let cycle_key = (call.name.clone(), call_hash.clone());
        if !seen_calls.insert(cycle_key) {
            return Err(NativeError::CycleDetected {
                tool: call.name.clone(),
                call_hash,
            });
        }

        let now = self.core.ports().clock.now();
        let decision = {
            let mut policy = self.policy.lock().unwrap_or_else(|e| e.into_inner());
            policy.decide(&request, now)
        };

        match decision {
            PolicyDecision::Allow { .. } => {
                let output = self
                    .tools
                    .run(ToolExecution {
                        correlation_id: session_id,
                        call_id: call.call_id.clone(),
                        call_hash,
                        tool: call.name.clone(),
                        input: call.input.clone(),
                    })
                    .await;
                Ok(output)
            }
            PolicyDecision::Deny { reason } | PolicyDecision::RequireApproval { reason, .. } => {
                Ok(ToolOutput::err(reason))
            }
        }
    }

    async fn stream_with_retry(
        &self,
        request: &LlmRequest,
        session_id: Uuid,
        cause: Uuid,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<LlmEventStream, NativeError> {
        let mut attempt = 0usize;
        loop {
            if self.is_cancelled(cancel) {
                self.handle_cancellation(session_id, cause).await?;
                return Err(NativeError::Cancelled(session_id));
            }
            match self.llm.stream(request.clone()).await {
                Ok(stream) => return Ok(stream),
                Err(err) if err.is_retryable() && attempt < self.config.max_retries => {
                    let wait_secs = match &err {
                        LlmError::RateLimited {
                            retry_after_secs: Some(secs),
                        } => *secs,
                        _ => self
                            .config
                            .base_backoff_secs
                            .saturating_mul(1u64 << attempt.min(6)),
                    };
                    attempt += 1;
                    self.sleeper.sleep(Duration::from_secs(wait_secs)).await;
                }
                Err(err) => return Err(NativeError::Llm(err)),
            }
        }
    }

    fn is_cancelled(&self, cancel: &watch::Receiver<bool>) -> bool {
        *cancel.borrow()
    }

    async fn handle_cancellation(&self, session_id: Uuid, cause: Uuid) -> Result<(), CoreError> {
        let _ = self
            .core
            .sessions()
            .interrupt(session_id, "turno cancelado")
            .await;
        self.record_provider_event(session_id, cause, types::AGENT_TURN_CANCELLED, json!({}))
            .await
    }

    async fn ensure_session_active(&self, session_id: Uuid) -> Result<(), CoreError> {
        let session = self
            .core
            .sessions()
            .get(session_id)
            .await?
            .ok_or(CoreError::SessionNotFound(session_id))?;

        match session.state {
            SessionState::Created => {
                self.core.sessions().start(session_id).await?;
            }
            SessionState::Interrupted => {
                self.core.sessions().resume(session_id).await?;
            }
            SessionState::Active => {}
            SessionState::Completed | SessionState::Failed => {
                return Err(CoreError::InvalidTransition(crate::InvalidTransition {
                    from: session.state,
                    command: SessionCommand::Resume,
                }));
            }
        }
        Ok(())
    }

    async fn persist_user_message(
        &self,
        session_id: Uuid,
        content: &str,
    ) -> Result<Uuid, CoreError> {
        let message_id = self.core.ports().ids.new_id();
        let now = self.core.ports().clock.now();
        let record = MessageRecord {
            id: message_id,
            session_id,
            role: Role::User.as_str().to_owned(),
            content: content.to_owned(),
            created_at: now,
        };
        let event = Event::new(
            self.core.ports().ids.new_id(),
            types::MESSAGE_CREATED,
            now,
            session_id,
            EventSource::Ui,
            json!({
                "message_id": message_id,
                "role": Role::User.as_str(),
                "content": content,
            }),
        );
        self.core
            .store()
            .append_message(record, vec![event.clone()])
            .await?;
        self.core.events().publish(event);
        Ok(message_id)
    }

    async fn persist_assistant_message(
        &self,
        session_id: Uuid,
        cause: Uuid,
        content: &str,
    ) -> Result<Uuid, CoreError> {
        let message_id = self.core.ports().ids.new_id();
        let now = self.core.ports().clock.now();
        let record = MessageRecord {
            id: message_id,
            session_id,
            role: Role::Assistant.as_str().to_owned(),
            content: content.to_owned(),
            created_at: now,
        };
        let mut msg_event = Event::new(
            self.core.ports().ids.new_id(),
            types::MESSAGE_CREATED,
            now,
            session_id,
            EventSource::Provider {
                id: self.llm.id().to_owned(),
            },
            json!({
                "message_id": message_id,
                "role": Role::Assistant.as_str(),
                "content": content,
            }),
        );
        msg_event.causation_id = Some(cause);

        let mut completed_event = Event::new(
            self.core.ports().ids.new_id(),
            types::AGENT_TURN_COMPLETED,
            now,
            session_id,
            EventSource::Provider {
                id: self.llm.id().to_owned(),
            },
            json!({ "message_id": message_id }),
        );
        completed_event.causation_id = Some(cause);

        self.core
            .store()
            .append_message(record, vec![msg_event.clone(), completed_event.clone()])
            .await?;
        self.core.events().publish(msg_event);
        self.core.events().publish(completed_event);
        Ok(message_id)
    }

    async fn record_provider_event(
        &self,
        session_id: Uuid,
        cause: Uuid,
        event_type: &str,
        payload: serde_json::Value,
    ) -> Result<(), CoreError> {
        let mut event = Event::new(
            self.core.ports().ids.new_id(),
            event_type,
            self.core.ports().clock.now(),
            session_id,
            EventSource::Provider {
                id: self.llm.id().to_owned(),
            },
            payload,
        );
        event.causation_id = Some(cause);
        self.core.store().append_event(event.clone()).await?;
        self.core.events().publish(event);
        Ok(())
    }

    async fn load_history(&self, session_id: Uuid) -> Result<Vec<LlmMessage>, CoreError> {
        let records = self.core.store().list_messages(session_id).await?;
        Ok(records
            .into_iter()
            .map(|m| match Role::parse(&m.role) {
                Some(Role::Assistant) => LlmMessage::assistant(m.content, Vec::new()),
                _ => LlmMessage::user(m.content),
            })
            .collect())
    }
}
