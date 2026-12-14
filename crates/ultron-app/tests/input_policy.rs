//! Fase 3 da autonomia: digitar e teclar sem aprovação em programas comuns,
//! com aprovação em terminal, Executar, administrador, apps sensíveis e
//! teclas destrutivas; falha fechada quando a janela é desconhecida.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use serde_json::json;
use ultron_app::input_policy::{DEFAULT_SENSITIVE_APPS, InputPolicy};
use ultron_app::tools::AppTools;
use ultron_core::{CallContext, ToolExecution, ToolRuntime};
use ultron_desktop::{FakeOsOperator, OsOperator};
use ultron_security::RiskLevel;
use uuid::Uuid;

fn setup() -> (Arc<FakeOsOperator>, InputPolicy) {
    let os = Arc::new(FakeOsOperator::new());
    os.add_window("0x1", "Sem título - Bloco de Notas [notepad]", &[]);
    os.set_window_owner("0x1", "notepad", false);
    os.add_window("0x2", "Windows PowerShell [powershell]", &[]);
    os.set_window_owner("0x2", "powershell", false);
    os.add_window("0x3", "Senhas.kdbx - KeePassXC [KeePassXC]", &[]);
    os.set_window_owner("0x3", "KeePassXC", false);
    os.add_window("0x4", "Editor do Registro [regedit]", &[]);
    os.set_window_owner("0x4", "regedit", true);
    os.add_window("0x5", "Janela sem dono", &[]);
    let sensitive: Vec<String> = DEFAULT_SENSITIVE_APPS
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let policy = InputPolicy::new(Some(os.clone() as Arc<dyn OsOperator>), &sensitive);
    (os, policy)
}

fn risk(ctx: &CallContext) -> Option<RiskLevel> {
    ctx.escalation.map(|e| e.risk)
}

#[test]
fn typing_in_a_common_app_is_free_and_names_the_target() {
    let (_os, policy) = setup();
    let ctx = policy.context("type_text", &json!({ "window": "Bloco", "text": "oi" }));
    assert_eq!(risk(&ctx), None);
    assert_eq!(
        ctx.target.as_deref(),
        Some("notepad — Sem título - Bloco de Notas")
    );
    let ctx = policy.context("press_keys", &json!({ "window": "0x1", "keys": "ctrl+s" }));
    assert_eq!(risk(&ctx), None);
}

#[test]
fn terminal_elevated_and_sensitive_apps_ask_and_never_accept_a_timed_grant() {
    let (_os, policy) = setup();
    for window in ["PowerShell", "KeePassXC", "Registro"] {
        let ctx = policy.context("type_text", &json!({ "window": window, "text": "x" }));
        assert_eq!(risk(&ctx), Some(RiskLevel::L2), "{window}");
        assert!(ctx.grant_blocked, "{window}");
        assert!(ctx.target.is_some(), "{window}");
    }
    let ctx = policy.context("press_keys", &json!({ "window": "0x2", "keys": "enter" }));
    assert_eq!(
        ctx.escalation.unwrap().reason,
        "digitar ou teclar em terminal executa comandos: pede aprovação"
    );
}

#[test]
fn sensitive_list_comes_from_the_config() {
    let os = Arc::new(FakeOsOperator::new());
    os.add_window("0x1", "Bloco de Notas", &[]);
    os.set_window_owner("0x1", "notepad", false);
    let policy = InputPolicy::new(
        Some(os as Arc<dyn OsOperator>),
        &[String::from("Notepad.exe")],
    );
    let ctx = policy.context("type_text", &json!({ "window": "Bloco", "text": "x" }));
    assert_eq!(risk(&ctx), Some(RiskLevel::L2));
}

#[test]
fn unknown_window_or_program_fails_closed() {
    let (_os, policy) = setup();
    let missing = policy.context("type_text", &json!({ "window": "Não existe", "text": "x" }));
    assert_eq!(risk(&missing), Some(RiskLevel::L2));
    assert!(missing.grant_blocked);
    let ownerless = policy.context("type_text", &json!({ "window": "sem dono", "text": "x" }));
    assert_eq!(risk(&ownerless), Some(RiskLevel::L2));
    // Sem janela em foco, uma tecla comum também pede.
    let ctx = policy.context("press_keys", &json!({ "keys": "enter" }));
    assert_eq!(risk(&ctx), Some(RiskLevel::L2));
    // Sem operador nenhum, também.
    let blind = InputPolicy::new(None, &[]);
    let ctx = blind.context("type_text", &json!({ "window": "Bloco", "text": "x" }));
    assert_eq!(risk(&ctx), Some(RiskLevel::L2));
}

