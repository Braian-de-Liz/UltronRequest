//! `FakeTools`, `RecordingAudit` e `ManualClockSleeper` (TDD.md, seção 3 e Fase 3).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use ultron_core::{Sleeper, ToolExecution, ToolOutput, ToolRuntime};
use ultron_security::{AuditDecision, AuditEntry, AuditError, AuditSink};
use uuid::Uuid;

use crate::ManualClock;

/// `AuditSink` em memória compartilhável para testes do Policy Engine e `FakeTools`.
#[derive(Debug, Default, Clone)]
pub struct RecordingAudit {
    entries: Arc<Mutex<Vec<AuditEntry>>>,
}

impl RecordingAudit {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> Vec<AuditEntry> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn has_allowed(&self, correlation_id: Uuid, call_hash: &str) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|e| {
                e.session_id == correlation_id
                    && e.call_hash == call_hash
                    && e.decision == AuditDecision::Allow
            })
    }
}

impl AuditSink for RecordingAudit {
    fn record(&mut self, entry: &AuditEntry) -> Result<(), AuditError> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(entry.clone());
        Ok(())
    }
}

/// Fake de `ToolRuntime` que registra chamadas, devolve saídas programadas e
/// **verifica a invariante central**: se um `RecordingAudit` estiver vinculado,
/// falha caso `run` seja chamado sem decisão `Allow` prévia para o mesmo
/// `correlation_id` e `call_hash`.
#[derive(Debug)]
pub struct FakeTools {
    audit: Option<RecordingAudit>,
    outputs: Mutex<HashMap<String, ToolOutput>>,
    default_output: ToolOutput,
    executed: Mutex<Vec<ToolExecution>>,
    unverified_calls: Mutex<Vec<ToolExecution>>,
}

impl FakeTools {
    pub fn new() -> Self {
        Self {
            audit: None,
            outputs: Mutex::new(HashMap::new()),
            default_output: ToolOutput::ok("ok"),
            executed: Mutex::new(Vec::new()),
            unverified_calls: Mutex::new(Vec::new()),
        }
    }

    /// Vincula a auditoria do Policy Engine para garantir "nenhuma tool sem Policy".
    pub fn with_policy_audit(audit: RecordingAudit) -> Self {
        Self {
            audit: Some(audit),
            ..Self::new()
        }
    }

    pub fn set_output(&self, tool: impl Into<String>, output: ToolOutput) {
        self.outputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tool.into(), output);
    }

    pub fn executed(&self) -> Vec<ToolExecution> {
        self.executed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Chamadas que chegaram ao `ToolRuntime` sem decisão `Allow` na auditoria.
    /// Deve ser sempre vazio.
    pub fn unverified_calls(&self) -> Vec<ToolExecution> {
        self.unverified_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl Default for FakeTools {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl ToolRuntime for FakeTools {
    async fn run(&self, call: ToolExecution) -> ToolOutput {
        if let Some(audit) = &self.audit
            && !audit.has_allowed(call.correlation_id, &call.call_hash)
        {
            self.unverified_calls
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(call.clone());
        }
        self.executed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(call.clone());

        self.outputs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&call.tool)
            .cloned()
            .unwrap_or_else(|| self.default_output.clone())
    }
}

/// `Sleeper` determinístico que avança o `ManualClock` sem bloquear a thread.
#[derive(Debug)]
pub struct ManualClockSleeper {
    clock: Arc<ManualClock>,
    sleeps: Mutex<Vec<Duration>>,
}

impl ManualClockSleeper {
    pub fn new(clock: Arc<ManualClock>) -> Self {
        Self {
            clock,
            sleeps: Mutex::new(Vec::new()),
        }
    }

    pub fn sleeps(&self) -> Vec<Duration> {
        self.sleeps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

#[async_trait]
impl Sleeper for ManualClockSleeper {
    async fn sleep(&self, duration: Duration) {
        self.sleeps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(duration);
        let delta = chrono::Duration::from_std(duration).unwrap_or(chrono::Duration::zero());
        self.clock.advance(delta);
    }
}

/// `ApprovalGate` roteirizada: devolve as respostas na ordem em que foram
/// enfileiradas (ou a padrão) e guarda cada pedido recebido.
#[derive(Debug)]
pub struct ScriptedApprovals {
    inner: Mutex<ScriptedApprovalsInner>,
    hang: bool,
}

#[derive(Debug, Default)]
struct ScriptedApprovalsInner {
    responses: std::collections::VecDeque<ultron_core::ApprovalResponse>,
    fallback: Option<ultron_core::ApprovalResponse>,
    requests: Vec<ultron_core::ApprovalRequest>,
}

impl ScriptedApprovals {
    /// Responde sempre `response` quando a fila está vazia.
    pub fn always(response: ultron_core::ApprovalResponse) -> Self {
        Self {
            inner: Mutex::new(ScriptedApprovalsInner {
                fallback: Some(response),
                ..Default::default()
            }),
            hang: false,
        }
    }

    /// Nunca responde (para testar o tempo limite da aprovação).
    pub fn never() -> Self {
        Self {
            inner: Mutex::new(ScriptedApprovalsInner::default()),
            hang: true,
        }
    }

    pub fn push(&self, response: ultron_core::ApprovalResponse) {
        self.lock().responses.push_back(response);
    }

    pub fn requests(&self) -> Vec<ultron_core::ApprovalRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ScriptedApprovalsInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[async_trait]
impl ultron_core::ApprovalGate for ScriptedApprovals {
    async fn request(
        &self,
        request: ultron_core::ApprovalRequest,
    ) -> ultron_core::ApprovalResponse {
        let response = {
            let mut inner = self.lock();
            inner.requests.push(request);
            inner.responses.pop_front().or(inner.fallback)
        };
        match response {
            Some(response) if !self.hang => response,
            _ => std::future::pending().await,
        }
    }
}
