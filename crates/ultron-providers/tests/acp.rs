#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Contrato do provedor ACP (Kiro, Antigravity) contra o `fake-acp`, que
//! fala o Agent Client Protocol v1 de forma estrita (FR-015, NFR-012).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use ultron_providers::{
    ANTIGRAVITY_ACP_ID, AcpConfig, AcpPermissionDecision, AcpPermissionHandler,
    AcpPermissionRequest, AcpProvider, AgentEvent, AgentMessage, AgentProvider, AgentSession,
    KIRO_ACP_ID, ProviderError, ProviderMode, SessionConfig,
};
use ultron_security::{
    AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest, RiskLevel,
    ToolCall, ToolRule,
};
use ultron_testkit::{RecordingAudit, ScriptedAgent, ScriptedTurn, epoch, fake_acp_path};
use uuid::Uuid;

const LIMIT: Duration = Duration::from_secs(20);

fn fake(args: &[&str]) -> AcpConfig {
    AcpConfig::kiro(fake_acp_path()).with_args(args.iter().copied())
}

async fn session(provider: &AcpProvider, owner: u128) -> AgentSession {
    provider
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(owner),
            working_dir: None,
        })
        .await
        .unwrap()
}

async fn say(provider: &AcpProvider, session: &AgentSession, text: &str) {
    provider
        .send_message(
            &session.session_id,
            AgentMessage {
                text: text.to_owned(),
            },
        )
        .await
        .unwrap();
}

/// Junta o texto até o fim do turno; devolve (texto, evento final).
async fn collect(session: &mut AgentSession) -> (String, Option<AgentEvent>) {
    tokio::time::timeout(LIMIT, async {
        let mut text = String::new();
        while let Some(event) = session.events.recv().await {
            match event {
                AgentEvent::TextDelta { text: t } => text.push_str(&t),
                AgentEvent::ToolStarted { .. } | AgentEvent::ToolCompleted { .. } => {}
                end => return (text, Some(end)),
            }
        }
        (text, None)
    })
    .await
    .expect("turno travou")
}

/// Suíte de contrato que qualquer `AgentProvider` passa.
async fn contract(provider: &dyn AgentProvider, expected: &str) {
    assert!(!provider.id().is_empty());
    provider.initialize().await.expect("initialize");
    assert!(provider.capabilities().await.unwrap().streaming);
    let mut session = provider
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(10),
            working_dir: None,
        })
        .await
        .expect("create_session");
    assert!(!session.session_id.is_empty());
    provider
        .send_message(
            &session.session_id,
            AgentMessage {
                text: "olá ultron".to_owned(),
            },
        )
        .await
        .expect("send_message");
    let mut text = String::new();
    let mut completed = false;
    while let Some(event) = tokio::time::timeout(LIMIT, session.events.recv())
        .await
        .unwrap()
    {
        match event {
            AgentEvent::TextDelta { text: t } => text.push_str(&t),
            AgentEvent::TurnCompleted => {
                completed = true;
                break;
            }
            _ => {}
        }
    }
    assert!(completed, "turno deve terminar com TurnCompleted");
    // Eco da mensagem do usuário e "pensamento" do agente não entram na resposta.
    assert_eq!(text, expected);

    let err = provider
        .send_message(
            "sessao-inexistente",
            AgentMessage {
                text: "oi".to_owned(),
            },
        )
        .await
        .expect_err("sessão desconhecida");
    assert!(matches!(err, ProviderError::SessionNotFound(_)));
    provider.shutdown().await.unwrap();
}

#[tokio::test]
async fn suite_de_contrato_vale_para_o_roteirizado_e_para_o_acp() {
    let scripted = ScriptedAgent::new("scripted-contract");
    scripted.push_turn(ScriptedTurn::text(&["Echo: ", "olá ultron"]));
    contract(&scripted, "Echo: olá ultron").await;

    let kiro = AcpProvider::new(fake(&[]));
    assert_eq!(kiro.id(), KIRO_ACP_ID);
    assert_eq!(kiro.mode(), ProviderMode::Managed);
    contract(&kiro, "Echo: olá ultron").await;

    let agy =
        AcpProvider::new(AcpConfig::antigravity(fake_acp_path()).with_args(Vec::<String>::new()));
    assert_eq!(agy.id(), ANTIGRAVITY_ACP_ID);
    contract(&agy, "Echo: olá ultron").await;
}

