//! Contrato do adaptador do Claude Code contra o binário `fake-claude`
//! (TDD.md, Fase 2): argumentos, mapeamento de eventos, morte do processo,
//! timeout, saída enorme, cancelamento e retomada de sessão.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use ultron_providers::{
    AgentEvent, AgentEventStream, AgentMessage, AgentProvider, AgentSession, ClaudeCodeConfig,
    ClaudeCodeProvider, ProviderError, ProviderMode, SessionConfig,
};
use ultron_testkit::{FakeClaudeScript, fake_claude_path, read_fake_claude_log};
use uuid::Uuid;

const TIMEOUT: Duration = Duration::from_secs(10);

struct Harness {
    dir: TempDir,
    script: PathBuf,
    log: PathBuf,
}

impl Harness {
    fn new(script: FakeClaudeScript) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = script.write(dir.path()).unwrap();
        let log = dir.path().join("invocations.jsonl");
        Self { dir, script, log }
    }

    fn rewrite(&mut self, script: FakeClaudeScript) {
        self.script = script.write(self.dir.path()).unwrap();
    }

    fn provider(&self) -> ClaudeCodeProvider {
        self.provider_with(|_| {})
    }

    fn provider_with(&self, configure: impl FnOnce(&mut ClaudeCodeConfig)) -> ClaudeCodeProvider {
        let mut config = ClaudeCodeConfig {
            executable: fake_claude_path(),
            env: vec![
                (
                    "ULTRON_FAKE_CLAUDE_SCRIPT".to_owned(),
                    self.script.to_string_lossy().into_owned(),
                ),
                (
                    "ULTRON_FAKE_CLAUDE_LOG".to_owned(),
                    self.log.to_string_lossy().into_owned(),
                ),
            ],
            turn_timeout: TIMEOUT,
            exit_timeout: Duration::from_secs(2),
            ..ClaudeCodeConfig::default()
        };
        configure(&mut config);
        ClaudeCodeProvider::new(config)
    }

    fn invocations(&self) -> Vec<Value> {
        read_fake_claude_log(&self.log)
    }
}

fn config() -> SessionConfig {
    SessionConfig {
        ultron_session_id: Uuid::from_u128(1),
        working_dir: None,
    }
}

fn msg(text: &str) -> AgentMessage {
    AgentMessage {
        text: text.to_owned(),
    }
}

fn argv(invocation: &Value) -> Vec<String> {
    invocation["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_owned())
        .collect()
}

fn delta(text: &str) -> AgentEvent {
    AgentEvent::TextDelta {
        text: text.to_owned(),
    }
}

async fn next(events: &mut AgentEventStream) -> AgentEvent {
    tokio::time::timeout(TIMEOUT, events.recv())
        .await
        .expect("tempo esgotado esperando evento")
        .expect("canal fechou antes do fim do turno")
}

/// Lê até o evento que fecha o turno.
async fn turn_events(events: &mut AgentEventStream) -> Vec<AgentEvent> {
    let mut got = Vec::new();
    loop {
        let event = next(events).await;
        let last = matches!(
            event,
            AgentEvent::TurnCompleted | AgentEvent::Failed { .. } | AgentEvent::Cancelled
        );
        got.push(event);
        if last {
            return got;
        }
    }
}

async fn open(provider: &ClaudeCodeProvider) -> AgentSession {
    provider.create_session(config()).await.unwrap()
}

#[tokio::test]
async fn streams_text_and_passes_the_expected_arguments() {
    let script = FakeClaudeScript::new()
        .init()
        .text_delta("Olá")
        .text_delta(", mundo")
        .assistant_text("Olá, mundo")
        .result("Olá, mundo");
    let h = Harness::new(script);
    let provider = h.provider();
    let mut session = open(&provider).await;

    assert_eq!(provider.id(), "claude-code");
    assert_eq!(provider.mode(), ProviderMode::Managed);
    let capabilities = provider.capabilities().await.unwrap();
    assert!(capabilities.streaming && capabilities.session_resume);

    provider
        .send_message(&session.session_id, msg("analise o projeto"))
        .await
        .unwrap();

    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("Olá"), delta(", mundo"), AgentEvent::TurnCompleted]
    );

    let invocations = h.invocations();
    assert_eq!(invocations.len(), 1);
    let args = argv(&invocations[0]);
    assert_eq!(args.first().map(String::as_str), Some("-p"));
    assert_eq!(args.get(1).map(String::as_str), Some("analise o projeto"));
    for expected in [
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--session-id",
    ] {
        assert!(
            args.iter().any(|arg| arg == expected),
            "falta {expected} em {args:?}"
        );
    }
    assert_eq!(invocations[0]["session_id"], session.session_id);
    assert_eq!(invocations[0]["prompt"], "analise o projeto");
}

