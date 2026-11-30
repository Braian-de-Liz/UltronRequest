#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Testes de contrato e integração da Fase 9 — Kiro Provider (FR-015, NFR-012).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use ultron_providers::{
    AgentEvent, AgentMessage, AgentProvider, KiroAcpConfig, KiroAcpProvider,
    KiroPermissionDecision, KiroPermissionHandler, KiroPermissionRequest, ProviderError,
    ProviderMode, SessionConfig,
};
use ultron_security::{
    AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest, RiskLevel,
    ToolCall, ToolRule,
};
use ultron_testkit::{RecordingAudit, ScriptedAgent, ScriptedTurn, epoch, fake_acp_path};
use uuid::Uuid;

/// Suíte de contrato compartilhada que valida qualquer implementação de `AgentProvider`
/// (TDD.md, Fase 9: `ScriptedAgent` e `KiroAcpProvider` passam pela mesma suíte).
async fn run_agent_provider_contract_suite(provider: &dyn AgentProvider, expected_text: &str) {
    assert!(!provider.id().is_empty());
    provider.initialize().await.expect("initialize deve passar");

    let caps = provider
        .capabilities()
        .await
        .expect("capabilities deve passar");
    assert!(
        caps.streaming,
        "provedor deve suportar streaming na suíte padrão"
    );

    let mut session = provider
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(10),
            working_dir: None,
        })
        .await
        .expect("create_session deve passar");
    assert!(!session.session_id.is_empty());

    provider
        .send_message(
            &session.session_id,
            AgentMessage {
                text: "olá ultron".to_owned(),
            },
        )
        .await
        .expect("send_message deve passar");

    let mut collected = String::new();
    let mut completed = false;
    while let Some(ev) = session.events.recv().await {
        match ev {
            AgentEvent::TextDelta { text } => collected.push_str(&text),
            AgentEvent::TurnCompleted => {
                completed = true;
                break;
            }
            _ => {}
        }
    }
    assert!(completed, "turno deve emitir TurnCompleted");
    assert_eq!(collected, expected_text);

    // Sessão inexistente retorna SessionNotFound.
    let err = provider
        .send_message(
            "sessao-inexistente",
            AgentMessage {
                text: "oi".to_owned(),
            },
        )
        .await
        .expect_err("sessão desconhecida deve falhar");
    assert!(matches!(err, ProviderError::SessionNotFound(_)));

    provider.shutdown().await.expect("shutdown deve passar");
}

#[tokio::test]
async fn shared_contract_suite_passes_for_scripted_agent_and_kiro_acp() {
    let scripted = ScriptedAgent::new("scripted-contract");
    scripted.push_turn(ScriptedTurn::text(&["Echo: ", "olá ultron"]));
    run_agent_provider_contract_suite(&scripted, "Echo: olá ultron").await;

    let kiro =
        KiroAcpProvider::new(KiroAcpConfig::new(fake_acp_path()).with_args::<[&str; 0], &str>([]));
    assert_eq!(kiro.mode(), ProviderMode::Managed);
    run_agent_provider_contract_suite(&kiro, "Echo: olá ultron").await;
}

#[tokio::test]
async fn capability_negotiation_degrades_gracefully_when_capabilities_are_missing() {
    let kiro = KiroAcpProvider::new(KiroAcpConfig::new(fake_acp_path()).with_args([
        "--no-resume",
        "--no-mcp",
        "--no-streaming",
    ]));

    // NFR-012: capacidade ausente não falha na inicialização — gera degradação documentada.
    kiro.initialize()
        .await
        .expect("initialize deve suceder mesmo com capacidades reduzidas");

    let caps = kiro.capabilities().await.unwrap();
    assert!(!caps.session_resume);
    assert!(!caps.mcp_support);
    assert!(!caps.streaming);

    let report = kiro
        .negotiation_report()
        .await
        .expect("relatório de negociação deve estar disponível");
    assert_eq!(report.protocol_version, "1.0");
    assert!(
        report
            .degradations
            .iter()
            .any(|d| d.contains("session_resume")),
        "degradação de session_resume deve ser documentada"
    );
    assert!(
        report
            .degradations
            .iter()
            .any(|d| d.contains("mcp_support")),
        "degradação de mcp_support deve ser documentada"
    );

    // Chamar resume quando não negociado devolve Unsupported (sem derrubar o processo).
    let err = kiro
        .resume("kiro-sess-1")
        .await
        .expect_err("resume sem capacidade negociada deve devolver Unsupported");
    assert_eq!(err, ProviderError::Unsupported("session_resume"));

    kiro.shutdown().await.unwrap();
}