#[tokio::test]
async fn negociacao_documenta_o_que_falta() {
    let acp = AcpProvider::new(fake(&["--no-load"]));
    acp.initialize().await.unwrap();
    let report = acp.negotiation_report().await.unwrap();
    assert_eq!(report.protocol_version, 1);
    assert_eq!(report.auth_methods, ["fake-login"]);
    assert!(!report.capabilities.session_resume);
    assert!(
        report
            .degradations
            .iter()
            .any(|d| d.contains("loadSession"))
    );
    assert_eq!(
        acp.resume("acp-sess-1").await.unwrap_err(),
        ProviderError::Unsupported("session_resume")
    );
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn sessao_abre_na_pasta_do_projeto() {
    let dir = tempfile::tempdir().unwrap();
    let acp = AcpProvider::new(fake(&[]).with_working_dir(dir.path()));
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 1).await;
    say(&acp, &s, "cwd").await;
    let (text, end) = collect(&mut s).await;
    assert_eq!(end, Some(AgentEvent::TurnCompleted));
    assert_eq!(
        std::fs::canonicalize(&text).unwrap(),
        std::fs::canonicalize(dir.path()).unwrap()
    );
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn muitos_pedacos_nao_travam_o_turno() {
    let acp = AcpProvider::new(fake(&[]));
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 1).await;
    say(&acp, &s, "muito:2000").await;
    let (text, end) = collect(&mut s).await;
    assert_eq!(end, Some(AgentEvent::TurnCompleted));
    assert_eq!(text.split_whitespace().count(), 2000);
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn cancelar_encerra_o_turno() {
    let acp = AcpProvider::new(fake(&[]));
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 1).await;
    say(&acp, &s, "espera").await;
    let first = tokio::time::timeout(LIMIT, s.events.recv()).await.unwrap();
    assert_eq!(
        first,
        Some(AgentEvent::TextDelta {
            text: "começando".into()
        })
    );
    acp.cancel(&s.session_id).await.unwrap();
    let (_, end) = collect(&mut s).await;
    assert_eq!(end, Some(AgentEvent::Cancelled));
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn retomar_nao_repete_o_historico_como_resposta() {
    let acp = AcpProvider::new(fake(&[]));
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 7).await;
    say(&acp, &s, "um").await;
    assert_eq!(collect(&mut s).await.0, "Echo: um");

    let mut resumed = acp.resume(&s.session_id).await.unwrap();
    assert_eq!(resumed.session_id, s.session_id);
    say(&acp, &resumed, "dois").await;
    let (text, end) = collect(&mut resumed).await;
    assert_eq!(end, Some(AgentEvent::TurnCompleted));
    assert_eq!(text, "Echo: dois");

    assert!(matches!(
        acp.resume("acp-sess-999").await.unwrap_err(),
        ProviderError::SessionNotFound(_)
    ));
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn login_pendente_vira_mensagem_com_a_dica() {
    let acp =
        AcpProvider::new(AcpConfig::antigravity(fake_acp_path()).with_args(["--auth-required"]));
    acp.initialize().await.unwrap();
    let err = acp
        .create_session(SessionConfig {
            ultron_session_id: Uuid::nil(),
            working_dir: None,
        })
        .await
        .unwrap_err();
    let ProviderError::Unavailable(msg) = err else {
        panic!("esperava Unavailable, veio {err:?}");
    };
    assert!(msg.contains("Antigravity pede login"), "{msg}");
    assert!(msg.contains("agy acp --login"), "{msg}");
    acp.shutdown().await.unwrap();
}

#[tokio::test]
async fn agente_que_morre_fecha_a_sessao_e_sobe_de_novo() {
    let acp = AcpProvider::new(fake(&[]));
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 1).await;
    say(&acp, &s, "morre").await;
    let (text, end) = collect(&mut s).await;
    assert_eq!(text, "tchau");
    // Canal fechado sem fim de turno (o Core registra a queda), ou falha
    // reportada pela resposta que nunca veio.
    assert!(
        matches!(end, None | Some(AgentEvent::Failed { .. })),
        "{end:?}"
    );

    // Próxima sessão: o processo sobe de novo.
    let mut again = session(&acp, 1).await;
    say(&acp, &again, "oi").await;
    assert_eq!(collect(&mut again).await.0, "Echo: oi");
    acp.shutdown().await.unwrap();
}

/// Ponte de teste: grava os pedidos e decide pela política.
struct PolicyBridge {
    engine: Mutex<PolicyEngine<RecordingAudit>>,
    root: std::path::PathBuf,
    seen: Mutex<Vec<AcpPermissionRequest>>,
}

impl std::fmt::Debug for PolicyBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PolicyBridge")
    }
}

#[async_trait]
impl AcpPermissionHandler for PolicyBridge {
    async fn authorize(&self, request: AcpPermissionRequest) -> AcpPermissionDecision {
        self.seen.lock().unwrap().push(request.clone());
        let Ok(parsed) = PolicyRequest::parse(ToolCall {
            session_id: request.ultron_session_id.unwrap_or_else(Uuid::nil),
            provider_id: request.provider_id,
            project: "demo".to_owned(),
            tool: format!("acp_{}", request.kind),
            input: request.input,
            root: self.root.clone(),
        }) else {
            return AcpPermissionDecision::Deny {
                reason: "entrada inválida".into(),
            };
        };
        match self.engine.lock().unwrap().decide(&parsed, epoch()) {
            PolicyDecision::Allow { .. } => AcpPermissionDecision::Allow,
            other => AcpPermissionDecision::Deny {
                reason: format!("{other:?}"),
            },
        }
    }
}