#[tokio::test]
async fn hook_settings_are_passed_to_the_cli() {
    let script = FakeClaudeScript::new().init().text_delta("ok").result("ok");
    let h = Harness::new(script);
    let settings = PathBuf::from(r"C:\temp\ultron-hook-settings.json");
    let provider = h.provider_with(|config| {
        config.settings_files.push(settings.clone());
    });
    let mut session = open(&provider).await;

    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("ok"), AgentEvent::TurnCompleted]
    );

    let args = argv(&h.invocations()[0]);
    let position = args.iter().position(|arg| arg == "--settings").unwrap();
    assert_eq!(
        args.get(position + 1).map(String::as_str),
        Some(settings.to_string_lossy().as_ref())
    );
}

#[tokio::test]
async fn unknown_event_types_are_ignored_without_breaking_the_turn() {
    let script = FakeClaudeScript::new()
        .init()
        .unknown("mystery.event")
        .text_delta("ok")
        .result("ok");
    let h = Harness::new(script);
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("ok"), AgentEvent::TurnCompleted]
    );
}

#[tokio::test]
async fn truncated_json_lines_are_ignored() {
    let script = FakeClaudeScript::new()
        .init()
        .raw("{\"type\":\"assistant\",")
        .text_delta("ok")
        .result("ok");
    let h = Harness::new(script);
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("ok"), AgentEvent::TurnCompleted]
    );
}

#[tokio::test]
async fn tool_use_and_tool_result_become_typed_events() {
    let script = FakeClaudeScript::new()
        .init()
        .tool_use("t1", "Read", json!({ "path": "Cargo.toml" }))
        .tool_result("t1", json!("[workspace]"), false)
        .assistant_text("pronto")
        .result("pronto");
    let h = Harness::new(script);
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("leia"))
        .await
        .unwrap();

    assert_eq!(
        turn_events(&mut session.events).await,
        vec![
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
            delta("pronto"),
            AgentEvent::TurnCompleted,
        ]
    );
}

#[tokio::test]
async fn assistant_text_is_used_when_there_are_no_deltas() {
    let script = FakeClaudeScript::new()
        .init()
        .assistant_text("sem streaming")
        .result("sem streaming");
    let h = Harness::new(script);
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("sem streaming"), AgentEvent::TurnCompleted]
    );
}

#[tokio::test]
async fn second_turn_resumes_the_saved_session() {
    let mut h = Harness::new(FakeClaudeScript::new().init().text_delta("um").result("um"));
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("1"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("um"), AgentEvent::TurnCompleted]
    );

    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("dois")
            .result("dois"),
    );
    provider
        .send_message(&session.session_id, msg("2"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("dois"), AgentEvent::TurnCompleted]
    );

    let invocations = h.invocations();
    assert_eq!(invocations.len(), 2);
    let first = argv(&invocations[0]);
    let second = argv(&invocations[1]);
    assert!(first.iter().any(|arg| arg == "--session-id"));
    assert!(!first.iter().any(|arg| arg == "--resume"));
    assert!(second.iter().any(|arg| arg == "--resume"));
    assert!(!second.iter().any(|arg| arg == "--session-id"));
    assert_eq!(invocations[1]["resume"], session.session_id);
}

#[tokio::test]
async fn unexpected_exit_closes_the_channel_and_allows_resume() {
    let mut h = Harness::new(FakeClaudeScript::new().init().text_delta("parcial").exit(3));
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("1"))
        .await
        .unwrap();

    assert_eq!(next(&mut session.events).await, delta("parcial"));
    let closed = tokio::time::timeout(TIMEOUT, session.events.recv()).await;
    assert!(
        matches!(closed, Ok(None)),
        "esperava canal fechado: {closed:?}"
    );

    // O processo morreu: a sessão some e o próximo envio direto é rejeitado.
    assert_eq!(
        provider
            .send_message(&session.session_id, msg("2"))
            .await
            .unwrap_err(),
        ProviderError::SessionNotFound(session.session_id.clone())
    );

    // O Core retoma pelo id salvo e o turno volta a funcionar.
    let mut resumed = provider.resume(&session.session_id).await.unwrap();
    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("de volta")
            .result("de volta"),
    );
    provider
        .send_message(&resumed.session_id, msg("2"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut resumed.events).await,
        vec![delta("de volta"), AgentEvent::TurnCompleted]
    );
    let invocations = h.invocations();
    assert_eq!(invocations[1]["resume"], session.session_id);
}

