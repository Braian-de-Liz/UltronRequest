//! Native Engine: loop de agente controlado pelo Ultron sobre `LlmProvider`
//! (Plano Diretor 8.1; TDD.md, Fase 3).
//!
//! Invariante central: **nenhuma ferramenta executa sem decisão `Allow` prévia
//! e auditada pelo `PolicyEngine`**. Resultados de ferramentas nunca alteram a
//! política nem o perfil de autonomia.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use thiserror::Error;
use tokio::sync::watch;
use ultron_events::{Event, EventSource, types};
use ultron_providers::{
    LlmError, LlmEvent, LlmEventStream, LlmMessage, LlmProvider, LlmRequest, StopReason,
    ToolUseCall,
};
use ultron_security::{
    AuditSink, PathError, PolicyDecision, PolicyEngine, PolicyRequest, RequestError, ScopeHandle,
    ToolCall, redact_json,
};
use ultron_storage::MessageRecord;
use uuid::Uuid;

use crate::{
    ApprovalGate, ApprovalRequest, ApprovalResponse, CallClassifier, CallContext, ContextProvider,
    CoreError, DenyAllGate, Role, SessionCommand, SessionState, Sleeper, TokioSleeper,
    ToolExecution, ToolOutput, ToolRuntime, UltronCore, interrupted_reply,
};

/// Tamanho máximo de cada texto de ferramenta guardado no histórico.
const MAX_HISTORY_TOOL_BYTES: usize = 32 * 1024;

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
    /// Prompt de sistema enviado antes do histórico (persona e regras).
    pub system_prompt: Option<String>,
    /// Tempo máximo do turno inteiro, incluindo ferramentas (achado A7).
    pub turn_timeout: Duration,
    /// Quanto tempo o turno espera pela decisão humana antes de desistir.
    pub approval_timeout: Duration,
    /// Pastas em que as ferramentas podem mexer em arquivos (vale na hora
    /// quando muda). `None`: só `root`.
    pub scope: Option<ScopeHandle>,
    /// Ferramentas de leitura que podem repetir a mesma chamada no turno sem
    /// contar como ciclo: a tela e as janelas mudam entre uma chamada e
    /// outra (ex.: `screenshot` antes e depois de clicar). O limite de
    /// iterações continua valendo para elas.
    pub repeatable_tools: Vec<String>,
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
            system_prompt: None,
            turn_timeout: Duration::from_secs(15 * 60),
            approval_timeout: Duration::from_secs(5 * 60),
            scope: None,
            repeatable_tools: Vec::new(),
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
    #[error("o turno da sessão {session_id} passou do tempo limite de {after_secs}s")]
    TimedOut { session_id: Uuid, after_secs: u64 },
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
    approvals: Arc<dyn ApprovalGate>,
    context: Option<Arc<dyn ContextProvider>>,
    classifier: Option<Arc<dyn CallClassifier>>,
    config: NativeConfig,
}

