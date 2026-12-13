#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Casca Tauri do Ultron. Toda a lógica está no crate `ultron-app`: aqui só
//! a pasta de dados do sistema, o repasse dos eventos do Core para a janela
//! e o que é do desktop: ícone na bandeja, atalho global, iniciar com o
//! sistema, instância única e o modo flutuante (janela pequena por cima).

use std::path::PathBuf;

use serde_json::{Value, json};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Runtime, WebviewWindow, WindowEvent,
};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use ultron_app::{AppConfig, UltronApp, commands};

/// Nome do evento que a interface escuta.
const EVENT_NAME: &str = "ultron://event";
/// Argumento do início automático: sobe escondido na bandeja.
const MINIMIZED_ARG: &str = "--minimized";
/// Tamanho do modo flutuante.
const COMPANION_SIZE: (f64, f64) = (420.0, 640.0);
/// Tamanho normal (o do `tauri.conf.json`).
const FULL_SIZE: (f64, f64) = (1380.0, 860.0);

#[tauri::command]
async fn ultron_invoke(
    app: AppHandle,
    state: tauri::State<'_, UltronApp>,
    command: String,
    args: Option<Value>,
) -> Result<Value, String> {
    let args = args.unwrap_or(Value::Null);
    // Comandos do desktop: janela e início automático.
    match command.as_str() {
        "window.companion" => {
            let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
            let window = main_window(&app).ok_or("janela principal ausente")?;
            set_companion(&window, on).map_err(|e| e.to_string())?;
            return Ok(json!({ "companion": on }));
        }
        // A janela não tem a barra do Windows: a interface desenha os botões.
        "window.minimize" => {
            let window = main_window(&app).ok_or("janela principal ausente")?;
            window.minimize().map_err(|e| e.to_string())?;
            return Ok(Value::Null);
        }
        "window.maximize" => {
            let window = main_window(&app).ok_or("janela principal ausente")?;
            let maximized = window.is_maximized().unwrap_or(false);
            let result = if maximized {
                window.unmaximize()
            } else {
                window.maximize()
            };
            result.map_err(|e| e.to_string())?;
            return Ok(json!({ "maximized": !maximized }));
        }
        "window.close" => {
            // Como o X nativo: esconde e continua na bandeja.
            let window = main_window(&app).ok_or("janela principal ausente")?;
            window.hide().map_err(|e| e.to_string())?;
            return Ok(Value::Null);
        }
        "autostart.get" => {
            let enabled = app.autolaunch().is_enabled().unwrap_or(false);
            return Ok(json!({ "enabled": enabled }));
        }
        "autostart.set" => {
            let on = args
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            set_autostart(&app, on)?;
            return Ok(json!({ "enabled": on }));
        }
        _ => {}
    }
    commands::invoke(&state, &command, args).await
}

fn main_window<R: Runtime>(app: &AppHandle<R>) -> Option<WebviewWindow<R>> {
    app.get_webview_window("main")
}

fn reveal<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = main_window(app) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Modo flutuante: janela pequena, sempre por cima, no canto inferior
/// direito do monitor. Desligado, volta ao tamanho normal, centralizada.
fn set_companion<R: Runtime>(window: &WebviewWindow<R>, on: bool) -> tauri::Result<()> {
    let (w, h) = if on { COMPANION_SIZE } else { FULL_SIZE };
    // O mínimo do modo normal (960x640) não deixaria a janela encolher.
    let min = if on { (360.0, 480.0) } else { (960.0, 640.0) };
    window.set_min_size(Some(LogicalSize::new(min.0, min.1)))?;
    window.set_always_on_top(on)?;
    window.set_size(LogicalSize::new(w, h))?;
    if on {
        if let Some(monitor) = window.current_monitor()? {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            let margin = (16.0 * scale) as i32;
            let x = area.position.x + area.size.width as i32 - (w * scale) as i32 - margin;
            let y = area.position.y + area.size.height as i32 - (h * scale) as i32 - margin;
            window.set_position(PhysicalPosition::new(x, y))?;
        }
    } else {
        window.center()?;
    }
    Ok(())
}

fn set_autostart<R: Runtime>(app: &AppHandle<R>, on: bool) -> Result<(), String> {
    let launcher = app.autolaunch();
    let result = if on {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| format!("início automático: {e}"))
}

/// Atalho global: mostra o Ultron no modo flutuante e avisa a interface
/// (que começa a ouvir). Se já estiver em foco, esconde.
fn on_hotkey<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = main_window(app) else {
        return;
    };
    let focused = window.is_focused().unwrap_or(false);
    let visible = window.is_visible().unwrap_or(false);
    if focused && visible {
        let _ = window.hide();
        return;
    }
    let _ = set_companion(&window, true);
    reveal(app);
    let _ = app.emit(EVENT_NAME, json!({ "kind": "ui.hotkey" }));
}

/// Atalho da parada de emergência, guardado para o tratador global saber
/// qual das teclas registradas foi apertada.
struct EmergencyShortcut(Shortcut);

/// Parada de emergência: cancela turnos, nega aprovações, revoga prazos e
/// bloqueia as ferramentas que agem no computador até a próxima mensagem.
fn on_emergency<R: Runtime>(app: &AppHandle<R>) {
    let Some(ultron) = app.try_state::<UltronApp>() else {
        return;
    };
    let ultron = ultron.inner().clone();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let stopped = ultron.emergency_stop().await;
        let _ = handle.emit(
            EVENT_NAME,
            json!({
                "kind": "ui.emergency",
                "cancelled": stopped.cancelled,
                "denied": stopped.denied,
            }),
        );
    });
}

