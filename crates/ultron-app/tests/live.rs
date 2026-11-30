//! Testes com modelo de verdade. Não rodam na suíte normal (precisam de rede
//! e credenciais); rode de propósito:
//!
//! ```sh
//! # Motor Nativo contra a API da Anthropic (lê ANTHROPIC_API_KEY)
//! ANTHROPIC_API_KEY=... cargo test -p ultron-app --test live native -- --ignored --nocapture
//! # Motor Nativo contra o Ollama local
//! ULTRON_NATIVE_API=ollama ULTRON_NATIVE_MODEL=qwen3 \
//!   cargo test -p ultron-app --test live native -- --ignored --nocapture
//! # Claude Code de verdade (CLI `claude` logado) com o hook do Ultron
//! cargo build -p ultron-security --bin ultron-hook
//! cargo test -p ultron-app --test live claude -- --ignored --nocapture
//! ```
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use ultron_app::{AppConfig, NATIVE_ID, UltronApp};
use ultron_events::types;

fn project_with_marker(dir: &Path) -> std::path::PathBuf {
    let project = dir.join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("SEGREDO.txt"),
        "A palavra combinada é: abacaxi-azul-42\n",
    )
    .unwrap();
    project
}

#[tokio::test]
#[ignore = "chama um modelo de verdade (ANTHROPIC_API_KEY ou ULTRON_NATIVE_API)"]
async fn native_real_model_reads_a_file_with_a_tool_and_answers() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_marker(dir.path());
    let mut config = AppConfig {
        project_root: Some(project.clone()),
        ..AppConfig::default()
    };
    config.claude.enabled = false;
    config.apply_env(|k| std::env::var(k).ok());
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let native = app
        .status()
        .providers
        .into_iter()
        .find(|p| p.id == NATIVE_ID)
        .unwrap();
    assert!(native.available, "Nativo indisponível: {}", native.detail);

    let mut events = app.subscribe();
    let session = app.create_session("ao vivo").await.unwrap();
    let turn = app
        .send(
            session.id,
            NATIVE_ID,
            "Use a ferramenta read_file para ler SEGREDO.txt e me diga só a palavra combinada.",
        )
        .await
        .unwrap();
    println!("resposta: {}", turn.reply);
    assert!(turn.reply.contains("abacaxi-azul-42"), "{}", turn.reply);

    let mut used_tool = false;
    while let Ok(Ok(e)) =
        tokio::time::timeout(std::time::Duration::from_millis(50), events.recv()).await
    {
        if e.event_type == types::AGENT_TOOL_STARTED
            && e.payload.get("name").and_then(|v| v.as_str()) == Some("read_file")
        {
            used_tool = true;
        }
    }
    assert!(used_tool, "o modelo deveria ter usado read_file");
}

#[tokio::test]
#[ignore = "usa o CLI `claude` de verdade, logado"]
async fn claude_code_real_cli_answers_inside_the_project_with_ultron_hook() {
    let dir = tempfile::tempdir().unwrap();
    let project = project_with_marker(dir.path());
    let mut config = AppConfig {
        project_root: Some(project),
        ..AppConfig::default()
    };
    config.apply_env(|k| std::env::var(k).ok());
    let hook = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/ultron-hook");
    if hook.is_file() {
        config.claude.hook_executable = Some(hook);
    }
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, &data).await.unwrap();
    let claude = app
        .status()
        .providers
        .into_iter()
        .find(|p| p.id == "claude-code")
        .unwrap();
    assert!(
        claude.available,
        "Claude Code indisponível: {}",
        claude.detail
    );

    let session = app.create_session("ao vivo").await.unwrap();
    let turn = app
        .send(
            session.id,
            "claude-code",
            "Leia o arquivo SEGREDO.txt desta pasta e responda só com a palavra combinada.",
        )
        .await
        .unwrap();
    println!("resposta: {}", turn.reply);
    assert!(turn.reply.contains("abacaxi-azul-42"), "{}", turn.reply);
    // O hook do Ultron decidiu o Read e auditou na sessão certa.
    let audit = std::fs::read_to_string(data.join("policy-audit.jsonl")).unwrap_or_default();
    println!("auditoria do hook:\n{audit}");
    assert!(audit.contains(&session.id.to_string()));
}
