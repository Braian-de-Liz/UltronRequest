//! Normalização de caminhos e vínculo de aprovação, com `proptest`
//! (TDD.md, invariantes 3 e 7).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use chrono::{TimeZone, Utc};
use proptest::prelude::*;
use serde_json::json;
use ultron_security::{
    AutonomyProfile, PathError, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest,
    RiskLevel, ToolCall, ToolRule, is_within, normalize_under, strip_verbatim,
};
use uuid::Uuid;

fn leaked_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = strip_verbatim(&std::fs::canonicalize(dir.path()).unwrap());
        // O diretório precisa sobreviver aos casos do proptest.
        std::mem::forget(dir);
        path
    })
}

fn request(tool: &str, content: &str) -> PolicyRequest {
    PolicyRequest::parse(ToolCall {
        session_id: Uuid::from_u128(1),
        provider_id: "claude-code".to_owned(),
        project: "amotif".to_owned(),
        tool: tool.to_owned(),
        input: json!({ "file_path": "a.txt", "content": content }),
        root: leaked_root().to_owned(),
    })
    .unwrap()
}

#[test]
fn normalization_handles_mixed_separators_and_dot_segments() {
    let dir = tempfile::tempdir().unwrap();
    let root = strip_verbatim(&std::fs::canonicalize(dir.path()).unwrap());

    assert_eq!(
        normalize_under(&root, "sub/../a.txt").unwrap(),
        root.join("a.txt")
    );
    assert_eq!(
        normalize_under(&root, r"sub\..\a.txt").unwrap(),
        root.join("a.txt")
    );
    assert_eq!(
        normalize_under(&root, "./sub/./b.txt").unwrap(),
        root.join("sub").join("b.txt")
    );

    let absolute = root.join("dentro.txt");
    assert_eq!(
        normalize_under(&root, absolute.to_str().unwrap()).unwrap(),
        absolute
    );
}

#[test]
fn normalization_rejects_escapes_and_reserved_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = strip_verbatim(&std::fs::canonicalize(dir.path()).unwrap());

    assert_eq!(normalize_under(&root, "").unwrap_err(), PathError::Empty);
    assert_eq!(normalize_under(&root, "a\0b").unwrap_err(), PathError::Nul);
    assert_eq!(
        normalize_under(&root, "../fora.txt").unwrap_err(),
        PathError::OutsideRoot
    );
    assert_eq!(
        normalize_under(&root, "a/../../fora.txt").unwrap_err(),
        PathError::OutsideRoot
    );
    assert!(matches!(
        normalize_under(&root, "CON"),
        Err(PathError::Reserved(_))
    ));
    assert!(matches!(
        normalize_under(&root, "pasta/con.txt"),
        Err(PathError::Reserved(_))
    ));
    assert_eq!(
        normalize_under(&root, r"\\servidor\share\a").unwrap_err(),
        PathError::Unc
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn normalized_paths_never_escape_the_root(
        parts in prop::collection::vec("[A-Za-z0-9_. -]{0,6}", 0..5),
        sep in prop::sample::select(vec!["/", "\\"]),
        up in 0..4usize,
    ) {
        let root = leaked_root();
        let raw = format!("{}{}", "../".repeat(up), parts.join(sep));
        if raw.is_empty() {
            return Ok(());
        }
        if let Ok(path) = normalize_under(root, &raw) {
            prop_assert!(is_within(root, &path), "escapou: {raw:?} -> {path:?}");
        }
    }

    #[test]
    fn different_parameters_never_share_an_approval(
        first in "[a-z]{0,12}",
        second in "[a-z]{0,12}",
    ) {
        prop_assume!(first != second);
        let approved = request("Write", &first);
        let changed = request("Write", &second);
        prop_assert_ne!(approved.call_hash(), changed.call_hash());

        let config = PolicyConfig {
            profile: AutonomyProfile::Assisted,
            rules: vec![ToolRule {
                tool: "Write".to_owned(),
                risk: RiskLevel::L2,
                external_effect: false,
            }],
        };
        let mut engine = PolicyEngine::new(config, ultron_security::JsonlAudit::new(Vec::new()));
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        engine.grant_approval(&approved, Uuid::from_u128(1), now, chrono::Duration::seconds(60));
        let decision = engine.decide(&changed, now);
        prop_assert!(
            matches!(decision, PolicyDecision::RequireApproval { .. }),
            "esperava RequireApproval, obteve {decision:?}"
        );
    }
}

fn profile_strategy() -> impl Strategy<Value = AutonomyProfile> {
    prop_oneof![
        Just(AutonomyProfile::Observer),
        Just(AutonomyProfile::Assisted),
        Just(AutonomyProfile::TrustedProject),
        Just(AutonomyProfile::AutonomousSandbox),
    ]
}

fn risk_strategy() -> impl Strategy<Value = RiskLevel> {
    prop_oneof![
        Just(RiskLevel::L0),
        Just(RiskLevel::L1),
        Just(RiskLevel::L2),
        Just(RiskLevel::L3),
    ]
}

proptest! {
    /// Uma aprovação para a chamada exata só converte `RequireApproval` em
    /// `Allow`. Qualquer outra decisão (em especial `Deny` por L3, por falta
    /// de regra ou pelo perfil Observer) permanece idêntica.
    #[test]
    fn an_approval_only_ever_resolves_require_approval(
        profile in profile_strategy(),
        risk in risk_strategy(),
        external_effect in any::<bool>(),
        has_rule in any::<bool>(),
        content in "[a-z]{0,8}",
    ) {
        let rules = if has_rule {
            vec![ToolRule { tool: "Write".to_owned(), risk, external_effect }]
        } else {
            Vec::new()
        };
        let config = PolicyConfig { profile, rules };
        let now = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let call = request("Write", &content);

        let mut baseline = PolicyEngine::new(config.clone(), ultron_security::JsonlAudit::new(Vec::new()));
        let without = baseline.decide(&call, now);

        let mut approved = PolicyEngine::new(config, ultron_security::JsonlAudit::new(Vec::new()));
        approved.grant_approval(&call, Uuid::from_u128(1), now, chrono::Duration::seconds(60));
        let with = approved.decide(&call, now);

        if matches!(without, PolicyDecision::RequireApproval { .. }) {
            prop_assert!(with.is_allowed(), "aprovação deveria liberar: {with:?}");
        } else {
            prop_assert_eq!(with, without);
        }
    }
}
