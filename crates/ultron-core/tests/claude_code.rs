//! Aceitação da Fase 2 (TDD.md): conversa completa com o `fake-claude`,
//! eventos no SQLite, retomada após reinício do Core e cancelamento.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;
use ultron_core::{CoreConfig, CoreError, Ports, SessionState, UltronCore};
use ultron_events::types;
use ultron_providers::{CLAUDE_CODE_ID, ClaudeCodeConfig, ClaudeCodeProvider};
use ultron_testkit::{
    FakeClaudeScript, ScriptedLlm, deterministic_ports, fake_claude_path, read_fake_claude_log,
    ultron_hook_path,
};
use uuid::Uuid;

struct Harness {
    dir: TempDir,
    ports: Ports,
    script: PathBuf,
    log: PathBuf,
}

impl Harness {
    fn new(script: FakeClaudeScript) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let script = script.write(dir.path()).unwrap();
        let log = dir.path().join("invocations.jsonl");
        Self {
            dir,
            ports: deterministic_ports().0,
            script,
            log,
        }
    }

    fn rewrite(&mut self, script: FakeClaudeScript) {
        self.script = script.write(self.dir.path()).unwrap();
    }

    fn provider(&self) -> Arc<ClaudeCodeProvider> {
        self.provider_with_settings(Vec::new())
    }

    fn provider_with_settings(&self, settings_files: Vec<PathBuf>) -> Arc<ClaudeCodeProvider> {
        Arc::new(ClaudeCodeProvider::new(ClaudeCodeConfig {
            executable: fake_claude_path(),
            settings_files,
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
            turn_timeout: Duration::from_secs(10),
            exit_timeout: Duration::from_secs(2),
            ..ClaudeCodeConfig::default()
        }))
    }

    async fn start(&self, provider: &Arc<ClaudeCodeProvider>) -> UltronCore {
        let core = UltronCore::start(CoreConfig::new(self.dir.path()), self.ports.clone())
            .await
            .unwrap();
        core.chat().register_agent(provider.clone()).await.unwrap();
        core
    }

    fn invocations(&self) -> Vec<Value> {
        read_fake_claude_log(&self.log)
    }
}

async fn types_for(core: &UltronCore, session: Uuid) -> Vec<String> {
    core.store()
        .list_events_by_correlation(session)
        .await
        .unwrap()
        .into_iter()
        .map(|event| event.event.event_type)
        .collect()
}

async fn wait_for_invocation(log: &Path) {
    for _ in 0..250 {
        if !read_fake_claude_log(log).is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("fake-claude não foi iniciado");
}

fn analysis_turn() -> FakeClaudeScript {
    FakeClaudeScript::new()
        .init()
        .text_delta("Analisando")
        .tool_use("t1", "Read", serde_json::json!({ "path": "Cargo.toml" }))
        .tool_result("t1", serde_json::json!("[workspace]"), false)
        .text_delta(" o projeto.")
        .assistant_text("Analisando o projeto.")
        .result("Analisando o projeto.")
}

#[tokio::test]
async fn end_to_end_conversation_with_fake_claude_is_persisted_and_resumed() {
    let mut h = Harness::new(analysis_turn());
    let provider = h.provider();

    let session_id = {
        let core = h.start(&provider).await;
        let session = core.sessions().create("análise").await.unwrap();
        let outcome = core
            .chat()
            .send(session.id, CLAUDE_CODE_ID, "analise o projeto")
            .await
            .unwrap();
        assert_eq!(outcome.reply, "Analisando o projeto.");

        let recorded = types_for(&core, session.id).await;
        for expected in [
            types::MESSAGE_CREATED,
            types::AGENT_SESSION_CREATED,
            types::AGENT_TEXT_DELTA,
            types::AGENT_TOOL_STARTED,
            types::AGENT_TOOL_COMPLETED,
            types::AGENT_TURN_COMPLETED,
        ] {
            assert!(
                recorded.iter().any(|kind| kind == expected),
                "falta {expected}: {recorded:?}"
            );
        }

        let messages = core.chat().messages(session.id).await.unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1].content, "Analisando o projeto.");

        let saved = core
            .store()
            .get_agent_session(session.id, CLAUDE_CODE_ID)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            Some(saved.provider_session_id),
            h.invocations()[0]["session_id"].as_str().map(str::to_owned)
        );
        session.id
    };

    // Reinício do Core: a sessão do agente é retomada pelo id salvo.
    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("Depois do reinício.")
            .result("Depois do reinício."),
    );
    let core = h.start(&provider).await;
    let outcome = core
        .chat()
        .send(session_id, CLAUDE_CODE_ID, "e agora?")
        .await
        .unwrap();
    assert_eq!(outcome.reply, "Depois do reinício.");

    let recorded = types_for(&core, session_id).await;
    assert!(recorded.contains(&types::AGENT_SESSION_RESUMED.to_string()));

    let invocations = h.invocations();
    assert_eq!(invocations.len(), 2);
    let first_id = invocations[0]["session_id"].as_str().unwrap();
    assert_eq!(invocations[1]["resume"].as_str(), Some(first_id));
    assert_eq!(invocations[1]["prompt"], "e agora?");
}

