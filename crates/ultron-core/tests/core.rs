//! Aceitação da Fase 1 e itens 2 e 3 da fatia vertical (TDD.md, seção 6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::Duration;
use std::sync::Arc;
use ultron_core::{CoreConfig, CoreError, Ports, SessionState, UltronCore};
use ultron_events::types;
use ultron_testkit::{ManualClock, deterministic_ports, epoch};
use uuid::Uuid;

struct Harness {
    dir: tempfile::TempDir,
    ports: Ports,
    clock: Arc<ManualClock>,
}

impl Harness {
    fn new() -> Self {
        let (ports, clock) = deterministic_ports();
        Self {
            dir: tempfile::tempdir().unwrap(),
            ports,
            clock,
        }
    }

    fn config(&self) -> CoreConfig {
        CoreConfig::new(self.dir.path().join("data"))
    }

    /// Mesmas portas entre reinícios: os ids continuam a sequência.
    async fn start(&self) -> UltronCore {
        UltronCore::start(self.config(), self.ports.clone())
            .await
            .unwrap()
    }
}

async fn event_types(core: &UltronCore, correlation: Uuid) -> Vec<String> {
    core.store()
        .list_events_by_correlation(correlation)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event.event_type)
        .collect()
}

#[tokio::test]
async fn mvp_1_and_10_core_starts_without_network_provider_or_vault() {
    let h = Harness::new();
    let core = h.start().await;

    assert!(h.config().database_path().exists());
    assert!(core.sessions().list().await.unwrap().is_empty());
    assert_eq!(
        event_types(&core, core.run_id()).await,
        vec![types::SYSTEM_STARTED]
    );
}

#[tokio::test]
async fn mvp_2_created_session_survives_restart() {
    let h = Harness::new();
    let created = {
        let core = h.start().await;
        let s = core.sessions().create("AMOTIF").await.unwrap();
        core.shutdown().await.unwrap();
        s
    };

    let core = h.start().await;
    let sessions = core.sessions().list().await.unwrap();
    assert_eq!(sessions, vec![created.clone()]);
    assert_eq!(sessions[0].title, "AMOTIF");
    assert_eq!(sessions[0].state, SessionState::Created);
}

#[tokio::test]
async fn lifecycle_events_are_persisted_in_order_with_session_correlation() {
    let h = Harness::new();
    let core = h.start().await;
    let sessions = core.sessions();

    let s = sessions.create("tarefa").await.unwrap();
    h.clock.advance(Duration::seconds(5));
    let started = sessions.start(s.id).await.unwrap();
    h.clock.advance(Duration::seconds(5));
    let done = sessions.complete(s.id).await.unwrap();

    assert_eq!(s.created_at, epoch());
    assert_eq!(started.state, SessionState::Active);
    assert_eq!(done.state, SessionState::Completed);
    assert_eq!(done.created_at, epoch());
    assert_eq!(done.updated_at, epoch() + Duration::seconds(10));

    assert_eq!(
        event_types(&core, s.id).await,
        vec![
            types::SESSION_CREATED,
            types::SESSION_STARTED,
            types::SESSION_COMPLETED
        ]
    );
    let stored = core.store().list_events_by_correlation(s.id).await.unwrap();
    assert_eq!(stored[2].event.payload["state"], "completed");
    assert_eq!(stored[2].event.payload["from"], "active");
    assert_eq!(stored[2].event.timestamp, done.updated_at);
}

#[tokio::test]
async fn invalid_transition_is_rejected_without_side_effects() {
    let h = Harness::new();
    let core = h.start().await;
    let s = core.sessions().create("x").await.unwrap();
    core.sessions().complete(s.id).await.unwrap();
    let before = core.store().list_events().await.unwrap().len();

    let err = core.sessions().start(s.id).await.unwrap_err();
    assert!(matches!(err, CoreError::InvalidTransition(_)));

    assert_eq!(core.store().list_events().await.unwrap().len(), before);
    let s = core.sessions().get(s.id).await.unwrap().unwrap();
    assert_eq!(s.state, SessionState::Completed);
}

