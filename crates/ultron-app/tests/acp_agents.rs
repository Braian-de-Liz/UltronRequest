//! Agentes ACP no app: o `fake-acp` faz o papel do Antigravity. Pedidos de
//! permissão passam pela política do Ultron e, quando preciso, pelo mesmo
//! modal de aprovação do Claude Code e do motor Nativo. As capacidades
//! próprias do agente continuam ligadas; o Ultron as usa sob a política dele.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use ultron_app::UltronApp;
use ultron_app::config::{AntigravitySettings, AppConfig, ClaudeSettings, KiroSettings};
use ultron_events::types;
use ultron_providers::{ANTIGRAVITY_ACP_ID, KIRO_ACP_ID};
use ultron_security::AutonomyProfile;
use ultron_testkit::fake_acp_path;

fn config(project: &Path, args: &[&str], profile: AutonomyProfile) -> AppConfig {
    AppConfig {
        project_root: Some(project.to_path_buf()),
        profile,
        claude: ClaudeSettings {
            enabled: false,
            ..Default::default()
        },
        antigravity: AntigravitySettings {
            enabled: true,
            binary: Some(fake_acp_path()),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        },
        ..AppConfig::default()
    }
}

async fn start(args: &[&str], profile: AutonomyProfile) -> (tempfile::TempDir, UltronApp) {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let app = UltronApp::start(config(&project, args, profile), dir.path().join("dados"))
        .await
        .unwrap();
    (dir, app)
}

#[tokio::test]
async fn antigravity_aparece_disponivel_e_conversa_na_pasta_do_projeto() {
    // Sem argumentos o padrão é `acp`, que o fake ignora.
    let (dir, app) = start(&[], AutonomyProfile::Assisted).await;
    let agy = app
        .status()
        .providers
        .into_iter()
        .find(|p| p.id == ANTIGRAVITY_ACP_ID)
        .expect("Antigravity na lista");
    assert!(agy.available, "{}", agy.detail);
    assert_eq!(agy.name, "Antigravity");
    assert_eq!(agy.kind, "agent");

    let session = app.create_session("agy").await.unwrap();
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "olá")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Echo: olá");
    let cwd = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "cwd")
        .await
        .unwrap();
    assert_eq!(
        std::fs::canonicalize(&cwd.reply).unwrap(),
        std::fs::canonicalize(dir.path().join("projeto")).unwrap()
    );
}

#[tokio::test]
async fn sem_o_binario_fica_indisponivel_com_o_motivo() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path(), &[], AutonomyProfile::Assisted);
    cfg.antigravity.binary = Some(dir.path().join("nao-existe"));
    cfg.kiro = KiroSettings {
        enabled: true,
        binary: Some(dir.path().join("nao-existe")),
        args: Vec::new(),
    };
    let app = UltronApp::start(cfg, dir.path().join("dados"))
        .await
        .unwrap();
    let providers = app.status().providers;
    for id in [ANTIGRAVITY_ACP_ID, KIRO_ACP_ID] {
        let p = providers.iter().find(|p| p.id == id).unwrap();
        assert!(!p.available);
        assert!(p.detail.contains("não encontrado"), "{}", p.detail);
    }
}

/// Responde ao primeiro pedido de aprovação que aparecer e devolve a
/// ferramenta perguntada.
fn click(app: &UltronApp, approve: bool) -> tokio::task::JoinHandle<String> {
    let mut events = app.subscribe();
    let ui = app.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.event_type == types::APPROVAL_REQUESTED {
                let p = ui.pending_approvals();
                ui.resolve_approval(p[0].id, approve);
                return p[0].tool.clone();
            }
        }
        String::new()
    })
}

#[tokio::test]
async fn capacidades_proprias_do_agente_seguem_ligadas_sob_a_politica_do_ultron() {
    // Ler e buscar: livres, sem perguntar.
    for kind in ["read", "search"] {
        let (_dir, app) = start(&["--request-permission", kind], AutonomyProfile::Assisted).await;
        let session = app.create_session("agy").await.unwrap();
        let turn = app
            .send(session.id, ANTIGRAVITY_ACP_ID, "faça")
            .await
            .unwrap();
        assert_eq!(turn.reply, "permitido:uma-vez", "{kind}");
        assert!(app.pending_approvals().is_empty(), "{kind}: nem pergunta");
    }

    // Terminal e edição: o modal do Ultron decide.
    for (kind, approve, reply) in [
        ("execute", true, "permitido:uma-vez"),
        ("edit", false, "negado:nao"),
    ] {
        let (_dir, app) = start(&["--request-permission", kind], AutonomyProfile::Assisted).await;
        let session = app.create_session("agy").await.unwrap();
        let asked = click(&app, approve);
        let turn = app
            .send(session.id, ANTIGRAVITY_ACP_ID, "faça")
            .await
            .unwrap();
        assert_eq!(turn.reply, reply, "{kind}");
        let asked = asked.await.unwrap();
        assert!(asked.starts_with(&format!("acp_{kind}")), "{asked}");
    }

    // No Observer o Ultron só observa: o terminal do agente é negado sem
    // perguntar.
    let (_dir, app) = start(
        &["--request-permission", "execute"],
        AutonomyProfile::Observer,
    )
    .await;
    let session = app.create_session("agy").await.unwrap();
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "faça")
        .await
        .unwrap();
    assert_eq!(turn.reply, "negado:nao");
    assert!(app.pending_approvals().is_empty());

    // Citar o Ultron no título não pula o modal do terminal.
    let (_dir, app) = start(
        &[
            "--request-permission",
            "execute",
            "--permission-title",
            "mcp__ultron__press_keys",
        ],
        AutonomyProfile::Assisted,
    )
    .await;
    let session = app.create_session("agy").await.unwrap();
    let asked = click(&app, false);
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "faça")
        .await
        .unwrap();
    assert_eq!(turn.reply, "negado:nao");
    let asked = asked.await.unwrap();
    assert!(asked.starts_with("acp_execute"), "{asked}");
}

#[tokio::test]
async fn ferramenta_do_ultron_pelo_mcp_vai_para_o_gateway_sem_perguntar_duas_vezes() {
    let (_dir, app) = start(
        &[
            "--request-permission",
            "other",
            "--permission-title",
            "press_keys (ultron MCP Server)",
        ],
        AutonomyProfile::Assisted,
    )
    .await;
    let session = app.create_session("agy").await.unwrap();
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "salve")
        .await
        .unwrap();
    assert_eq!(turn.reply, "permitido:uma-vez");
    assert!(app.pending_approvals().is_empty());
}

#[tokio::test]
async fn o_agente_recebe_a_identidade_e_o_mcp_do_ultron() {
    let (_dir, app) = start(&["--mcp-http"], AutonomyProfile::Assisted).await;
    let session = app.create_session("agy").await.unwrap();
    let first = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "instrucoes")
        .await
        .unwrap();
    assert!(first.reply.contains("Você é o Ultron"), "{}", first.reply);
    let mcp = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "mcp")
        .await
        .unwrap();
    let servers: serde_json::Value = serde_json::from_str(&mcp.reply).unwrap();
    assert_eq!(servers[0]["type"], "http");
    assert_eq!(servers[0]["name"], "ultron");
    assert!(
        servers[0]["headers"][0]["value"]
            .as_str()
            .unwrap()
            .starts_with("Bearer ")
    );
    // As instruções vão só na primeira mensagem da sessão.
    let echo = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "olá")
        .await
        .unwrap();
    assert_eq!(echo.reply, "Echo: olá");
}