/// Uma rodada de ferramentas, guardada para reconstruir o histórico (A8).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ToolRound {
    text: String,
    calls: Vec<ToolUseCall>,
    results: Vec<ToolRoundResult>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ToolRoundResult {
    call_id: String,
    content: String,
    is_error: bool,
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
            approvals: Arc::new(DenyAllGate),
            context: None,
            classifier: None,
            config,
        }
    }

    /// Define quem classifica as chamadas antes da política (alvo, risco
    /// mínimo, chave da aprovação por prazo).
    pub fn with_classifier(mut self, classifier: Arc<dyn CallClassifier>) -> Self {
        self.classifier = Some(classifier);
        self
    }

    pub fn with_sleeper(mut self, sleeper: Arc<dyn Sleeper>) -> Self {
        self.sleeper = sleeper;
        self
    }

    /// Define quem responde aos pedidos de aprovação. Sem isso, toda chamada
    /// que exige aprovação é negada.
    pub fn with_approval_gate(mut self, gate: Arc<dyn ApprovalGate>) -> Self {
        self.approvals = gate;
        self
    }

    /// Define de onde vem a memória relevante de cada turno.
    pub fn with_context_provider(mut self, context: Arc<dyn ContextProvider>) -> Self {
        self.context = Some(context);
        self
    }

    /// Troca a política (ex.: o usuário mudou o perfil de autonomia). Vale a
    /// partir da próxima decisão; aprovações pendentes da política antiga
    /// deixam de existir.
    pub fn replace_policy(&self, policy: PolicyEngine<A>) {
        *self.policy.lock().unwrap_or_else(|e| e.into_inner()) = policy;
    }

    pub fn llm_id(&self) -> &str {
        self.llm.id()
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
        let mut streamed = String::new();
        let result = tokio::time::timeout(
            self.config.turn_timeout,
            self.run_turn(
                session_id,
                user_message_id,
                user_text,
                &mut cancel,
                &mut streamed,
            ),
        )
        .await;

        match result {
            Ok(Ok(outcome)) => Ok(outcome),
            Ok(Err(err)) => {
                // Grava o que chegou a ser dito e o motivo (achado A6).
                let reason = match &err {
                    NativeError::Cancelled(_) => String::from("turno cancelado"),
                    other => other.to_string(),
                };
                self.persist_interrupted(session_id, user_message_id, &streamed, &reason)
                    .await?;
                Err(err)
            }
            Err(_) => {
                let after_secs = self.config.turn_timeout.as_secs();
                self.persist_interrupted(
                    session_id,
                    user_message_id,
                    &streamed,
                    "o turno passou do tempo limite",
                )
                .await?;
                self.record_provider_event(
                    session_id,
                    user_message_id,
                    types::AGENT_TURN_FAILED,
                    json!({ "message": "timeout", "after_secs": after_secs }),
                )
                .await?;
                let _ = self
                    .core
                    .sessions()
                    .interrupt(session_id, "turn_timeout")
                    .await;
                Err(NativeError::TimedOut {
                    session_id,
                    after_secs,
                })
            }
        }
    }

    async fn run_turn(
        &self,
        session_id: Uuid,
        user_message_id: Uuid,
        user_text: &str,
        cancel: &mut watch::Receiver<bool>,
        streamed: &mut String,
    ) -> Result<NativeOutcome, NativeError> {
        let mut messages = self.load_history(session_id).await?;
        if let Some(context) = &self.context
            && let Some(extra) = context.context_for(session_id, user_text).await
            && !extra.trim().is_empty()
        {
            match messages.first_mut() {
                Some(first) if first.role == ultron_providers::LlmRole::System => {
                    first.content.push_str("\n\n");
                    first.content.push_str(&extra);
                }
                _ => messages.insert(0, LlmMessage::system(extra)),
            }
        }
        let mut seen_calls: HashSet<(String, String)> = HashSet::new();
        let mut total_thinking = String::new();
        let tools = self.tools.definitions();

        for iteration in 1..=self.config.max_iterations {
            if self.is_cancelled(cancel) {
                self.handle_cancellation(session_id, user_message_id)
                    .await?;
                return Err(NativeError::Cancelled(session_id));
            }

            let request = LlmRequest {
                model: self.config.model.clone(),
                messages: messages.clone(),
                max_tokens: self.config.max_tokens,
                tools: tools.clone(),
            };

            let mut stream = self
                .stream_with_retry(&request, session_id, user_message_id, cancel)
                .await?;

            let mut turn_text = String::new();
            let mut tool_calls: Vec<ToolUseCall> = Vec::new();
            let mut stop_reason: Option<StopReason> = None;

            loop {
                if self.is_cancelled(cancel) {
                    self.handle_cancellation(session_id, user_message_id)
                        .await?;
                    return Err(NativeError::Cancelled(session_id));
                }

                let next_event = tokio::select! {
                    biased;
                    _ = cancel.changed() => {
                        if self.is_cancelled(cancel) {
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
                        streamed.push_str(&text);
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

            messages.push(LlmMessage::assistant(turn_text.clone(), tool_calls.clone()));
            if !turn_text.is_empty() {
                streamed.push_str("\n\n");
            }
            let mut round = ToolRound {
                text: turn_text,
                calls: tool_calls.clone(),
                results: Vec::new(),
            };

            for call in tool_calls {
                if self.is_cancelled(cancel) {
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
                        "input": redact_json(&call.input),
                    }),
                )
                .await?;

                let output = self
                    .evaluate_and_run_tool(
                        session_id,
                        user_message_id,
                        &call,
                        &mut seen_calls,
                        cancel,
                    )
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

                // Imagens valem só para esta rodada: o histórico guarda um
                // aviso no lugar (megabytes por captura, e o modelo pode
                // capturar de novo se precisar).
                let mut saved = truncate_utf8(&output.content, MAX_HISTORY_TOOL_BYTES);
                if !output.images.is_empty() {
                    saved.push_str(&format!(
                        "\n[{} imagem(ns) vista(s) nesta rodada; não guardada(s) no histórico]",
                        output.images.len()
                    ));
                }
                round.results.push(ToolRoundResult {
                    call_id: call.call_id.clone(),
                    content: saved,
                    is_error: output.is_error,
                });
                messages.push(
                    LlmMessage::tool_result(call.call_id, output.content, output.is_error)
                        .with_images(output.images),
                );
            }

            // A rodada vai para o histórico para que o próximo turno saiba o
            // que as ferramentas devolveram (achado A8).
            self.record_provider_event(
                session_id,
                user_message_id,
                types::AGENT_TOOL_ROUND,
                serde_json::to_value(&round).unwrap_or(Value::Null),
            )
            .await?;
        }

        Err(NativeError::MaxIterationsReached(
            self.config.max_iterations,
        ))
    }

    async fn evaluate_and_run_tool(
        &self,
        session_id: Uuid,
        cause: Uuid,
        call: &ToolUseCall,
        seen_calls: &mut HashSet<(String, String)>,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<ToolOutput, NativeError> {
        let scope = self
            .config
            .scope
            .as_ref()
            .map(ScopeHandle::get)
            .unwrap_or_default();
        let parsed = PolicyRequest::parse_in(
            ToolCall {
                session_id,
                provider_id: self.llm.id().to_owned(),
                project: self.config.project.clone(),
                tool: call.name.clone(),
                input: call.input.clone(),
                root: self.config.root.clone(),
            },
            &scope,
        );

        let context = self
            .classifier
            .as_ref()
            .map(|c| c.classify(&call.name, &call.input))
            .unwrap_or_default();
        let request = match parsed {
            Ok(req) => req.with_context(context.target.clone(), context.escalation),
            Err(RequestError::Path(PathError::Blocked)) => {
                return Ok(ToolOutput::err(
                    "caminho recusado: pasta protegida (segredos ou dados do Ultron)",
                ));
            }
            Err(RequestError::Path(e)) => {
                return Ok(ToolOutput::err(format!(
                    "caminho recusado: {e}; só as pastas liberadas nas Configurações"
                )));
            }
            Err(_) => return Ok(ToolOutput::err("entrada malformada")),
        };

        let call_hash = request.call_hash().to_owned();
        let cycle_key = (call.name.clone(), call_hash.clone());
        let repeatable = self.config.repeatable_tools.contains(&call.name);
        if !repeatable && !seen_calls.insert(cycle_key) {
            return Err(NativeError::CycleDetected {
                tool: call.name.clone(),
                call_hash,
            });
        }

        let now = self.core.ports().clock.now();
        let mut decision = {
            let mut policy = self.policy.lock().unwrap_or_else(|e| e.into_inner());
            policy.decide(&request, now)
        };

        if let PolicyDecision::RequireApproval { reason, .. } = &decision {
            decision = self
                .ask_approval(session_id, cause, &request, call, reason, &context, cancel)
                .await?;
        }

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

    /// Pausa o turno e pergunta ao humano (achado A5). Aprovado, concede a
    /// aprovação para esta chamada exata e decide de novo: quem libera a
    /// execução continua sendo o `PolicyEngine`.
    #[allow(clippy::too_many_arguments)]
    async fn ask_approval(
        &self,
        session_id: Uuid,
        cause: Uuid,
        request: &PolicyRequest,
        call: &ToolUseCall,
        reason: &str,
        context: &CallContext,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<PolicyDecision, NativeError> {
        let approval = ApprovalRequest {
            approval_id: self.core.ports().ids.new_id(),
            session_id,
            provider_id: self.llm.id().to_owned(),
            tool: call.name.clone(),
            input: redact_json(&call.input),
            call_hash: request.call_hash(),
            reason: reason.to_owned(),
            target: request.target().map(str::to_owned),
            grant_key: context.grant_key.clone(),
            grant_blocked: context.grant_blocked,
        };
        let approval_id = approval.approval_id;
        let response = if self.approvals.standing_approval(&approval) {
            self.record_provider_event(
                session_id,
                cause,
                types::APPROVAL_AUTO,
                serde_json::to_value(&approval).unwrap_or(Value::Null),
            )
            .await?;
            ApprovalResponse::Approved
        } else {
            let mut payload = serde_json::to_value(&approval).unwrap_or(Value::Null);
            payload["grantable"] = json!(self.approvals.grantable(&approval));
            self.record_provider_event(session_id, cause, types::APPROVAL_REQUESTED, payload)
                .await?;
            self.wait_approval(session_id, cause, approval, cancel)
                .await?
        };

        Ok(match response {
            ApprovalResponse::Approved => {
                let now = self.core.ports().clock.now();
                let mut policy = self.policy.lock().unwrap_or_else(|e| e.into_inner());
                match policy.grant_pending_approval(
                    request,
                    approval_id,
                    now,
                    chrono::Duration::minutes(5),
                ) {
                    Some(_) => policy.decide(request, now),
                    None => PolicyDecision::deny("aprovação não corresponde à chamada pendente"),
                }
            }
            ApprovalResponse::Denied => PolicyDecision::deny("negado pelo usuário"),
            ApprovalResponse::TimedOut => PolicyDecision::deny("aprovação expirou sem resposta"),
        })
    }

    /// Espera a decisão do humano (ou o cancelamento do turno).
    async fn wait_approval(
        &self,
        session_id: Uuid,
        cause: Uuid,
        approval: ApprovalRequest,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<ApprovalResponse, NativeError> {
        let approval_id = approval.approval_id;
        let response = tokio::select! {
            biased;
            _ = wait_cancelled(cancel) => {
                self.record_provider_event(
                    session_id,
                    cause,
                    types::APPROVAL_RESOLVED,
                    json!({ "approval_id": approval_id, "response": "cancelled" }),
                )
                .await?;
                self.handle_cancellation(session_id, cause).await?;
                return Err(NativeError::Cancelled(session_id));
            }
            response = tokio::time::timeout(
                self.config.approval_timeout,
                self.approvals.request(approval),
            ) => response.unwrap_or(ApprovalResponse::TimedOut),
        };

        self.record_provider_event(
            session_id,
            cause,
            types::APPROVAL_RESOLVED,
            json!({ "approval_id": approval_id, "response": response.as_str() }),
        )
        .await?;
        Ok(response)
    }

    async fn persist_interrupted(
        &self,
        session_id: Uuid,
        cause: Uuid,
        partial: &str,
        reason: &str,
    ) -> Result<(), CoreError> {
        let content = interrupted_reply(partial, reason);
        let message_id = self.core.ports().ids.new_id();
        let now = self.core.ports().clock.now();
        let record = MessageRecord {
            id: message_id,
            session_id,
            role: Role::Assistant.as_str().to_owned(),
            content: content.clone(),
            created_at: now,
        };
        let mut event = Event::new(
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
                "partial": true,
            }),
        );
        event.causation_id = Some(cause);
        self.core
            .store()
            .append_message(record, vec![event.clone()])
            .await?;
        self.core.events().publish(event);
        Ok(())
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

    /// Histórico enviado ao modelo: prompt de sistema, mensagens e as rodadas
    /// de ferramentas de cada turno, na ordem em que aconteceram (achado A8).
    async fn load_history(&self, session_id: Uuid) -> Result<Vec<LlmMessage>, CoreError> {
        let records = self.core.store().list_messages(session_id).await?;
        let mut rounds: HashMap<Uuid, Vec<ToolRound>> = HashMap::new();
        for stored in self
            .core
            .store()
            .list_events_by_correlation(session_id)
            .await?
        {
            let event = stored.event;
            if event.event_type != types::AGENT_TOOL_ROUND {
                continue;
            }
            let (Some(cause), Ok(round)) = (
                event.causation_id,
                serde_json::from_value::<ToolRound>(event.payload),
            ) else {
                continue;
            };
            rounds.entry(cause).or_default().push(round);
        }

        let mut history = Vec::with_capacity(records.len() + 1);
        if let Some(prompt) = self.config.system_prompt.as_deref()
            && !prompt.trim().is_empty()
        {
            history.push(LlmMessage::system(prompt));
        }
        for m in records {
            let is_user = !matches!(Role::parse(&m.role), Some(Role::Assistant));
            let id = m.id;
            history.push(if is_user {
                LlmMessage::user(m.content)
            } else {
                LlmMessage::assistant(m.content, Vec::new())
            });
            if is_user && let Some(turn_rounds) = rounds.remove(&id) {
                for round in turn_rounds {
                    history.push(LlmMessage::assistant(round.text, round.calls));
                    for result in round.results {
                        history.push(LlmMessage::tool_result(
                            result.call_id,
                            result.content,
                            result.is_error,
                        ));
                    }
                }
            }
        }
        Ok(history)
    }
}

/// Resolve quando o sinal de cancelamento vira `true` (ou o emissor some).
async fn wait_cancelled(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow() {
            return;
        }
        if cancel.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

fn truncate_utf8(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… [truncado]", &text[..end])
}
