//! Agentes ACP no app: o `fake-acp` faz o papel do Antigravity. Pedidos de
//! permissão passam pela política do Ultron e, quando preciso, pelo mesmo
//! modal de aprovação do Claude Code e do motor Nativo.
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

#[tokio::test]
async fn comando_do_agente_pede_aprovacao_no_modal_e_respeita_a_resposta() {
    let (_dir, app) = start(
        &["--request-permission", "execute"],
        AutonomyProfile::Assisted,
    )
    .await;
    let session = app.create_session("agy").await.unwrap();

    for (approve, expected) in [(true, "permitido:uma-vez"), (false, "negado:nao")] {
        let mut events = app.subscribe();
        let ui = app.clone();
        let clicker = tokio::spawn(async move {
            loop {
                let event = events.recv().await.unwrap();
                if event.event_type == types::APPROVAL_REQUESTED {
                    let pending = ui.pending_approvals();
                    assert_eq!(pending.len(), 1);
                    assert_eq!(pending[0].provider_id, ANTIGRAVITY_ACP_ID);
                    assert_eq!(pending[0].tool, "acp_execute: ferramenta execute");
                    assert!(ui.resolve_approval(pending[0].id, approve));
                    return;
                }
            }
        });
        let turn = app
            .send(session.id, ANTIGRAVITY_ACP_ID, "rodar testes")
            .await
            .unwrap();
        clicker.await.unwrap();
        assert_eq!(turn.reply, expected);
    }

    let audit = app.audit(50).await.unwrap();
    assert!(
        audit
            .iter()
            .any(|a| a.decision.as_deref() == Some("require_approval"))
    );
}

#[tokio::test]
async fn leitura_passa_direto_e_observer_bloqueia_ate_a_aprovacao() {
    let (_dir, app) = start(&["--request-permission", "read"], AutonomyProfile::Assisted).await;
    let session = app.create_session("agy").await.unwrap();
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "ler")
        .await
        .unwrap();
    assert_eq!(turn.reply, "permitido:uma-vez");
    assert!(app.pending_approvals().is_empty());

    // O perfil troca em tempo real também para os agentes ACP.
    let (_dir2, app) = start(&["--request-permission", "edit"], AutonomyProfile::Assisted).await;
    app.set_profile(AutonomyProfile::Observer).unwrap();
    let session = app.create_session("agy").await.unwrap();
    let turn = app
        .send(session.id, ANTIGRAVITY_ACP_ID, "editar")
        .await
        .unwrap();
    assert_eq!(turn.reply, "negado:nao", "Observer nega sem perguntar");
    assert!(app.pending_approvals().is_empty());
}
