#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Casca Tauri do Ultron. Toda a lógica está no crate `ultron-app`: aqui só
//! a pasta de dados do sistema, um comando de entrada e o repasse dos eventos
//! do Core para a janela.

use std::path::PathBuf;

use serde_json::Value;
use tauri::{Emitter, Manager};
use ultron_app::{AppConfig, UltronApp, commands};

/// Nome do evento que a interface escuta.
const EVENT_NAME: &str = "ultron://event";

#[tauri::command]
async fn ultron_invoke(
    state: tauri::State<'_, UltronApp>,
    command: String,
    args: Option<Value>,
) -> Result<Value, String> {
    commands::invoke(&state, &command, args.unwrap_or(Value::Null)).await
}

/// Raiz do projeto quando nada foi configurado: a pasta de onde o app foi
/// aberto, ou a pasta pessoal quando ele foi aberto pelo menu (cwd = `/`).
fn default_project_root(home: Option<PathBuf>) -> Option<PathBuf> {
    let cwd = std::env::current_dir().ok()?;
    if cwd.parent().is_none() {
        return home;
    }
    Some(cwd)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Pasta de dados persistente do sistema (não a temporária).
            let data_dir = app.path().app_data_dir()?;
            let mut config = AppConfig::load(&data_dir)?;
            if config.project_root.is_none() {
                config.project_root = default_project_root(app.path().home_dir().ok());
            }
            // Em desenvolvimento o `ultron-hook` fica no target do workspace.
            if cfg!(debug_assertions) && config.claude.hook_executable.is_none() {
                let dev_hook = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../target/debug")
                    .join(format!("ultron-hook{}", std::env::consts::EXE_SUFFIX));
                if dev_hook.is_file() {
                    config.claude.hook_executable = Some(dev_hook);
                }
            }
            let ultron = tauri::async_runtime::block_on(UltronApp::start(config, &data_dir))?;
            eprintln!("[ultron] dados em {}", data_dir.display());
            for p in ultron.status().providers {
                eprintln!(
                    "[ultron] {}: {}{}",
                    p.id,
                    if p.available { "ok" } else { "indisponível" },
                    if p.detail.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", p.detail)
                    }
                );
            }

            // Eventos do Core → janela (texto em streaming, ferramentas,
            // aprovações, fim de turno).
            let mut events = ultron.subscribe();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match events.recv().await {
                        Ok(event) => {
                            let _ = handle.emit(EVENT_NAME, UltronApp::to_ui_event(&event));
                        }
                        Err(ultron_events::RecvError::Lagged(_)) => {
                            let _ =
                                handle.emit(EVENT_NAME, serde_json::json!({ "kind": "ui.resync" }));
                        }
                        Err(_) => break,
                    }
                }
            });

            app.manage(ultron);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.set_focus();
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![ultron_invoke])
        .run(tauri::generate_context!())
        .expect("erro ao executar o Ultron");
}
