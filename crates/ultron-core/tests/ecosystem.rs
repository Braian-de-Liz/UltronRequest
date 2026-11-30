//! Testes da Fase 5 — Observação de processos e ingestão de hooks (TDD.md, linhas 179–186).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use tempfile::TempDir;
use ultron_core::{CoreConfig, HookEvent, HookIngestor, ProcessObserver, UltronCore};
use ultron_events::types;
use ultron_testkit::{FakeClaudeScript, deterministic_ports, fake_claude_path};

#[tokio::test]
async fn process_observer_emits_started_and_exited_events_for_real_child() {
    let dir = TempDir::new().unwrap();
    let script = FakeClaudeScript::new()
        .result("ok")
        .write(dir.path())
        .unwrap();
    let (ports, _clock) = deterministic_ports();
    let core = UltronCore::start(CoreConfig::new(dir.path()), ports)
        .await
        .unwrap();
    let session = core.sessions().create("proc-obs").await.unwrap();

    let mut sub = core.events().subscribe();
    let observer = ProcessObserver::new(core.clone());

    let child = tokio::process::Command::new(fake_claude_path())
        .env("ULTRON_FAKE_CLAUDE_SCRIPT", &script)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();

    let exit_code = observer
        .observe_child(session.id, "claude-code", "fake-claude", child)
        .await
        .unwrap();
    assert_eq!(exit_code, Some(0));

    let events = core
        .store()
        .list_events_by_correlation(session.id)
        .await
        .unwrap();
    let proc_types: Vec<&str> = events
        .iter()
        .map(|e| e.event.event_type.as_str())
        .filter(|t| *t == types::AGENT_PROCESS_STARTED || *t == types::AGENT_PROCESS_EXITED)
        .collect();
    assert_eq!(
        proc_types,
        vec![types::AGENT_PROCESS_STARTED, types::AGENT_PROCESS_EXITED]
    );

    // Também chegam no EventBus na mesma ordem
    let first = sub.recv().await.unwrap();
    let second = sub.recv().await.unwrap();
    assert_eq!(first.event_type, types::AGENT_PROCESS_STARTED);
    assert_eq!(second.event_type, types::AGENT_PROCESS_EXITED);
    assert_eq!(second.payload["exit_code"], 0);
}

#[tokio::test]
async fn hook_ingestor_converts_each_hook_type_and_discards_malformed_payloads() {
    let dir = TempDir::new().unwrap();
    let (ports, _clock) = deterministic_ports();
    let core = UltronCore::start(CoreConfig::new(dir.path()), ports)
        .await
        .unwrap();
    let session = core.sessions().create("hooks").await.unwrap();
    let ingestor = HookIngestor::new(core.clone());

    let valid_payloads = [
        (
            json!({ "hook_event_name": "PreToolUse", "tool_name": "Read", "tool_input": { "file_path": "a.rs" } }),
            types::HOOK_PRE_TOOL_USE,
        ),
        (
            json!({ "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_response": { "ok": true } }),
            types::HOOK_POST_TOOL_USE,
        ),
        (
            json!({ "hook_event_name": "SessionStart", "source": "startup" }),
            types::HOOK_SESSION_START,
        ),
        (
            json!({ "hook_event_name": "SessionEnd", "reason": "exit" }),
            types::HOOK_SESSION_END,
        ),
        (
            json!({ "hook_event_name": "Notification", "message": "aguardando aprovação" }),
            types::HOOK_NOTIFICATION,
        ),
        (
            json!({ "hook_event_name": "Stop", "stop_hook_active": true }),
            types::HOOK_STOP,
        ),
    ];

    for (payload, expected_type) in valid_payloads {
        let parsed = ingestor
            .ingest_raw(session.id, "claude-code", &payload.to_string())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(parsed.event_type(), expected_type);
        if expected_type == types::HOOK_PRE_TOOL_USE {
            assert!(
                matches!(parsed, HookEvent::PreToolUse { tool_name, .. } if tool_name == "Read")
            );
        }
    }

    // Payloads malformados ou desconhecidos são descartados sem erro e sem poluir o SQLite
    for malformed in [
        "{ json quebrado",
        "{}",
        "{\"hook_event_name\": \"Desconhecido\"}",
        "{\"hook_event_name\": \"PreToolUse\"}",
        "{\"hook_event_name\": \"Notification\"}",
    ] {
        let res = ingestor
            .ingest_raw(session.id, "claude-code", malformed)
            .await
            .unwrap();
        assert!(
            res.is_none(),
            "payload malformado deveria ser descartado: {malformed}"
        );
    }

    let hook_events: Vec<String> = core
        .store()
        .list_events_by_correlation(session.id)
        .await
        .unwrap()
        .into_iter()
        .filter(|e| e.event.event_type.starts_with("hook."))
        .map(|e| e.event.event_type)
        .collect();
    assert_eq!(
        hook_events,
        vec![
            types::HOOK_PRE_TOOL_USE,
            types::HOOK_POST_TOOL_USE,
            types::HOOK_SESSION_START,
            types::HOOK_SESSION_END,
            types::HOOK_NOTIFICATION,
            types::HOOK_STOP,
        ]
    );
}