#[tokio::test]
async fn cancelling_a_live_turn_interrupts_the_session_and_keeps_the_core_usable() {
    let mut h = Harness::new(FakeClaudeScript::new().init().hang());
    let provider = h.provider();
    let core = h.start(&provider).await;
    let session = core.sessions().create("longa").await.unwrap();
    let session_id = session.id;

    let chat = core.chat().clone();
    let task = tokio::spawn(async move { chat.send(session_id, CLAUDE_CODE_ID, "demorado").await });
    wait_for_invocation(&h.log).await;

    core.chat()
        .cancel(session.id, CLAUDE_CODE_ID)
        .await
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(10), task)
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(result, Err(CoreError::TurnCancelled(id)) if id == session.id),
        "{result:?}"
    );
    assert_eq!(
        core.sessions()
            .get(session.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        SessionState::Interrupted
    );
    assert!(
        types_for(&core, session.id)
            .await
            .contains(&types::AGENT_TURN_CANCELLED.to_string())
    );

    // O Core segue funcional: a próxima mensagem retoma a sessão.
    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .text_delta("recuperado")
            .result("recuperado"),
    );
    let outcome = core
        .chat()
        .send(session.id, CLAUDE_CODE_ID, "continue")
        .await
        .unwrap();
    assert_eq!(outcome.reply, "recuperado");
    assert_eq!(
        core.sessions()
            .get(session.id)
            .await
            .unwrap()
            .unwrap()
            .state,
        SessionState::Active
    );
}

fn write_hook_settings(
    dir: &Path,
    policy: &Path,
    audit: &Path,
    session_id: Uuid,
    root: &Path,
    extra_hook_args: &[&str],
) -> PathBuf {
    let mut args = vec![
        "pretooluse".to_owned(),
        "--policy".to_owned(),
        policy.to_string_lossy().into_owned(),
        "--audit".to_owned(),
        audit.to_string_lossy().into_owned(),
        "--session".to_owned(),
        session_id.to_string(),
        "--root".to_owned(),
        root.to_string_lossy().into_owned(),
    ];
    args.extend(extra_hook_args.iter().map(|s| (*s).to_owned()));

    let settings = json!({
        "hooks": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "command",
                    "command": ultron_hook_path().to_string_lossy(),
                    "args": args,
                }]
            }]
        }
    });
    let path = dir.join("hook-settings.json");
    fs::write(&path, serde_json::to_string_pretty(&settings).unwrap()).unwrap();
    path
}

