//! Controles do sistema e desfazer: área de transferência, volume, energia,
//! lixeira e a volta de arquivos que o Ultron mudou.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use serde_json::{Value, json};
use ultron_app::tools::{
    AppTools, CLIPBOARD_READ, CLIPBOARD_WRITE, OPEN_FOLDER, POWER, SET_VOLUME, TRASH_FILE,
    UNDO_LAST_CHANGE, WRITE_FILE, default_tool_rules,
};
use ultron_core::{ToolExecution, ToolOutput, ToolRuntime};
use ultron_desktop::FakeSystemControl;
use ultron_security::{
    AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest, ToolCall,
};
use ultron_testkit::RecordingAudit;
use uuid::Uuid;

async fn call(tools: &AppTools, tool: &str, input: Value) -> ToolOutput {
    tools
        .run(ToolExecution {
            correlation_id: Uuid::new_v4(),
            call_id: String::from("c1"),
            call_hash: String::from("h"),
            tool: tool.to_owned(),
            input,
        })
        .await
}

fn setup() -> (tempfile::TempDir, AppTools, Arc<FakeSystemControl>) {
    let dir = tempfile::tempdir().unwrap();
    let system = Arc::new(FakeSystemControl::new());
    let tools = AppTools::new(dir.path()).with_system(system.clone());
    (dir, tools, system)
}

#[tokio::test]
async fn area_de_transferencia_ida_e_volta() {
    let (_dir, tools, _) = setup();
    let out = call(&tools, CLIPBOARD_WRITE, json!({ "text": "olá" })).await;
    assert!(!out.is_error, "{}", out.content);
    let out = call(&tools, CLIPBOARD_READ, json!({})).await;
    assert_eq!(out.content, "olá");
}

#[tokio::test]
async fn volume_valida_a_faixa() {
    let (_dir, tools, system) = setup();
    let out = call(&tools, SET_VOLUME, json!({ "level": 30 })).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        call(&tools, SET_VOLUME, json!({ "level": 300 }))
            .await
            .is_error
    );
    assert!(call(&tools, SET_VOLUME, json!({})).await.is_error);
    assert_eq!(system.calls(), ["volume:Some(30):None"]);
}

#[tokio::test]
async fn energia_so_com_acao_conhecida() {
    let (_dir, tools, system) = setup();
    assert!(
        call(&tools, POWER, json!({ "action": "formatar" }))
            .await
            .is_error
    );
    let out = call(&tools, POWER, json!({ "action": "restart" })).await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(system.calls(), ["power:reiniciar"]);
}

#[tokio::test]
async fn lixeira_dentro_das_pastas_liberadas_e_nunca_a_raiz() {
    let (dir, tools, _) = setup();
    std::fs::write(dir.path().join("velho.txt"), "x").unwrap();
    let out = call(&tools, TRASH_FILE, json!({ "path": "velho.txt" })).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(!dir.path().join("velho.txt").exists());
    // A pasta liberada inteira, não.
    assert!(
        call(&tools, TRASH_FILE, json!({ "path": "." }))
            .await
            .is_error
    );
    // Fora das pastas liberadas, não.
    let out = call(&tools, TRASH_FILE, json!({ "path": "../fora.txt" })).await;
    assert!(out.is_error);
    let out = call(&tools, OPEN_FOLDER, json!({ "path": "/" })).await;
    assert!(out.is_error, "{}", out.content);
}

#[tokio::test]
async fn desfazer_volta_o_conteudo_e_apaga_o_que_era_novo() {
    let (dir, tools, _) = setup();
    let file = dir.path().join("nota.txt");
    std::fs::write(&file, "original").unwrap();
    call(
        &tools,
        WRITE_FILE,
        json!({ "path": "nota.txt", "content": "mudado" }),
    )
    .await;
    call(
        &tools,
        WRITE_FILE,
        json!({ "path": "novo.txt", "content": "oi" }),
    )
    .await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "mudado");

    let out = call(&tools, UNDO_LAST_CHANGE, json!({})).await;
    assert!(out.content.contains("removido"), "{}", out.content);
    assert!(!dir.path().join("novo.txt").exists());

    let out = call(&tools, UNDO_LAST_CHANGE, json!({})).await;
    assert!(out.content.contains("restaurado"), "{}", out.content);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");

    assert!(call(&tools, UNDO_LAST_CHANGE, json!({})).await.is_error);
}

#[test]
fn desligar_sempre_pede_aprovacao_ate_no_sandbox() {
    let decide = |profile, tool: &str| {
        let mut policy = PolicyEngine::new(
            PolicyConfig {
                profile,
                rules: default_tool_rules(),
            },
            RecordingAudit::new(),
        );
        let request = PolicyRequest::parse(ToolCall {
            session_id: Uuid::new_v4(),
            provider_id: String::from("native"),
            project: String::from("p"),
            tool: tool.to_owned(),
            input: json!({ "action": "shutdown" }),
            root: std::env::temp_dir(),
        })
        .unwrap();
        policy.decide(&request, chrono::Utc::now())
    };
    assert!(matches!(
        decide(AutonomyProfile::AutonomousSandbox, POWER),
        PolicyDecision::RequireApproval { .. }
    ));
    assert!(matches!(
        decide(AutonomyProfile::Assisted, SET_VOLUME),
        PolicyDecision::Allow { .. }
    ));
    assert!(matches!(
        decide(AutonomyProfile::Observer, CLIPBOARD_READ),
        PolicyDecision::Deny { .. }
    ));
}