#[test]
fn media_keys_without_a_window_stay_free() {
    let (_os, policy) = setup();
    let ctx = policy.context("press_keys", &json!({ "keys": "volumeup volumeup" }));
    assert_eq!(risk(&ctx), None);
}

#[test]
fn destructive_keys_ask_with_a_grant_limited_to_that_window() {
    let (os, policy) = setup();
    for keys in ["alt+f4", "Delete", "shift+del", "win+r", "ctrl+a delete"] {
        let ctx = policy.context("press_keys", &json!({ "window": "0x1", "keys": keys }));
        assert_eq!(risk(&ctx), Some(RiskLevel::L2), "{keys}");
        assert!(!ctx.grant_blocked, "{keys}");
        assert_eq!(ctx.grant_key.as_deref(), Some("window:0x1"), "{keys}");
    }
    // A janela em foco é quem define a chave quando 'window' falta.
    os.set_foreground("0x1");
    let ctx = policy.context("press_keys", &json!({ "keys": "delete" }));
    assert_eq!(ctx.grant_key.as_deref(), Some("window:0x1"));
}

#[test]
fn launch_app_grants_by_program_but_never_for_interpreters() {
    let (_os, policy) = setup();
    let ctx = policy.context(
        "launch_app",
        &json!({ "app": "C:\\Apps\\Code.exe", "args": ["."] }),
    );
    assert_eq!(ctx.grant_key.as_deref(), Some("app:code"));
    assert!(!ctx.grant_blocked);
    for app in ["powershell", "cmd.exe", "python", "wscript", "mshta"] {
        let ctx = policy.context("launch_app", &json!({ "app": app, "args": ["-c", "x"] }));
        assert!(ctx.grant_blocked, "{app}");
        assert_eq!(ctx.grant_key, None, "{app}");
    }
}

#[test]
fn clicks_record_the_target_without_asking() {
    let (_os, policy) = setup();
    let ctx = policy.context(
        "click_element",
        &json!({ "window": "PowerShell", "element": "OK" }),
    );
    assert_eq!(risk(&ctx), None);
    assert_eq!(
        ctx.target.as_deref(),
        Some("powershell — Windows PowerShell")
    );
}

#[tokio::test]
async fn execution_refuses_when_the_foreground_window_changed_after_the_check() {
    let (os, policy) = setup();
    let policy = Arc::new(policy);
    let tools = AppTools::new(std::env::temp_dir())
        .with_os(os.clone())
        .with_input_policy(policy.clone());
    let run = |input: serde_json::Value| {
        tools.run(ToolExecution {
            correlation_id: Uuid::nil(),
            call_id: String::from("c"),
            call_hash: String::from("h"),
            tool: String::from("press_keys"),
            input,
        })
    };

    // Checado com o Bloco de Notas em foco; o terminal passa à frente antes
    // de teclar: nada é pressionado.
    os.set_foreground("0x1");
    let input = json!({ "keys": "enter" });
    assert_eq!(risk(&policy.context("press_keys", &input)), None);
    os.set_foreground("0x2");
    let out = run(input.clone()).await;
    assert!(out.is_error, "{out:?}");
    assert!(os.pressed().is_empty());

    // Mesma janela da checagem: tecla.
    os.set_foreground("0x1");
    policy.context("press_keys", &input);
    let out = run(input.clone()).await;
    assert!(!out.is_error, "{out:?}");
    assert_eq!(os.pressed().len(), 1);

    // Sem checagem e com o terminal em foco: recusa (não passou pela política).
    os.set_foreground("0x2");
    let out = run(input).await;
    assert!(out.is_error, "{out:?}");
    assert_eq!(os.pressed().len(), 1);
}
