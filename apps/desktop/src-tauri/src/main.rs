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

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Pasta de dados persistente do sistema (não a temporária).
            let data_dir = app.path().app_data_dir()?;
            let mut config = AppConfig::load(&data_dir)?;
            // Sem pasta de trabalho configurada, vale a pasta pessoal (não a de
            // onde o app foi aberto: pelo menu Iniciar seria a do programa).
            if config.project_root.is_none() {
                config.project_root = app.path().home_dir().ok();
            }
            // O `ultron-hook` fica ao lado do executável do app (cópia
            // instalada) ou no target do workspace (compilado do repositório,
            // no mesmo perfil); senão, o app procura no PATH.
            if config.claude.hook_executable.is_none() {
                let name = format!("ultron-hook{}", std::env::consts::EXE_SUFFIX);
                let profile = if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                };
                let beside_exe = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.join(&name)));
                let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../target")
                    .join(profile)
                    .join(&name);
                config.claude.hook_executable = beside_exe
                    .into_iter()
                    .chain([workspace])
                    .find(|path| path.is_file());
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
