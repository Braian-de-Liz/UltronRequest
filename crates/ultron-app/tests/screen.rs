//! Visão de tela: a captura chega ao modelo como imagem e o clique aceita as
//! coordenadas da imagem reduzida.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use serde_json::{Value, json};
use ultron_app::tools::{AppTools, CLICK_ELEMENT, SCREENSHOT, default_tool_rules};
use ultron_core::{ToolExecution, ToolOutput, ToolRuntime};
use ultron_desktop::FakeOsOperator;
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

fn setup() -> (AppTools, Arc<FakeOsOperator>) {
    let os = Arc::new(FakeOsOperator::new());
    os.add_window("w1", "Bloco de Notas", &["Salvar"]);
    let dir = std::env::temp_dir();
    (AppTools::new(dir).with_os(os.clone()), os)
}

#[tokio::test]
async fn captura_da_tela_vem_como_png_para_o_modelo() {
    let (tools, _) = setup();
    let out = call(&tools, SCREENSHOT, json!({})).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("tela inteira"));
    assert_eq!(out.images.len(), 1);
    assert_eq!(out.images[0].media_type, "image/png");
    // Assinatura do PNG (\x89PNG) em base64.
    assert!(out.images[0].data.starts_with("iVBORw0KGgo"));
}

#[tokio::test]
async fn clique_usa_coordenadas_da_captura_reduzida() {
    let (tools, os) = setup();
    // A janela falsa tem 3000x1500: a imagem sai com 1516x758 (escala ~1,98).
    let out = call(&tools, SCREENSHOT, json!({ "window": "Bloco" })).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content.contains("área real 3000x1500"),
        "{}",
        out.content
    );

    let out = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "Bloco de Notas", "element": "758,379" }),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    // O centro da imagem vira o centro da janela real.
    assert_eq!(os.clicked(), vec![("w1".to_owned(), "1500,750".to_owned())]);

    // Nome de botão continua indo direto.
    let out = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "w1", "element": "Salvar" }),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
}

#[tokio::test]
async fn sem_captura_as_coordenadas_sao_da_janela() {
    let (tools, os) = setup();
    let out = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "w1", "element": "10,20" }),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert_eq!(os.clicked(), vec![("w1".to_owned(), "10,20".to_owned())]);
}

#[test]
fn captura_e_l1_observador_nega_assistido_permite() {
    let decide = |profile| {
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
            tool: SCREENSHOT.to_owned(),
            input: json!({}),
            root: std::env::temp_dir(),
        })
        .unwrap();
        policy.decide(&request, chrono::Utc::now())
    };
    assert!(matches!(
        decide(AutonomyProfile::Assisted),
        PolicyDecision::Allow { .. }
    ));
    assert!(matches!(
        decide(AutonomyProfile::Observer),
        PolicyDecision::Deny { .. }
    ));
}
