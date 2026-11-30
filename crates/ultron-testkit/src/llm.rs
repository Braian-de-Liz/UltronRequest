//! `ScriptedLlm`: fake determinístico de `LlmProvider` (TDD.md, seção 3 e Fases 2–3).
//!
//! No modo `forbid_calls()`, qualquer invocação de `stream` falha o teste
//! imediatamente — usado para provar a invariante de camada fina no modo agente
//! (TDD.md, Fase 2, seção 8.1).

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use ultron_providers::{
    LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmResult, ModelCapabilities,
    llm_event_channel,
};

#[derive(Debug, Clone)]
enum ScriptedStep {
    Events(Vec<LlmEvent>),
    Error(LlmError),
}

/// Fake determinístico de `LlmProvider`.
#[derive(Debug)]
pub struct ScriptedLlm {
    id: String,
    capabilities: ModelCapabilities,
    forbid_calls: bool,
    calls: AtomicUsize,
    recorded_requests: Mutex<Vec<LlmRequest>>,
    turns: Mutex<VecDeque<ScriptedStep>>,
}

impl ScriptedLlm {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            capabilities: ModelCapabilities::default(),
            forbid_calls: false,
            calls: AtomicUsize::new(0),
            recorded_requests: Mutex::new(Vec::new()),
            turns: Mutex::new(VecDeque::new()),
        }
    }

    /// Cria um `ScriptedLlm` que falha o teste se for invocado.
    pub fn forbid_calls(id: impl Into<String>) -> Self {
        Self {
            forbid_calls: true,
            ..Self::new(id)
        }
    }

    pub fn with_capabilities(mut self, capabilities: ModelCapabilities) -> Self {
        self.capabilities = capabilities;
        self
    }

    pub fn push_turn(&self, events: Vec<LlmEvent>) {
        self.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(ScriptedStep::Events(events));
    }

    pub fn push_error(&self, error: LlmError) {
        self.turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(ScriptedStep::Error(error));
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn requests(&self) -> Vec<LlmRequest> {
        self.recorded_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[async_trait]
impl LlmProvider for ScriptedLlm {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ModelCapabilities {
        self.capabilities.clone()
    }

    async fn stream(&self, request: LlmRequest) -> LlmResult<LlmEventStream> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.recorded_requests
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request);

        if self.forbid_calls {
            return Err(LlmError::Protocol(format!(
                "LlmProvider '{}' não deve ser invocado no modo agente",
                self.id
            )));
        }

        let step = self
            .turns
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .ok_or_else(|| {
                LlmError::Protocol(format!("ScriptedLlm '{}' sem turnos restantes", self.id))
            })?;

        match step {
            ScriptedStep::Error(err) => Err(err),
            ScriptedStep::Events(events) => {
                let (tx, rx) = llm_event_channel(events.len().max(1));
                for event in events {
                    let _ = tx.send(event).await;
                }
                Ok(rx)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ultron_providers::{LlmMessage, StopReason};

    fn req() -> LlmRequest {
        LlmRequest {
            model: "fake-model".to_owned(),
            messages: vec![LlmMessage::user("oi")],
            max_tokens: None,
            tools: Vec::new(),
        }
    }

    #[tokio::test]
    async fn forbid_calls_rejects_and_counts_any_invocation() {
        let llm = ScriptedLlm::forbid_calls("anthropic");
        assert_eq!(llm.call_count(), 0);
        let err = llm.stream(req()).await.unwrap_err();
        assert!(matches!(err, LlmError::Protocol(_)));
        assert_eq!(llm.call_count(), 1);
    }

    #[tokio::test]
    async fn replays_scripted_llm_events_and_errors() {
        let llm = ScriptedLlm::new("anthropic");
        llm.push_error(LlmError::RateLimited {
            retry_after_secs: Some(3),
        });
        llm.push_turn(vec![
            LlmEvent::TextDelta {
                text: "olá".to_owned(),
            },
            LlmEvent::Done {
                stop_reason: StopReason::EndTurn,
            },
        ]);

        assert_eq!(
            llm.stream(req()).await.unwrap_err(),
            LlmError::RateLimited {
                retry_after_secs: Some(3)
            }
        );

        let mut stream = llm.stream(req()).await.unwrap();
        let mut got = Vec::new();
        while let Some(ev) = stream.recv().await {
            got.push(ev);
        }
        assert_eq!(
            got,
            vec![
                LlmEvent::TextDelta {
                    text: "olá".to_owned()
                },
                LlmEvent::Done {
                    stop_reason: StopReason::EndTurn
                }
            ]
        );
        assert_eq!(llm.call_count(), 2);
        assert_eq!(llm.requests().len(), 2);
    }
}
