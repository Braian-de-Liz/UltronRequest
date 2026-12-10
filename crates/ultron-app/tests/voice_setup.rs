//! Voz sem instalação manual: o Ultron baixa o modelo (conferido pelo
//! SHA-256 do servidor), acha o programa e a transcrição liga sem reabrir.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ultron_app::config::{AntigravitySettings, ClaudeSettings};
use ultron_app::{AppConfig, EVENT_VOICE_DONE, UltronApp};

/// Servidor de modelos: HEAD informa o SHA-256 como o Hugging Face.
async fn model_server(body: Vec<u8>, etag: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let body = body.clone();
            let etag = etag.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let found = head.contains("/ggml-tiny.bin");
                let status = if found { "200 OK" } else { "404 Not Found" };
                let mut response = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nx-linked-etag: \"{etag}\"\r\nconnection: close\r\n\r\n",
                    if found { body.len() } else { 0 }
                )
                .into_bytes();
                if found && head.starts_with("GET") {
                    response.extend_from_slice(&body);
                }
                let _ = stream.write_all(&response).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    format!("http://{addr}")
}

fn config(project: &std::path::Path, base: String) -> AppConfig {
    let mut config = AppConfig {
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
    };
    config.voice.model = Some("tiny".into());
    config.voice.model_url = Some(base);
    config
}

async fn install_and_wait(app: &UltronApp) -> serde_json::Value {
    let mut events = app.subscribe();
    ultron_app::commands::invoke(app, "install_voice", json!({}))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let event = events.recv().await.unwrap();
            if event.event_type == EVENT_VOICE_DONE {
                return event.payload.clone();
            }
        }
    })
    .await
    .expect("a instalação não terminou")
}

#[cfg(unix)]
#[tokio::test]
async fn downloads_the_model_finds_the_program_and_turns_listening_on() {
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    use ultron_voice::AudioClip;

    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("dados");
    let mut model = b"lmgg".to_vec();
    model.extend(std::iter::repeat_n(7u8, 3 << 20));
    let sha: String = Sha256::digest(&model)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let base = model_server(model.clone(), sha).await;

    let app = UltronApp::start(config(&project, base.clone()), data.clone())
        .await
        .unwrap();
    let voice = app.status().voice;
    if voice.stt {
        // A máquina de teste já tem whisper-cli e modelo: nada a provar aqui.
        return;
    }
    assert!(voice.can_install);

    // Sem whisper-cli no sistema, o modelo vem e o Ultron diz o que falta.
    let done = install_and_wait(&app).await;
    let model_file = data.join("voice/models/ggml-tiny.bin");
    assert_eq!(std::fs::read(&model_file).unwrap(), model);
    if done["ok"] == true {
        return; // whisper-cli no PATH desta máquina
    }
    assert!(
        done["detail"].as_str().unwrap().contains("whisper"),
        "{done}"
    );
    assert!(!app.status().voice.stt);

    // Com o programa na pasta da voz, instalar de novo liga a transcrição na
    // hora, com o nome do Ultron no prompt.
    let bin = data.join("voice/whisper/Release");
    std::fs::create_dir_all(&bin).unwrap();
    let cli = bin.join("whisper-cli");
    std::fs::write(
        &cli,
        "#!/bin/sh\necho \"args: $*\" >&2\necho 'Ultron, abre o bloco de notas'\n",
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    let done = install_and_wait(&app).await;
    assert_eq!(done["ok"], true, "{done}");
    assert!(app.status().voice.stt);

    let samples: Vec<i16> = (0..16_000)
        .map(|n| ((n as f32 * 0.07).sin() * 9000.0) as i16)
        .collect();
    let wav = ultron_app::voice::encode_wav(&AudioClip {
        samples,
        sample_rate_hz: 16_000,
        is_ambient: false,
    });
    let text = app.transcribe(wav).await.unwrap();
    assert_eq!(text, "Ultron, abre o bloco de notas");
}

#[tokio::test]
async fn a_tampered_model_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let data = dir.path().join("dados");
    let base = model_server(b"lmggxxxx".to_vec(), "0".repeat(64)).await;
    let app = UltronApp::start(config(&project, base), data.clone())
        .await
        .unwrap();
    if app.status().voice.stt {
        return;
    }
    let done = install_and_wait(&app).await;
    assert_eq!(done["ok"], false);
    assert!(
        done["detail"].as_str().unwrap().contains("SHA-256"),
        "{done}"
    );
    assert!(!data.join("voice/models/ggml-tiny.bin").exists());
}
