#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use tauri::Manager;
use ultron_core::{CoreConfig, Ports, UltronCore};

#[derive(Serialize)]
struct CoreHealth {
    status: &'static str,
    sessions_count: usize,
}

#[tauri::command]
async fn core_health(state: tauri::State<'_, UltronCore>) -> Result<CoreHealth, String> {
    let sessions = state
        .sessions()
        .list()
        .await
        .map_err(|err| err.to_string())?;
    Ok(CoreHealth {
        status: "online",
        sessions_count: sessions.len(),
    })
}

fn main() {
    eprintln!("[ultron] 1. starting UltronCore...");
    let data_dir = std::env::temp_dir().join("ultron-requests-data");
    let core = tauri::async_runtime::block_on(UltronCore::start(
        CoreConfig::new(data_dir),
        Ports::default(),
    ))
    .expect("falha ao iniciar UltronCore");
    eprintln!("[ultron] 2. UltronCore started!");

    tauri::Builder::default()
        .manage(core)
        .setup(|app| {
            eprintln!("[ultron] 3. Tauri setup running...");
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
                eprintln!("[ultron] 4. Main window shown & focused!");
            } else {
                eprintln!("[ultron] WARNING: main webview window not found!");
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![core_health])
        .run(tauri::generate_context!())
        .expect("erro ao executar aplicação Tauri ULTRON");
}
