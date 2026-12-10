//! Fakes escritos à mão para as portas do Core (TDD.md, seção 3).
//!
//! Regra de revisão: se um teste precisa de `sleep`, `Instant::now()` ou rede,
//! a porta correspondente está faltando aqui.

mod agent;
mod fake_acp;
mod fake_claude;
mod llm;
mod tools;

pub use agent::{ScriptedAgent, ScriptedTurn};
pub use fake_acp::{fake_acp_path, fake_mcp_path};
pub use fake_claude::{FakeClaudeScript, fake_claude_path, read_fake_claude_log, ultron_hook_path};
pub use llm::ScriptedLlm;
pub use tools::{FakeTools, ManualClockSleeper, RecordingAudit, ScriptedApprovals};

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Duration, TimeZone, Utc};
use ultron_core::{Clock, Ids, Ports};
use uuid::Uuid;

/// Relógio que só avança quando o teste manda.
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<DateTime<Utc>>,
}

impl ManualClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
        }
    }

    pub fn advance(&self, by: Duration) {
        *self.lock() += by;
    }

    pub fn set(&self, at: DateTime<Utc>) {
        *self.lock() = at;
    }

    fn lock(&self) -> MutexGuard<'_, DateTime<Utc>> {
        // Um teste que entrou em pânico segurando o lock não deve envenenar os outros.
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for ManualClock {
    /// Começa em 2026-01-01T00:00:00Z.
    fn default() -> Self {
        Self::new(epoch())
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.lock()
    }
}

/// Instante inicial padrão dos testes.
pub fn epoch() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .single()
        .unwrap_or_default()
}

/// Gera `00000000-...-000000000001`, `...0002`, e assim por diante.
#[derive(Debug)]
pub struct SequentialIds {
    next: AtomicU64,
}

impl SequentialIds {
    pub fn new() -> Self {
        Self::starting_at(1)
    }

    pub fn starting_at(first: u64) -> Self {
        Self {
            next: AtomicU64::new(first),
        }
    }
}

impl Default for SequentialIds {
    fn default() -> Self {
        Self::new()
    }
}

impl Ids for SequentialIds {
    fn new_id(&self) -> Uuid {
        Uuid::from_u128(u128::from(self.next.fetch_add(1, Ordering::SeqCst)))
    }
}

/// Portas determinísticas, mantendo acesso ao relógio para avançá-lo.
pub fn deterministic_ports() -> (Ports, Arc<ManualClock>) {
    let clock = Arc::new(ManualClock::default());
    let ports = Ports {
        clock: clock.clone(),
        ids: Arc::new(SequentialIds::new()),
    };
    (ports, clock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_clock_only_moves_when_told() {
        let clock = ManualClock::default();
        assert_eq!(clock.now(), epoch());
        assert_eq!(clock.now(), epoch());
        clock.advance(Duration::seconds(90));
        assert_eq!(clock.now(), epoch() + Duration::seconds(90));
        clock.set(epoch());
        assert_eq!(clock.now(), epoch());
    }

    #[test]
    fn sequential_ids_are_predictable() {
        let ids = SequentialIds::new();
        assert_eq!(ids.new_id(), Uuid::from_u128(1));
        assert_eq!(ids.new_id(), Uuid::from_u128(2));
        assert_eq!(SequentialIds::starting_at(42).new_id(), Uuid::from_u128(42));
    }
}