#[tokio::test]
async fn permissoes_passam_pela_politica_e_nunca_escolhem_permitir_sempre() {
    let dir = tempfile::tempdir().unwrap();
    let audit = RecordingAudit::new();
    let engine = PolicyEngine::try_new(
        PolicyConfig {
            profile: AutonomyProfile::Assisted,
            rules: vec![ToolRule {
                tool: "acp_read".to_owned(),
                risk: RiskLevel::L0,
                external_effect: false,
            }],
        },
        audit.clone(),
    )
    .unwrap();
    let bridge = Arc::new(PolicyBridge {
        engine: Mutex::new(engine),
        root: dir.path().to_path_buf(),
        seen: Mutex::new(Vec::new()),
    });

    // Leitura: a política permite, e o cliente escolhe "permitir uma vez".
    let read = AcpProvider::new(
        fake(&["--request-permission", "read"]).with_permission_handler(bridge.clone()),
    );
    read.initialize().await.unwrap();
    let mut s = session(&read, 42).await;
    say(&read, &s, "ler Cargo.toml").await;
    let (text, end) = collect(&mut s).await;
    assert_eq!(end, Some(AgentEvent::TurnCompleted));
    assert_eq!(text, "permitido:uma-vez");
    read.shutdown().await.unwrap();

    let first = bridge.seen.lock().unwrap()[0].clone();
    assert_eq!(first.provider_id, KIRO_ACP_ID);
    assert_eq!(first.ultron_session_id, Some(Uuid::from_u128(42)));
    assert_eq!(first.kind, "read");
    assert_eq!(first.title, "ferramenta read");
    assert_eq!(first.input["prompt"], "ler Cargo.toml");

    // Executar: sem regra, a política nega e o cliente escolhe "recusar".
    let exec = AcpProvider::new(
        fake(&["--request-permission", "execute"]).with_permission_handler(bridge.clone()),
    );
    exec.initialize().await.unwrap();
    let mut s = session(&exec, 42).await;
    say(&exec, &s, "rm -rf /").await;
    assert_eq!(collect(&mut s).await.0, "negado:nao");
    exec.shutdown().await.unwrap();
    assert_eq!(audit.entries().len(), 2, "as duas decisões são auditadas");

    // Negado sem opção de recusa oferecida: responde "cancelado".
    let no_reject = AcpProvider::new(
        fake(&["--request-permission", "execute", "--no-reject-option"])
            .with_permission_handler(bridge),
    );
    no_reject.initialize().await.unwrap();
    let mut s = session(&no_reject, 42).await;
    say(&no_reject, &s, "x").await;
    assert_eq!(collect(&mut s).await.1, Some(AgentEvent::Cancelled));
    no_reject.shutdown().await.unwrap();

    // Sem handler: nega sempre (fail-closed).
    let bare = AcpProvider::new(fake(&["--request-permission", "read"]));
    bare.initialize().await.unwrap();
    let mut s = session(&bare, 1).await;
    say(&bare, &s, "x").await;
    assert_eq!(collect(&mut s).await.0, "negado:nao");
    bare.shutdown().await.unwrap();
}

/// Handler que nunca decide (humano que não respondeu ao modal).
#[derive(Debug)]
struct NeverDecides;

#[async_trait]
impl AcpPermissionHandler for NeverDecides {
    async fn authorize(&self, _request: AcpPermissionRequest) -> AcpPermissionDecision {
        std::future::pending().await
    }
}

#[tokio::test]
async fn cancelar_com_aprovacao_pendente_responde_cancelado_ao_agente() {
    let acp = AcpProvider::new(
        fake(&["--request-permission", "edit"]).with_permission_handler(Arc::new(NeverDecides)),
    );
    acp.initialize().await.unwrap();
    let mut s = session(&acp, 1).await;
    say(&acp, &s, "editar").await;
    // A leitura segue enquanto a aprovação espera: o início da ferramenta chega.
    let started = tokio::time::timeout(LIMIT, s.events.recv()).await.unwrap();
    assert!(
        matches!(started, Some(AgentEvent::ToolStarted { .. })),
        "{started:?}"
    );
    acp.cancel(&s.session_id).await.unwrap();
    let (_, end) = collect(&mut s).await;
    assert_eq!(end, Some(AgentEvent::Cancelled));
    acp.shutdown().await.unwrap();
}