#[tokio::test]
async fn unknown_session_is_reported() {
    let h = Harness::new();
    let core = h.start().await;
    let missing = Uuid::from_u128(999_999);
    assert!(matches!(
        core.sessions().start(missing).await,
        Err(CoreError::SessionNotFound(id)) if id == missing
    ));
    assert_eq!(core.sessions().get(missing).await.unwrap(), None);
}

#[tokio::test]
async fn failure_reason_is_recorded() {
    let h = Harness::new();
    let core = h.start().await;
    let s = core.sessions().create("x").await.unwrap();
    core.sessions().start(s.id).await.unwrap();
    core.sessions()
        .fail(s.id, "claude saiu com código 1")
        .await
        .unwrap();

    let stored = core.store().list_events_by_correlation(s.id).await.unwrap();
    let last = &stored.last().unwrap().event;
    assert_eq!(last.event_type, types::SESSION_FAILED);
    assert_eq!(last.payload["reason"], "claude saiu com código 1");
}

#[tokio::test]
async fn active_session_is_interrupted_by_restart_and_can_resume() {
    let h = Harness::new();
    let id = {
        let core = h.start().await;
        let s = core.sessions().create("longa").await.unwrap();
        core.sessions().start(s.id).await.unwrap();
        // Sem shutdown: simula o Core caindo com a sessão ativa.
        drop(core);
        s.id
    };

    let core = h.start().await;
    let s = core.sessions().get(id).await.unwrap().unwrap();
    assert_eq!(s.state, SessionState::Interrupted);

    let stored = core.store().list_events_by_correlation(id).await.unwrap();
    let last = &stored.last().unwrap().event;
    assert_eq!(last.event_type, types::SESSION_UPDATED);
    assert_eq!(last.payload["state"], "interrupted");
    assert_eq!(last.payload["reason"], "core_restart");

    let started = core
        .store()
        .list_events_by_correlation(core.run_id())
        .await
        .unwrap();
    assert_eq!(
        started[0].event.payload["interrupted_sessions"],
        serde_json::json!([id.to_string()])
    );

    let resumed = core.sessions().resume(id).await.unwrap();
    assert_eq!(resumed.state, SessionState::Active);
}

#[tokio::test]
async fn non_active_sessions_are_untouched_by_restart() {
    let h = Harness::new();
    let (created, done) = {
        let core = h.start().await;
        let a = core.sessions().create("a").await.unwrap();
        let b = core.sessions().create("b").await.unwrap();
        core.sessions().complete(b.id).await.unwrap();
        (a.id, b.id)
    };
    let core = h.start().await;
    let get = |id| core.sessions().get(id);
    assert_eq!(
        get(created).await.unwrap().unwrap().state,
        SessionState::Created
    );
    assert_eq!(
        get(done).await.unwrap().unwrap().state,
        SessionState::Completed
    );
}

#[tokio::test]
async fn lifecycle_events_are_published_on_the_bus() {
    let h = Harness::new();
    let core = h.start().await;
    let mut sub = core.events().subscribe_topic("session.");

    let s = core.sessions().create("x").await.unwrap();
    core.sessions().start(s.id).await.unwrap();

    let first = sub.recv().await.unwrap();
    assert_eq!(first.event_type, types::SESSION_CREATED);
    assert_eq!(first.correlation_id, s.id);
    assert_eq!(sub.recv().await.unwrap().event_type, types::SESSION_STARTED);
}

#[tokio::test]
async fn concurrent_transitions_on_same_session_apply_once() {
    let h = Harness::new();
    let core = h.start().await;
    let s = core.sessions().create("x").await.unwrap();

    let a = core.sessions().clone();
    let b = core.sessions().clone();
    let (ra, rb) = tokio::join!(a.start(s.id), b.start(s.id));
    assert_eq!(ra.is_ok() as u8 + rb.is_ok() as u8, 1);
    assert_eq!(
        event_types(&core, s.id).await,
        vec![types::SESSION_CREATED, types::SESSION_STARTED]
    );
}

#[tokio::test]
async fn shutdown_emits_system_stopped() {
    let h = Harness::new();
    let core = h.start().await;
    let run = core.run_id();
    core.shutdown().await.unwrap();

    let core = h.start().await;
    assert_eq!(
        event_types(&core, run).await,
        vec![types::SYSTEM_STARTED, types::SYSTEM_STOPPED]
    );
}