struct PolicyPermissionBridge {
    engine: Mutex<PolicyEngine<RecordingAudit>>,
    session_id: Uuid,
    root: std::path::PathBuf,
}

impl std::fmt::Debug for PolicyPermissionBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PolicyPermissionBridge")
            .field("session_id", &self.session_id)
            .finish()
    }
}

#[async_trait]
impl KiroPermissionHandler for PolicyPermissionBridge {
    async fn authorize(&self, request: KiroPermissionRequest) -> KiroPermissionDecision {
        let call = ToolCall {
            session_id: self.session_id,
            provider_id: "kiro-acp".to_owned(),
            project: "ultron-demo".to_owned(),
            tool: request.tool,
            input: request.input,
            root: self.root.clone(),
        };
        let Ok(policy_req) = PolicyRequest::parse(call) else {
            return KiroPermissionDecision::Deny {
                reason: "chamada rejeitada na validação de entrada/caminho".to_owned(),
            };
        };
        let mut engine = self.engine.lock().unwrap();
        match engine.decide(&policy_req, epoch()) {
            PolicyDecision::Allow { .. } => KiroPermissionDecision::Allow,
            PolicyDecision::Deny { reason } => KiroPermissionDecision::Deny {
                reason: reason.to_owned(),
            },
            PolicyDecision::RequireApproval { reason, .. } => KiroPermissionDecision::Deny {
                reason: format!("aprovação humana pendente: {reason}"),
            },
        }
    }
}

