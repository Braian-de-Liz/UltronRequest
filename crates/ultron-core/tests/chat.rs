//! Item 4 da fatia vertical (TDD.md, seção 6): enviar mensagem com
//! `ScriptedAgent` produz eventos em ordem no SQLite. Inclui os cenários de
//! falha do agente (cenário crítico 1) e retomada após reinício (6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use serde_json::json;
use ultron_core::{
    CoreConfig, CoreError, INTERRUPTED_MARKER, Ports, Role, SessionState, UltronCore,
};
use ultron_events::types;
use ultron_providers::{AgentEvent, AgentMessage};
use ultron_testkit::{ScriptedAgent, ScriptedTurn, deterministic_ports};
use uuid::Uuid;

const AGENT: &str = "scripted";

struct Harness {
    dir: tempfile::TempDir,
    ports: Ports,
}

impl Harness {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            ports: deterministic_ports().0,
        }
    }

    async fn start(&self, agent: &Arc<ScriptedAgent>) -> UltronCore {
        let core = UltronCore::start(CoreConfig::new(self.dir.path()), self.ports.clone())
            .await
            .unwrap();
        core.chat().register_agent(agent.clone()).await.unwrap();
        core
    }
}

async fn types_for(core: &UltronCore, session: Uuid) -> Vec<String> {
    core.store()
        .list_events_by_correlation(session)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event.event_type)
        .collect()
}

fn tool_turn() -> ScriptedTurn {
    ScriptedTurn::Reply(vec![
        AgentEvent::TextDelta {
            text: "Analisando".into(),
        },
        AgentEvent::ToolStarted {
            call_id: "t1".into(),
            name: "Read".into(),
            input: json!({ "path": "Cargo.toml" }),
        },
        AgentEvent::ToolCompleted {
            call_id: "t1".into(),
            output: json!("[workspace]"),
            is_error: false,
        },
        AgentEvent::TextDelta {
            text: " o projeto.".into(),
        },
        AgentEvent::TurnCompleted,
    ])
}

#[tokio::test]
async fn vertical_4_message_with_scripted_agent_produces_ordered_events_in_sqlite() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(tool_turn());
    let core = h.start(&agent).await;
    let s = core.sessions().create("análise").await.unwrap();

    let outcome = core
        .chat()
        .send(s.id, AGENT, "analise o projeto")
        .await
        .unwrap();

    assert_eq!(outcome.reply, "Analisando o projeto.");
    assert_eq!(
        types_for(&core, s.id).await,
        vec![
            types::SESSION_CREATED,
            types::SESSION_STARTED,
            types::MESSAGE_CREATED,
            types::AGENT_SESSION_CREATED,
            types::AGENT_TEXT_DELTA,
            types::AGENT_TOOL_STARTED,
            types::AGENT_TOOL_COMPLETED,
            types::AGENT_TEXT_DELTA,
            types::MESSAGE_CREATED,
            types::AGENT_TURN_COMPLETED,
        ]
    );

    let messages = core.chat().messages(s.id).await.unwrap();
    let roles: Vec<_> = messages.iter().map(|m| m.role).collect();
    assert_eq!(roles, vec![Role::User, Role::Assistant]);
    assert_eq!(messages[0].content, "analise o projeto");
    assert_eq!(messages[1].content, "Analisando o projeto.");

    assert_eq!(
        agent.received(),
        vec![(
            format!("{AGENT}-1"),
            AgentMessage {
                text: "analise o projeto".into()
            }
        )]
    );
    assert_eq!(agent.created_sessions()[0].ultron_session_id, s.id);
}

#[tokio::test]
async fn agent_events_are_caused_by_the_user_message_and_carry_provider() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(tool_turn());
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();
    core.chat().send(s.id, AGENT, "oi").await.unwrap();

    let events: Vec<_> = core
        .store()
        .list_events_by_correlation(s.id)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event)
        .collect();
    let user = events
        .iter()
        .find(|e| e.event_type == types::MESSAGE_CREATED)
        .unwrap();
    for e in events.iter().filter(|e| e.event_type.starts_with("agent.")) {
        assert_eq!(e.causation_id, Some(user.event_id), "{}", e.event_type);
        assert_eq!(e.payload["provider_id"], AGENT);
    }
    let tool = events
        .iter()
        .find(|e| e.event_type == types::AGENT_TOOL_STARTED)
        .unwrap();
    assert_eq!(tool.payload["name"], "Read");
    assert_eq!(tool.payload["input"]["path"], "Cargo.toml");
}

#[tokio::test]
async fn turn_events_are_published_on_the_bus_in_order() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::text(&["a", "b"]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();
    let mut sub = core.events().subscribe_topic("agent.");

    core.chat().send(s.id, AGENT, "oi").await.unwrap();

    let mut got = Vec::new();
    for _ in 0..4 {
        got.push(sub.recv().await.unwrap().event_type.clone());
    }
    assert_eq!(
        got,
        vec![
            types::AGENT_SESSION_CREATED,
            types::AGENT_TEXT_DELTA,
            types::AGENT_TEXT_DELTA,
            types::AGENT_TURN_COMPLETED
        ]
    );
}

