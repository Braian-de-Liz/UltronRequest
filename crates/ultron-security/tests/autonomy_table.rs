#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Tabela de decisão completa dos perfis de autonomia (Plano Diretor 10.2, FR-020, TDD Fase 10).
//!
//! Valida todas as 32 combinações de:
//! - 4 perfis (`Observer`, `Assisted`, `TrustedProject`, `AutonomousSandbox`)
//! - 4 níveis de risco (`L0`, `L1`, `L2`, `L3`)
//! - 2 estados de efeito externo (`false`, `true`)

use chrono::{TimeZone, Utc};
use serde_json::json;
use ultron_security::{
    AuditDecision, AuditEntry, AuditError, AuditSink, AutonomyProfile, PolicyConfig, PolicyEngine,
    PolicyRequest, RiskLevel, ToolCall, ToolRule,
};
use uuid::Uuid;

struct NullAudit;

impl AuditSink for NullAudit {
    fn record(&mut self, _entry: &AuditEntry) -> Result<(), AuditError> {
        Ok(())
    }
}

#[test]
fn autonomy_profiles_match_complete_decision_table() {
    let dir = tempfile::tempdir().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();

    use AuditDecision::{Allow, Deny, RequireApproval};
    use AutonomyProfile::{Assisted, AutonomousSandbox, Observer, TrustedProject};
    use RiskLevel::{L0, L1, L2, L3};

    // Matriz canônica (perfil, risco, efeito_externo) -> decisão esperada.
    let table: &[(AutonomyProfile, RiskLevel, bool, AuditDecision)] = &[
        // Observer: apenas L0 sem efeito externo é permitido; todo o resto é negado.
        (Observer, L0, false, Allow),
        (Observer, L0, true, Deny),
        (Observer, L1, false, Deny),
        (Observer, L1, true, Deny),
        (Observer, L2, false, Deny),
        (Observer, L2, true, Deny),
        (Observer, L3, false, Deny),
        (Observer, L3, true, Deny),
        // Assisted: L0/L1 sem efeito externo permitidos; efeito externo ou L2 pedem aprovação; L3 negado.
        (Assisted, L0, false, Allow),
        (Assisted, L0, true, RequireApproval),
        (Assisted, L1, false, Allow),
        (Assisted, L1, true, RequireApproval),
        (Assisted, L2, false, RequireApproval),
        (Assisted, L2, true, RequireApproval),
        (Assisted, L3, false, Deny),
        (Assisted, L3, true, Deny),
        // TrustedProject: mesmas garantias de aprovação para L2/efeito externo e negação para L3.
        (TrustedProject, L0, false, Allow),
        (TrustedProject, L0, true, RequireApproval),
        (TrustedProject, L1, false, Allow),
        (TrustedProject, L1, true, RequireApproval),
        (TrustedProject, L2, false, RequireApproval),
        (TrustedProject, L2, true, RequireApproval),
        (TrustedProject, L3, false, Deny),
        (TrustedProject, L3, true, Deny),
        // AutonomousSandbox: permite L2 interno sem aprovação, mas efeito externo SEMPRE exige aprovação (invariante 5).
        (AutonomousSandbox, L0, false, Allow),
        (AutonomousSandbox, L0, true, RequireApproval),
        (AutonomousSandbox, L1, false, Allow),
        (AutonomousSandbox, L1, true, RequireApproval),
        (AutonomousSandbox, L2, false, Allow),
        (AutonomousSandbox, L2, true, RequireApproval),
        (AutonomousSandbox, L3, false, Deny),
        (AutonomousSandbox, L3, true, Deny),
    ];

    assert_eq!(
        table.len(),
        32,
        "todas as 32 combinações devem estar cobertas"
    );

    for &(profile, risk, external_effect, expected) in table {
        let cfg = PolicyConfig {
            profile,
            rules: vec![ToolRule {
                tool: "op".to_owned(),
                risk,
                external_effect,
            }],
        };
        let mut engine = PolicyEngine::try_new(cfg, NullAudit).unwrap();
        let req = PolicyRequest::parse(ToolCall {
            session_id: Uuid::from_u128(1),
            provider_id: "native".to_owned(),
            project: "ultron".to_owned(),
            tool: "op".to_owned(),
            input: json!({}),
            root: dir.path().to_path_buf(),
        })
        .unwrap();

        let decision = engine.decide(&req, now);
        assert_eq!(
            decision.kind(),
            expected,
            "falha na tabela de decisão para profile={profile:?}, risk={risk:?}, external_effect={external_effect}"
        );
    }
}