#[tokio::test]
async fn silence_becomes_a_controlled_failure() {
    let script = FakeClaudeScript::new().init().text_delta("parcial").hang();
    let h = Harness::new(script);
    let provider = h.provider_with(|config| config.turn_timeout = Duration::from_millis(500));
    let mut session = open(&provider).await;

    let started = Instant::now();
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    let events = turn_events(&mut session.events).await;
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], delta("parcial"));
    assert!(
        matches!(&events[1], AgentEvent::Failed { message } if message.contains("sem fim de turno")),
        "{events:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn huge_output_is_a_controlled_failure() {
    let script = FakeClaudeScript::new().init().huge(4096).result("nunca");
    let h = Harness::new(script);
    let provider = h.provider_with(|config| config.max_line_bytes = 512);
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    let events = turn_events(&mut session.events).await;
    assert!(
        matches!(&events[0], AgentEvent::Failed { message } if message.contains("linha maior")),
        "{events:?}"
    );
}

#[tokio::test]
async fn stderr_is_reported_in_controlled_failures() {
    let script = FakeClaudeScript::new()
        .init()
        .stderr("falha do runtime")
        .hang();
    let h = Harness::new(script);
    let provider = h.provider_with(|config| config.turn_timeout = Duration::from_millis(500));
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("oi"))
        .await
        .unwrap();
    let events = turn_events(&mut session.events).await;
    assert!(
        matches!(&events[0], AgentEvent::Failed { message } if message.contains("falha do runtime")),
        "{events:?}"
    );
}

#[tokio::test]
async fn cancel_emits_cancelled_and_frees_the_session() {
    let mut h = Harness::new(FakeClaudeScript::new().init().hang());
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("demorado"))
        .await
        .unwrap();

    provider.cancel(&session.session_id).await.unwrap();
    assert_eq!(next(&mut session.events).await, AgentEvent::Cancelled);
    let closed = tokio::time::timeout(TIMEOUT, session.events.recv()).await;
    assert!(
        matches!(closed, Ok(None)),
        "esperava canal fechado: {closed:?}"
    );

    // O processo foi encerrado; a sessão pode ser retomada.
    let mut resumed = provider.resume(&session.session_id).await.unwrap();
    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("novo")
            .result("novo"),
    );
    provider
        .send_message(&resumed.session_id, msg("de novo"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut resumed.events).await,
        vec![delta("novo"), AgentEvent::TurnCompleted]
    );
}

#[tokio::test]
async fn idle_cancel_does_not_kill_the_next_turn() {
    let mut h = Harness::new(FakeClaudeScript::new().init().text_delta("um").result("um"));
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("1"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("um"), AgentEvent::TurnCompleted]
    );

    provider.cancel(&session.session_id).await.unwrap();

    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("dois")
            .result("dois"),
    );
    provider
        .send_message(&session.session_id, msg("2"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("dois"), AgentEvent::TurnCompleted]
    );
}

#[tokio::test]
async fn error_result_is_reported_without_killing_the_session() {
    let mut h = Harness::new(
        FakeClaudeScript::new()
            .init()
            .error_result("limite de contexto"),
    );
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("1"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![AgentEvent::Failed {
            message: "limite de contexto".into()
        }]
    );

    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("depois")
            .result("depois"),
    );
    provider
        .send_message(&session.session_id, msg("2"))
        .await
        .unwrap();
    assert_eq!(
        turn_events(&mut session.events).await,
        vec![delta("depois"), AgentEvent::TurnCompleted]
    );
    assert_eq!(h.invocations()[1]["resume"], session.session_id);
}

#[tokio::test]
async fn a_second_send_while_busy_is_a_protocol_error() {
    let h = Harness::new(FakeClaudeScript::new().init().hang());
    let provider = h.provider();
    let mut session = open(&provider).await;
    provider
        .send_message(&session.session_id, msg("1"))
        .await
        .unwrap();
    let err = provider
        .send_message(&session.session_id, msg("2"))
        .await
        .unwrap_err();
    assert!(matches!(err, ProviderError::Protocol(_)), "{err:?}");

    provider.cancel(&session.session_id).await.unwrap();
    let _ = turn_events(&mut session.events).await;
}

#[tokio::test]
async fn unknown_session_is_rejected() {
    let h = Harness::new(FakeClaudeScript::new().result("x"));
    let provider = h.provider();
    let err = provider
        .send_message("nao-existe", msg("oi"))
        .await
        .unwrap_err();
    assert_eq!(err, ProviderError::SessionNotFound("nao-existe".into()));
    assert_eq!(
        provider.cancel("nao-existe").await.unwrap_err(),
        ProviderError::SessionNotFound("nao-existe".into())
    );
}

#[tokio::test]
async fn session_ids_are_unique_and_not_the_ultron_session() {
    let h = Harness::new(FakeClaudeScript::new().result("x"));
    let provider = h.provider();
    let first = open(&provider).await;
    let second = open(&provider).await;
    assert_ne!(first.session_id, second.session_id);
    assert_ne!(first.session_id, Uuid::from_u128(1).to_string());
}