#[tokio::test]
async fn second_message_reuses_the_agent_session() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::text(&["um"]));
    agent.push_turn(ScriptedTurn::text(&["dois"]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    assert_eq!(
        core.chat().send(s.id, AGENT, "1").await.unwrap().reply,
        "um"
    );
    assert_eq!(
        core.chat().send(s.id, AGENT, "2").await.unwrap().reply,
        "dois"
    );
    assert_eq!(agent.created_sessions().len(), 1);
    assert_eq!(core.chat().messages(s.id).await.unwrap().len(), 4);
}

#[tokio::test]
async fn critical_1_agent_dying_mid_turn_interrupts_session_and_next_message_recovers() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::DieAfter(vec![AgentEvent::TextDelta {
        text: "parcial".into(),
    }]));
    agent.push_turn(ScriptedTurn::text(&["de volta"]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    let err = core.chat().send(s.id, AGENT, "1").await.unwrap_err();
    assert!(matches!(err, CoreError::AgentDied { .. }), "{err:?}");

    let session = core.sessions().get(s.id).await.unwrap().unwrap();
    assert_eq!(session.state, SessionState::Interrupted);
    let recorded = types_for(&core, s.id).await;
    assert!(recorded.contains(&types::AGENT_TEXT_DELTA.to_string()));
    assert_eq!(recorded.last().unwrap(), types::SESSION_UPDATED);
    // O que o agente chegou a dizer fica gravado, com o motivo (achado A6).
    let messages = core.chat().messages(s.id).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].role, Role::Assistant);
    assert!(
        messages[1].content.starts_with("parcial"),
        "{:?}",
        messages[1].content
    );
    assert!(messages[1].content.contains(INTERRUPTED_MARKER));

    // A próxima mensagem retoma a sessão e abre uma nova sessão do agente.
    let outcome = core.chat().send(s.id, AGENT, "2").await.unwrap();
    assert_eq!(outcome.reply, "de volta");
    assert_eq!(agent.created_sessions().len(), 2);
    let session = core.sessions().get(s.id).await.unwrap().unwrap();
    assert_eq!(session.state, SessionState::Active);
}

#[tokio::test]
async fn reported_turn_failure_keeps_session_active() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::Reply(vec![AgentEvent::Failed {
        message: "limite de contexto".into(),
    }]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    let err = core.chat().send(s.id, AGENT, "1").await.unwrap_err();
    assert!(
        matches!(&err, CoreError::AgentTurnFailed(m) if m == "limite de contexto"),
        "{err:?}"
    );
    assert_eq!(
        types_for(&core, s.id).await.last().unwrap(),
        types::AGENT_TURN_FAILED
    );
    let session = core.sessions().get(s.id).await.unwrap().unwrap();
    assert_eq!(session.state, SessionState::Active);
}

#[tokio::test]
async fn critical_6_resumable_agent_session_is_resumed_after_core_restart() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT).with_session_resume());
    agent.push_turn(ScriptedTurn::text(&["antes"]));
    agent.push_turn(ScriptedTurn::text(&["depois"]));

    let id = {
        let core = h.start(&agent).await;
        let s = core.sessions().create("x").await.unwrap();
        core.chat().send(s.id, AGENT, "1").await.unwrap();
        s.id
    };

    let core = h.start(&agent).await;
    let outcome = core.chat().send(id, AGENT, "2").await.unwrap();
    assert_eq!(outcome.reply, "depois");
    assert_eq!(agent.created_sessions().len(), 1);
    assert_eq!(agent.resumed(), vec![format!("{AGENT}-1")]);
    assert!(
        types_for(&core, id)
            .await
            .contains(&types::AGENT_SESSION_RESUMED.to_string())
    );
}

#[tokio::test]
async fn non_resumable_agent_gets_new_session_after_core_restart() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::text(&["antes"]));
    agent.push_turn(ScriptedTurn::text(&["depois"]));

    let id = {
        let core = h.start(&agent).await;
        let s = core.sessions().create("x").await.unwrap();
        core.chat().send(s.id, AGENT, "1").await.unwrap();
        s.id
    };

    let core = h.start(&agent).await;
    assert_eq!(
        core.chat().send(id, AGENT, "2").await.unwrap().reply,
        "depois"
    );
    assert_eq!(agent.created_sessions().len(), 2);
    assert!(agent.resumed().is_empty());
}

#[tokio::test]
async fn cancelled_turn_interrupts_session_and_records_the_event() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::Reply(vec![
        AgentEvent::TextDelta {
            text: "parcial".into(),
        },
        AgentEvent::Cancelled,
    ]));
    agent.push_turn(ScriptedTurn::text(&["depois"]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    let err = core.chat().send(s.id, AGENT, "1").await.unwrap_err();
    assert!(
        matches!(err, CoreError::TurnCancelled(id) if id == s.id),
        "{err:?}"
    );
    assert_eq!(
        core.sessions().get(s.id).await.unwrap().unwrap().state,
        SessionState::Interrupted
    );
    let recorded = types_for(&core, s.id).await;
    assert!(recorded.contains(&types::AGENT_TURN_CANCELLED.to_string()));
    let messages = core.chat().messages(s.id).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages[1].content.contains("turno cancelado"));

    // A próxima mensagem retoma a sessão.
    assert_eq!(
        core.chat().send(s.id, AGENT, "2").await.unwrap().reply,
        "depois"
    );
    assert_eq!(
        core.sessions().get(s.id).await.unwrap().unwrap().state,
        SessionState::Active
    );
}

