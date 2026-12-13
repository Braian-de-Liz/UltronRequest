//! Parada de emergência: enquanto ligada, as ferramentas que agem no
//! computador não executam; as de leitura continuam.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use ultron_app::tools::{AppTools, CLICK_ELEMENT, LIST_WINDOWS, TYPE_TEXT};
use ultron_core::{ToolExecution, ToolOutput, ToolRuntime};
use ultron_desktop::FakeOsOperator;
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

fn setup() -> (AppTools, Arc<FakeOsOperator>, Arc<AtomicBool>) {
    let os = Arc::new(FakeOsOperator::new());
    os.add_window("w1", "Bloco de Notas", &["Salvar"]);
    let halted = Arc::new(AtomicBool::new(false));
    let tools = AppTools::new(std::env::temp_dir())
        .with_os(os.clone())
        .with_halt(halted.clone());
    (tools, os, halted)
}

#[tokio::test]
async fn parada_de_emergencia_bloqueia_clique_e_digitacao_mas_nao_a_leitura() {
    let (tools, os, halted) = setup();

    halted.store(true, Ordering::SeqCst);
    let click = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "w1", "element": "Salvar" }),
    )
    .await;
    assert!(click.is_error, "clique deveria ser bloqueado");
    assert!(
        click.content.contains("parada de emergência"),
        "{}",
        click.content
    );
    let typed = call(&tools, TYPE_TEXT, json!({ "window": "w1", "text": "oi" })).await;
    assert!(typed.is_error, "digitação deveria ser bloqueada");
    assert!(os.clicked().is_empty(), "nada foi clicado");

    // Ler o estado das janelas continua permitido.
    let list = call(&tools, LIST_WINDOWS, json!({})).await;
    assert!(!list.is_error, "{}", list.content);
}

#[tokio::test]
async fn sem_parada_de_emergencia_o_clique_executa() {
    let (tools, os, halted) = setup();
    assert!(!halted.load(Ordering::SeqCst));
    let click = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "w1", "element": "Salvar" }),
    )
    .await;
    assert!(!click.is_error, "{}", click.content);
    assert_eq!(os.clicked().len(), 1);

    // Desligada de novo (próxima mensagem do usuário), volta a executar.
    halted.store(true, Ordering::SeqCst);
    halted.store(false, Ordering::SeqCst);
    let again = call(
        &tools,
        CLICK_ELEMENT,
        json!({ "window": "w1", "element": "Salvar" }),
    )
    .await;
    assert!(!again.is_error, "{}", again.content);
}