#[tokio::test]
async fn vertical_7_denied_tool_by_hook_does_not_execute_and_allowed_tool_does() {
    let h = Harness::new(FakeClaudeScript::new());
    let workspace = h.dir.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let read_marker = h.dir.path().join("read.marker");
    let bash_marker = h.dir.path().join("bash.marker");

    let policy = h.dir.path().join("policy.json");
    fs::write(
        &policy,
        serde_json::to_string_pretty(&json!({
            "profile": "assisted",
            "rules": [
                { "tool": "Read", "risk": "L1", "external_effect": false }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let audit = h.dir.path().join("audit.jsonl");

    let mut h = h;
    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .pretooluse(
                "call_read",
                "Read",
                json!({ "file_path": "README.md" }),
                Some(&read_marker),
                None,
            )
            .pretooluse(
                "call_bash",
                "Bash",
                json!({ "command": "rm -rf /" }),
                Some(&bash_marker),
                None,
            )
            .text_delta("concluído")
            .result("concluído"),
    );

    let settings = write_hook_settings(
        h.dir.path(),
        &policy,
        &audit,
        Uuid::from_u128(1),
        &workspace,
        &[],
    );
    let provider = h.provider_with_settings(vec![settings]);
    let core = h.start(&provider).await;
    let session = core.sessions().create("hook").await.unwrap();

    let outcome = core
        .chat()
        .send(session.id, CLAUDE_CODE_ID, "execute as tools")
        .await
        .unwrap();
    assert_eq!(outcome.reply, "concluído");

    // Tool permitida executou; tool negada pelo hook NUNCA executou.
    assert!(
        read_marker.is_file(),
        "tool permitida deveria ter executado"
    );
    assert!(
        !bash_marker.exists(),
        "tool negada pelo hook não pode executar"
    );

    let events = core
        .store()
        .list_events_by_correlation(session.id)
        .await
        .unwrap();
    let results: Vec<&Value> = events
        .iter()
        .filter(|e| e.event.event_type == types::AGENT_TOOL_COMPLETED)
        .map(|e| &e.event.payload)
        .collect();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["call_id"], "call_read");
    assert_eq!(results[0]["is_error"], false);
    assert_eq!(results[1]["call_id"], "call_bash");
    assert_eq!(results[1]["is_error"], true);
    assert_eq!(results[1]["output"], "sem regra aplicável");

    let audit_entries: Vec<Value> = fs::read_to_string(&audit)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(audit_entries.len(), 2);
    assert_eq!(audit_entries[0]["decision"], "allow");
    assert_eq!(audit_entries[1]["decision"], "deny");
}

#[tokio::test]
async fn hook_timeout_denies_tool_execution() {
    let mut h = Harness::new(FakeClaudeScript::new());
    let workspace = h.dir.path().join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let read_marker = h.dir.path().join("read-timeout.marker");

    let policy = h.dir.path().join("policy.json");
    fs::write(
        &policy,
        serde_json::to_string_pretty(&json!({
            "profile": "assisted",
            "rules": [
                { "tool": "Read", "risk": "L1", "external_effect": false }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let audit = h.dir.path().join("audit.jsonl");

    h.rewrite(
        FakeClaudeScript::new()
            .init()
            .pretooluse(
                "call_read",
                "Read",
                json!({ "file_path": "README.md" }),
                Some(&read_marker),
                None,
            )
            .text_delta("bloqueado")
            .result("bloqueado"),
    );

    let settings = write_hook_settings(
        h.dir.path(),
        &policy,
        &audit,
        Uuid::from_u128(2),
        &workspace,
        &["--timeout-ms", "0"],
    );
    let provider = h.provider_with_settings(vec![settings]);
    let core = h.start(&provider).await;
    let session = core.sessions().create("hook-timeout").await.unwrap();

    core.chat()
        .send(session.id, CLAUDE_CODE_ID, "tente ler")
        .await
        .unwrap();

    assert!(
        !read_marker.exists(),
        "tool com hook estourando prazo não pode executar"
    );
    let events = core
        .store()
        .list_events_by_correlation(session.id)
        .await
        .unwrap();
    let result = events
        .iter()
        .find(|e| e.event.event_type == types::AGENT_TOOL_COMPLETED)
        .unwrap();
    assert_eq!(result.event.payload["is_error"], true);
    assert_eq!(result.event.payload["output"], "prazo esgotado");
}

#[tokio::test]
async fn claude_code_mode_never_invokes_llm_provider() {
    let h = Harness::new(
        FakeClaudeScript::new()
            .init()
            .text_delta("resposta direta do agente")
            .result("resposta direta do agente"),
    );
    let provider = h.provider();
    let core = h.start(&provider).await;
    let llm = Arc::new(ScriptedLlm::forbid_calls("anthropic"));
    core.chat().register_llm(llm.clone());

    let session = core.sessions().create("camada-fina").await.unwrap();
    let outcome = core
        .chat()
        .send(session.id, CLAUDE_CODE_ID, "olá")
        .await
        .unwrap();

    assert_eq!(outcome.reply, "resposta direta do agente");
    assert_eq!(
        llm.call_count(),
        0,
        "modo Claude Code não pode invocar LlmProvider"
    );
}