fn build_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Abrir o Ultron", true, None::<&str>)?;
    let talk = MenuItem::with_id(
        app,
        "talk",
        "Conversar (modo flutuante)",
        true,
        None::<&str>,
    )?;
    let stop = MenuItem::with_id(app, "emergency", "Parar tudo agora", true, None::<&str>)?;
    let autostart_on = app.autolaunch().is_enabled().unwrap_or(false);
    let autostart = CheckMenuItem::with_id(
        app,
        "autostart",
        "Iniciar com o sistema",
        true,
        autostart_on,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "Sair", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&show, &talk, &stop, &autostart, &separator, &quit])?;
    let toggle = autostart.clone();
    let mut tray = TrayIconBuilder::with_id("ultron")
        .tooltip("Ultron")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "show" => {
                if let Some(window) = main_window(app) {
                    let _ = set_companion(&window, false);
                }
                reveal(app);
            }
            "talk" => on_hotkey(app),
            "emergency" => on_emergency(app),
            "autostart" => {
                let wanted = toggle.is_checked().unwrap_or(false);
                if let Err(err) = set_autostart(app, wanted) {
                    eprintln!("[ultron] {err}");
                    let _ = toggle.set_checked(!wanted);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                reveal(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

/// Onde procurar o `ultron-hook`: ao lado do executável e nos recursos do
/// instalador (cópia instalada), ou no target do workspace no mesmo perfil
/// (compilado do repositório). Sem nenhum, o app procura no PATH.
/// Lembretes e tarefas da agenda viram notificação do sistema, mesmo com a
/// janela escondida na bandeja.
fn notify_agenda(app: &tauri::AppHandle, event: &ultron_events::Event) {
    use tauri_plugin_notification::NotificationExt;
    let text = |key: &str| {
        event
            .payload
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (title, body) = match event.event_type.as_str() {
        ultron_app::EVENT_REMINDER => (String::from("Lembrete do Ultron"), text("text")),
        ultron_app::EVENT_TASK_DONE => {
            let ok = event.payload.get("ok").and_then(serde_json::Value::as_bool) == Some(true);
            (
                format!(
                    "{}: {}",
                    if ok { "Tarefa feita" } else { "Tarefa falhou" },
                    text("text")
                ),
                text("reply"),
            )
        }
        _ => return,
    };
    if let Err(err) = app.notification().builder().title(title).body(body).show() {
        eprintln!("[ultron] notificação: {err}");
    }
}

fn find_hook<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    let name = format!("ultron-hook{}", std::env::consts::EXE_SUFFIX);
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let beside_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)));
    let resources = app.path().resource_dir().ok().map(|dir| dir.join(&name));
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target")
        .join(profile)
        .join(&name);
    beside_exe
        .into_iter()
        .chain(resources)
        .chain([workspace])
        .find(|path| path.is_file())
}

fn main() {
    tauri::Builder::default()
        // Abrir de novo (atalho, menu Iniciar) só traz a janela existente.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            reveal(app);
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![MINIMIZED_ARG]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let emergency = app
                        .try_state::<EmergencyShortcut>()
                        .is_some_and(|e| e.0 == *shortcut);
                    if emergency {
                        on_emergency(app);
                    } else {
                        on_hotkey(app);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Pasta de dados persistente do sistema (não a temporária).
            let data_dir = app.path().app_data_dir()?;
            let mut config = AppConfig::load(&data_dir)?;
            // O Piper não abre vozes em caminhos com acento (ex.: "Usuário").
            if config.voice.piper_dir.is_none() {
                let safe = ultron_app::piper_setup::safe_data_dir(&data_dir);
                if safe != data_dir {
                    config.voice.piper_dir = Some(safe);
                }
            }
            // Sem pasta de trabalho configurada, vale a pasta pessoal (não a de
            // onde o app foi aberto: pelo menu Iniciar seria a do programa).
            if config.project_root.is_none() {
                config.project_root = app.path().home_dir().ok();
            }
            if config.claude.hook_executable.is_none() {
                config.claude.hook_executable = find_hook(app.handle());
            }
            let hotkey = config.hotkey.trim().to_owned();
            let emergency_hotkey = config.emergency_hotkey.trim().to_owned();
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
                            notify_agenda(&handle, &event);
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

            if let Err(err) = build_tray(app.handle()) {
                eprintln!("[ultron] bandeja indisponível: {err}");
            }
            if !hotkey.is_empty() {
                match hotkey.parse::<Shortcut>() {
                    Ok(shortcut) => {
                        if let Err(err) = app.global_shortcut().register(shortcut) {
                            eprintln!("[ultron] atalho {hotkey} indisponível: {err}");
                        } else {
                            eprintln!("[ultron] atalho global: {hotkey}");
                        }
                    }
                    Err(err) => eprintln!("[ultron] atalho {hotkey} inválido: {err}"),
                }
            }

            if !emergency_hotkey.is_empty() {
                match emergency_hotkey.parse::<Shortcut>() {
                    Ok(shortcut) => {
                        app.manage(EmergencyShortcut(shortcut));
                        if let Err(err) = app.global_shortcut().register(shortcut) {
                            eprintln!("[ultron] parada de emergência {emergency_hotkey} indisponível: {err}");
                        } else {
                            eprintln!("[ultron] parada de emergência: {emergency_hotkey}");
                        }
                    }
                    Err(err) => {
                        eprintln!("[ultron] atalho de emergência {emergency_hotkey} inválido: {err}")
                    }
                }
            }

            // Pelo início automático, sobe escondido na bandeja.
            let minimized = std::env::args().any(|a| a == MINIMIZED_ARG);
            if !minimized {
                reveal(app.handle());
            }
            Ok(())
        })
        // Fechar a janela esconde na bandeja; "Sair" no menu encerra.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![ultron_invoke])
        .run(tauri::generate_context!())
        .expect("erro ao executar o Ultron");
}