#[tokio::test]
async fn cancel_without_active_turn_is_ok_and_unknown_provider_is_rejected() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    core.chat().cancel(s.id, AGENT).await.unwrap();
    assert!(matches!(
        core.chat().cancel(s.id, "nao-existe").await,
        Err(CoreError::ProviderNotFound(_))
    ));
}

#[tokio::test]
async fn unknown_provider_is_rejected_before_anything_is_written() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();
    let before = core.store().list_events().await.unwrap().len();

    let err = core
        .chat()
        .send(s.id, "nao-existe", "oi")
        .await
        .unwrap_err();
    assert!(matches!(&err, CoreError::ProviderNotFound(p) if p == "nao-existe"));
    assert_eq!(core.store().list_events().await.unwrap().len(), before);
    assert!(core.chat().messages(s.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn closed_session_does_not_accept_messages() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::text(&["x"]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();
    core.sessions().complete(s.id).await.unwrap();

    let err = core.chat().send(s.id, AGENT, "oi").await.unwrap_err();
    assert!(matches!(err, CoreError::SessionClosed(id) if id == s.id));
    assert!(agent.received().is_empty());
}

#[tokio::test]
async fn nfr_006_failing_provider_does_not_bring_down_core() {
    let h = Harness::new();
    let core = UltronCore::start(CoreConfig::new(h.dir.path()), h.ports.clone())
        .await
        .unwrap();
    let broken = Arc::new(ScriptedAgent::new("quebrado").failing_initialize());
    assert!(matches!(
        core.chat().register_agent(broken).await,
        Err(CoreError::Provider { .. })
    ));

    // O Core continua funcional, com outro provedor.
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::text(&["ok"]));
    core.chat().register_agent(agent).await.unwrap();
    let s = core.sessions().create("x").await.unwrap();
    assert_eq!(
        core.chat().send(s.id, AGENT, "oi").await.unwrap().reply,
        "ok"
    );
    assert!(matches!(
        core.chat().send(s.id, "quebrado", "oi").await,
        Err(CoreError::ProviderNotFound(_))
    ));
}

#[tokio::test]
async fn a7_stuck_agent_times_out_cancels_and_keeps_partial_reply() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    // Fala um pouco e nunca termina o turno.
    agent.push_turn(ScriptedTurn::Reply(vec![AgentEvent::TextDelta {
        text: "pensando".into(),
    }]));
    agent.push_turn(ScriptedTurn::text(&["voltei"]));
    let mut config = CoreConfig::new(h.dir.path());
    config.turn_timeout = std::time::Duration::from_millis(200);
    let core = UltronCore::start(config, h.ports.clone()).await.unwrap();
    core.chat().register_agent(agent.clone()).await.unwrap();
    let s = core.sessions().create("x").await.unwrap();

    let err = core.chat().send(s.id, AGENT, "1").await.unwrap_err();
    assert!(
        matches!(err, CoreError::TurnTimedOut { session_id, .. } if session_id == s.id),
        "{err:?}"
    );
    assert_eq!(agent.cancelled().len(), 1, "o agente travado é cancelado");
    assert_eq!(
        core.sessions().get(s.id).await.unwrap().unwrap().state,
        SessionState::Interrupted
    );
    let messages = core.chat().messages(s.id).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert!(messages[1].content.starts_with("pensando"));
    assert!(messages[1].content.contains("tempo limite"));
    assert!(
        types_for(&core, s.id)
            .await
            .contains(&types::AGENT_TURN_FAILED.to_string())
    );

    // A sessão volta a funcionar no turno seguinte.
    assert_eq!(
        core.chat().send(s.id, AGENT, "2").await.unwrap().reply,
        "voltei"
    );
}

#[tokio::test]
async fn a6_reported_failure_keeps_the_partial_reply_in_history() {
    let h = Harness::new();
    let agent = Arc::new(ScriptedAgent::new(AGENT));
    agent.push_turn(ScriptedTurn::Reply(vec![
        AgentEvent::TextDelta {
            text: "metade da resposta".into(),
        },
        AgentEvent::Failed {
            message: "limite de contexto".into(),
        },
    ]));
    let core = h.start(&agent).await;
    let s = core.sessions().create("x").await.unwrap();

    core.chat().send(s.id, AGENT, "1").await.unwrap_err();
    let messages = core.chat().messages(s.id).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].role, Role::Assistant);
    assert!(messages[1].content.starts_with("metade da resposta"));
    assert!(messages[1].content.contains("limite de contexto"));
}
