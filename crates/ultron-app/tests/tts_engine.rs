//! Voz de saída opcional: a do sistema (padrão) ou o Piper. A escolha vale na
//! hora, fica no `config.json` e um `tts_command` explícito vence.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use serde_json::json;
use ultron_app::config::{AntigravitySettings, ClaudeSettings};
use ultron_app::piper_setup::{DEFAULT_VOICE, voice_path};
use ultron_app::{AppConfig, UltronApp};

fn config(project: &Path) -> AppConfig {
    AppConfig {
        project_root: Some(project.to_path_buf()),
        claude: ClaudeSettings {
            enabled: false,
            ..Default::default()
        },
        antigravity: AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        memory_idle_secs: 0,
        ..AppConfig::default()
    }
}

/// Voz e programa falsos no lugar certo: o bastante para `ready` dizer sim.
fn fake_piper_install(data: &Path) {
    let model = voice_path(data, DEFAULT_VOICE);
    std::fs::create_dir_all(model.parent().unwrap()).unwrap();
    std::fs::write(&model, b"onnx").unwrap();
    std::fs::write(model.with_extension("onnx.json"), b"{}").unwrap();
    let program = data.join("voice/piper/piper");
    std::fs::create_dir_all(&program).unwrap();
    let name = if cfg!(windows) { "piper.exe" } else { "piper" };
    std::fs::write(program.join(name), b"").unwrap();
}

fn saved(data: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(data.join("config.json")).unwrap()).unwrap()
}

struct Env {
    _dir: tempfile::TempDir,
    project: std::path::PathBuf,
    data: std::path::PathBuf,
}

fn env() -> Env {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("dados");
    std::fs::create_dir_all(&data).unwrap();
    Env {
        _dir: dir,
        project,
        data,
    }
}

async fn invoke(app: &UltronApp, engine: &str) -> Result<serde_json::Value, String> {
    ultron_app::commands::invoke(app, "set_tts_engine", json!({ "engine": engine })).await
}

#[tokio::test]
async fn the_system_voice_is_the_default_and_piper_is_not_assumed() {
    let env = env();
    let app = UltronApp::start(config(&env.project), env.data.clone())
        .await
        .unwrap();
    assert_eq!(app.status().voice.tts_engine, "system");
    assert!(!app.status().voice.piper_installed);
}

#[tokio::test]
async fn choosing_piper_when_installed_switches_now_and_is_remembered() {
    let env = env();
    fake_piper_install(&env.data);
    // O que o usuário já tinha no config.json não se perde.
    std::fs::write(
        env.data.join("config.json"),
        br#"{"vault_root":"C:/v","voice":{"model":"small"}}"#,
    )
    .unwrap();
    let app = UltronApp::start(config(&env.project), env.data.clone())
        .await
        .unwrap();
    assert_eq!(app.status().voice.tts_engine, "system");
    assert!(app.status().voice.piper_installed);

    let status = invoke(&app, "piper").await.unwrap();
    assert_eq!(status["voice"]["ttsEngine"], "piper");
    assert_eq!(status["voice"]["tts"], true);
    let file = saved(&env.data);
    assert_eq!(file["voice"]["engine"], "piper");
    assert_eq!(file["voice"]["model"], "small");
    assert_eq!(file["vault_root"], "C:/v");

    let status = invoke(&app, "system").await.unwrap();
    assert_eq!(status["voice"]["ttsEngine"], "system");
    assert_eq!(saved(&env.data)["voice"]["engine"], "system");
}

#[tokio::test]
async fn a_saved_piper_choice_comes_back_on_the_next_start() {
    let env = env();
    fake_piper_install(&env.data);
    let mut cfg = config(&env.project);
    cfg.voice.engine = Some("piper".into());
    let app = UltronApp::start(cfg, env.data.clone()).await.unwrap();
    assert_eq!(app.status().voice.tts_engine, "piper");
}

#[tokio::test]
async fn piper_chosen_but_deleted_falls_back_to_the_system_voice() {
    let env = env();
    let mut cfg = config(&env.project);
    cfg.voice.engine = Some("piper".into());
    let app = UltronApp::start(cfg, env.data.clone()).await.unwrap();
    assert_eq!(app.status().voice.tts_engine, "system");
}

#[tokio::test]
async fn an_explicit_tts_command_wins_and_blocks_the_switch() {
    let env = env();
    fake_piper_install(&env.data);
    let mut cfg = config(&env.project);
    cfg.voice.engine = Some("piper".into());
    cfg.voice.tts_command = Some(vec!["espeak-ng".into(), "{text}".into()]);
    let app = UltronApp::start(cfg, env.data.clone()).await.unwrap();
    assert_eq!(app.status().voice.tts_engine, "custom");
    let err = invoke(&app, "piper").await.unwrap_err();
    assert!(err.contains("tts_command"), "{err}");
}

#[tokio::test]
async fn unknown_engines_are_refused() {
    let env = env();
    let app = UltronApp::start(config(&env.project), env.data.clone())
        .await
        .unwrap();
    let err = invoke(&app, "robo").await.unwrap_err();
    assert!(err.contains("desconhecida"), "{err}");
    assert!(!env.data.join("config.json").exists());
}