#[tokio::test]
async fn kiro_permission_requests_are_routed_through_policy_engine() {
    let dir = tempfile::tempdir().unwrap();
    let audit = RecordingAudit::new();
    let config = PolicyConfig {
        profile: AutonomyProfile::Assisted,
        rules: vec![ToolRule {
            tool: "read_file".to_owned(),
            risk: RiskLevel::L1,
            external_effect: false,
        }],
    };
    let engine = PolicyEngine::try_new(config, audit.clone()).unwrap();
    let handler = Arc::new(PolicyPermissionBridge {
        engine: Mutex::new(engine),
        session_id: Uuid::from_u128(42),
        root: dir.path().to_path_buf(),
    });

    // 1. Ferramenta permitida (`read_file`, L1) -> PolicyEngine aprova e Kiro executa.
    let kiro_allow = KiroAcpProvider::new(
        KiroAcpConfig::new(fake_acp_path())
            .with_args(["--request-permission", "read_file"])
            .with_permission_handler(handler.clone()),
    );
    kiro_allow.initialize().await.unwrap();
    let mut sess = kiro_allow
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(42),
            working_dir: None,
        })
        .await
        .unwrap();
    kiro_allow
        .send_message(
            &sess.session_id,
            AgentMessage {
                text: "ler Cargo.toml".to_owned(),
            },
        )
        .await
        .unwrap();

    let mut saw_tool_started = false;
    let mut text = String::new();
    while let Some(ev) = sess.events.recv().await {
        match ev {
            AgentEvent::ToolStarted { name, .. } if name == "read_file" => saw_tool_started = true,
            AgentEvent::TextDelta { text: t } => text.push_str(&t),
            AgentEvent::TurnCompleted => break,
            _ => {}
        }
    }
    assert!(saw_tool_started, "tool autorizada deve executar");
    assert_eq!(text, "permitido:read_file");
    kiro_allow.shutdown().await.unwrap();

    // 2. Ferramenta não listada (`delete_repo`) -> PolicyEngine nega (deny-by-default).
    let kiro_deny = KiroAcpProvider::new(
        KiroAcpConfig::new(fake_acp_path())
            .with_args(["--request-permission", "delete_repo"])
            .with_permission_handler(handler),
    );
    kiro_deny.initialize().await.unwrap();
    let mut sess2 = kiro_deny
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(42),
            working_dir: None,
        })
        .await
        .unwrap();
    kiro_deny
        .send_message(
            &sess2.session_id,
            AgentMessage {
                text: "apagar tudo".to_owned(),
            },
        )
        .await
        .unwrap();

    let mut saw_forbidden_tool = false;
    let mut text2 = String::new();
    while let Some(ev) = sess2.events.recv().await {
        match ev {
            AgentEvent::ToolStarted { .. } => saw_forbidden_tool = true,
            AgentEvent::TextDelta { text: t } => text2.push_str(&t),
            AgentEvent::TurnCompleted => break,
            _ => {}
        }
    }
    assert!(!saw_forbidden_tool, "tool negada nunca deve executar");
    assert_eq!(text2, "negado:delete_repo");
    assert_eq!(
        audit.entries().len(),
        2,
        "ambas decisões devem ser auditadas"
    );
    kiro_deny.shutdown().await.unwrap();

    // 3. Sem handler configurado -> fail-closed (negação automática).
    let kiro_no_handler = KiroAcpProvider::new(
        KiroAcpConfig::new(fake_acp_path()).with_args(["--request-permission", "read_file"]),
    );
    kiro_no_handler.initialize().await.unwrap();
    let mut sess3 = kiro_no_handler
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(43),
            working_dir: None,
        })
        .await
        .unwrap();
    kiro_no_handler
        .send_message(
            &sess3.session_id,
            AgentMessage {
                text: "tentar sem policy".to_owned(),
            },
        )
        .await
        .unwrap();
    let mut text3 = String::new();
    while let Some(ev) = sess3.events.recv().await {
        match ev {
            AgentEvent::TextDelta { text: t } => text3.push_str(&t),
            AgentEvent::TurnCompleted => break,
            _ => {}
        }
    }
    assert_eq!(text3, "negado:read_file");
    kiro_no_handler.shutdown().await.unwrap();
}

#[tokio::test]
async fn kiro_session_cancel_and_resume_work_with_fake_acp() {
    let kiro =
        KiroAcpProvider::new(KiroAcpConfig::new(fake_acp_path()).with_args::<[&str; 0], &str>([]));
    kiro.initialize().await.unwrap();
    let mut sess = kiro
        .create_session(SessionConfig {
            ultron_session_id: Uuid::from_u128(50),
            working_dir: None,
        })
        .await
        .unwrap();

    kiro.cancel(&sess.session_id).await.unwrap();
    let ev = sess.events.recv().await.expect("deve receber Cancelled");
    assert_eq!(ev, AgentEvent::Cancelled);

    let mut resumed = kiro.resume(&sess.session_id).await.unwrap();
    assert_eq!(resumed.session_id, sess.session_id);
    kiro.send_message(
        &resumed.session_id,
        AgentMessage {
            text: "retomado".to_owned(),
        },
    )
    .await
    .unwrap();

    let mut text = String::new();
    while let Some(ev) = resumed.events.recv().await {
        match ev {
            AgentEvent::TextDelta { text: t } => text.push_str(&t),
            AgentEvent::TurnCompleted => break,
            _ => {}
        }
    }
    assert_eq!(text, "Echo: retomado");
    kiro.shutdown().await.unwrap();
}
