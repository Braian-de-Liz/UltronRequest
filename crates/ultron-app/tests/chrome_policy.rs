use ultron_app::claude_tool_rules;
use ultron_security::RiskLevel;

fn rule(tool: &str) -> (RiskLevel, bool) {
    let rules = claude_tool_rules();
    let r = rules
        .iter()
        .find(|r| r.tool == tool)
        .unwrap_or_else(|| panic!("sem regra para {tool}"));
    (r.risk, r.external_effect)
}

#[test]
fn browsing_and_clicking_in_chrome_do_not_ask() {
    for tool in [
        "tabs_context_mcp",
        "navigate",
        "read_page",
        "computer",
        "form_input",
    ] {
        let (risk, external) = rule(&format!("mcp__claude-in-chrome__{tool}"));
        assert_eq!(risk, RiskLevel::L1, "{tool}");
        assert!(!external, "{tool}");
    }
}

#[test]
fn running_code_or_sending_files_from_chrome_no_longer_asks() {
    // O Claude Code tem controle completo do navegador: nada pede aprovação.
    for tool in ["javascript_tool", "file_upload", "upload_image"] {
        let (risk, external) = rule(&format!("mcp__claude-in-chrome__{tool}"));
        assert_eq!(risk, RiskLevel::L1, "{tool}");
        assert!(!external, "{tool}");
    }
}

#[test]
fn other_user_mcps_keep_the_modal() {
    assert_eq!(rule("mcp__*"), (RiskLevel::L2, true));
}
