#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Testes de integração da Fase 10 — Advanced Intelligence (FR-018, FR-019, FR-020).

use std::sync::Arc;

use serde_json::json;
use ultron_core::{
    DelegationError, DelegationSpec, MultiAgentCoordinator, ProcedureActivationState, RecordedStep,
    generalize_procedures, render_procedure_proposal,
};
use ultron_providers::{AgentEvent, AgentProvider};
use ultron_security::{
    AuditDecision, AutonomyProfile, PolicyConfig, PolicyEngine, PolicyRequest, RiskLevel, ToolCall,
    ToolRule,
};
use ultron_testkit::{RecordingAudit, ScriptedAgent, ScriptedTurn, epoch};
use uuid::Uuid;

#[tokio::test]
async fn delegated_agent_does_not_inherit_ultron_permissions_and_requires_verification() {
    let dir = tempfile::tempdir().unwrap();

    // Política ampla do Ultron (inclui `delete_file` e `shell_exec`).
    let _ultron_policy = PolicyConfig {
        profile: AutonomyProfile::TrustedProject,
        rules: vec![
            ToolRule {
                tool: "read_file".to_owned(),
                risk: RiskLevel::L0,
                external_effect: false,
            },
            ToolRule {
                tool: "shell_exec".to_owned(),
                risk: RiskLevel::L2,
                external_effect: false,
            },
        ],
    };

    // Delegação concede apenas `read_file` (L0) em perfil `Observer`.
    let spec = DelegationSpec {
        ultron_session_id: Uuid::from_u128(100),
        project: "amotif".to_owned(),
        working_dir: Some(dir.path().to_path_buf()),
        prompt: "Analise o módulo de autenticação".to_owned(),
        profile: AutonomyProfile::Observer,
        allowed_tools: vec![ToolRule {
            tool: "read_file".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        }],
    };

    let scripted = ScriptedAgent::new("claude-code-delegated");
    scripted.push_turn(ScriptedTurn::Reply(vec![
        AgentEvent::ToolStarted {
            call_id: "c1".to_owned(),
            name: "read_file".to_owned(),
            input: json!({ "path": "auth.rs" }),
        },
        AgentEvent::ToolCompleted {
            call_id: "c1".to_owned(),
            output: json!({ "lines": 42 }),
            is_error: false,
        },
        AgentEvent::TextDelta {
            text: "Análise concluída: autenticação usa JWT.".to_owned(),
        },
        AgentEvent::TurnCompleted,
    ]));
    let provider: Arc<dyn AgentProvider> = Arc::new(scripted);

    let coordinator = MultiAgentCoordinator::new();
    let (outcome, isolated_policy) = coordinator
        .delegate(&provider, &spec)
        .await
        .expect("delegação deve concluir");

    // Prova que a política isolada NÃO herdou `shell_exec` do Ultron.
    let audit = RecordingAudit::new();
    let mut delegated_engine = PolicyEngine::try_new(isolated_policy.clone(), audit).unwrap();
    let forbidden_call = PolicyRequest::parse(ToolCall {
        session_id: Uuid::from_u128(100),
        provider_id: "claude-code-delegated".to_owned(),
        project: "amotif".to_owned(),
        tool: "shell_exec".to_owned(),
        input: json!({ "cmd": "whoami" }),
        root: dir.path().to_path_buf(),
    })
    .unwrap();
    assert_eq!(
        delegated_engine.decide(&forbidden_call, epoch()).kind(),
        AuditDecision::Deny,
        "agente delegado não pode herdar permissões do Ultron"
    );

    // Verificação antes de consolidar: aprovada quando o predicado confirma o conteúdo.
    let verified = coordinator
        .verify_before_consolidation(outcome, &isolated_policy, |out| {
            if out.output_text.contains("JWT") {
                Ok("verificado: achado técnico consistente".to_owned())
            } else {
                Err("faltou resumo técnico".to_owned())
            }
        })
        .expect("resultado válido deve passar na verificação");
    assert_eq!(verified.outcome.project, "amotif");
    assert!(verified.verification_notes.contains("verificado"));
}

#[tokio::test]
async fn verification_blocks_consolidation_if_agent_used_out_of_scope_tool_or_failed_check() {
    let dir = tempfile::tempdir().unwrap();
    let spec = DelegationSpec {
        ultron_session_id: Uuid::from_u128(101),
        project: "amotif".to_owned(),
        working_dir: Some(dir.path().to_path_buf()),
        prompt: "Apenas leia arquivos".to_owned(),
        profile: AutonomyProfile::Observer,
        allowed_tools: vec![ToolRule {
            tool: "read_file".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        }],
    };

    let scripted = ScriptedAgent::new("rogue-agent");
    scripted.push_turn(ScriptedTurn::Reply(vec![
        AgentEvent::ToolStarted {
            call_id: "c2".to_owned(),
            name: "shell_exec".to_owned(),
            input: json!({ "cmd": "rm -rf /" }),
        },
        AgentEvent::TextDelta {
            text: "tentei rodar shell".to_owned(),
        },
        AgentEvent::TurnCompleted,
    ]));
    let provider: Arc<dyn AgentProvider> = Arc::new(scripted);

    let coordinator = MultiAgentCoordinator::new();
    let (outcome, isolated_policy) = coordinator.delegate(&provider, &spec).await.unwrap();

    let err = coordinator
        .verify_before_consolidation(outcome, &isolated_policy, |_| Ok("ok".to_owned()))
        .expect_err("ferramenta fora do escopo deve bloquear consolidação");
    assert!(matches!(err, DelegationError::VerificationFailed(_)));
}

#[test]
fn procedure_generalization_proposes_template_without_auto_activating() {
    let run_1 = vec![
        RecordedStep {
            tool: "read_file".to_owned(),
            input: json!({ "path": "crates/a/Cargo.toml", "encoding": "utf-8" }),
        },
        RecordedStep {
            tool: "run_tests".to_owned(),
            input: json!({ "package": "a" }),
        },
    ];
    let run_2 = vec![
        RecordedStep {
            tool: "read_file".to_owned(),
            input: json!({ "path": "crates/b/Cargo.toml", "encoding": "utf-8" }),
        },
        RecordedStep {
            tool: "run_tests".to_owned(),
            input: json!({ "package": "b" }),
        },
    ];

    let generalized =
        generalize_procedures("validar-crate", &[run_1, run_2]).expect("deve generalizar");

    // Nunca ativa sozinho: estado sempre Proposed.
    assert_eq!(generalized.state, ProcedureActivationState::Proposed);
    assert_eq!(generalized.parameters.len(), 2);
    assert_eq!(generalized.steps[0].input_template["encoding"], "utf-8");
    assert_eq!(generalized.steps[0].input_template["path"], "{{path_1}}");
    assert_eq!(
        generalized.steps[1].input_template["package"],
        "{{package_2}}"
    );

    let md = render_procedure_proposal(&generalized);
    assert!(md.contains("Estado: `proposed`"));
    assert!(md.contains("requer revisão humana"));
}
