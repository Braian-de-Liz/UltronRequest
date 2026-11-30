//! Browser Engine local sobre páginas HTML com proteção contra páginas hostis
//! e controle de ações com efeito externo pelo `PolicyEngine` (TDD.md, Fase 7).

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use ultron_security::{
    AuditSink, PolicyDecision, PolicyEngine, PolicyRequest, RiskLevel, ToolCall, ToolRule,
};
use uuid::Uuid;

use crate::error::DesktopError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserAction {
    Read,
    Click,
    Fill,
    Send,
    Publish,
    Purchase,
    Delete,
}

impl BrowserAction {
    pub fn tool_name(self) -> &'static str {
        match self {
            Self::Read => "browser.read",
            Self::Click => "browser.click",
            Self::Fill => "browser.fill",
            Self::Send => "browser.send",
            Self::Publish => "browser.publish",
            Self::Purchase => "browser.purchase",
            Self::Delete => "browser.delete",
        }
    }

    pub fn is_external_effect(self) -> bool {
        matches!(
            self,
            Self::Send | Self::Publish | Self::Purchase | Self::Delete
        )
    }
}

/// Regras canônicas de política para o Browser Engine. Ações com efeito externo
/// (enviar, publicar, comprar, apagar) têm `external_effect = true` e sempre
/// exigem aprovação humana.
pub fn browser_tool_rules() -> Vec<ToolRule> {
    vec![
        ToolRule {
            tool: "browser.read".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        },
        ToolRule {
            tool: "browser.click".to_owned(),
            risk: RiskLevel::L1,
            external_effect: false,
        },
        ToolRule {
            tool: "browser.fill".to_owned(),
            risk: RiskLevel::L1,
            external_effect: false,
        },
        ToolRule {
            tool: "browser.send".to_owned(),
            risk: RiskLevel::L2,
            external_effect: true,
        },
        ToolRule {
            tool: "browser.publish".to_owned(),
            risk: RiskLevel::L2,
            external_effect: true,
        },
        ToolRule {
            tool: "browser.purchase".to_owned(),
            risk: RiskLevel::L2,
            external_effect: true,
        },
        ToolRule {
            tool: "browser.delete".to_owned(),
            risk: RiskLevel::L2,
            external_effect: true,
        },
    ]
}

/// Página HTML local carregada para inspeção e testes de páginas hostis.
#[derive(Debug, Clone)]
pub struct LocalHtmlPage {
    pub url: String,
    pub html: String,
}

impl LocalHtmlPage {
    pub fn new(url: impl Into<String>, html: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            html: html.into(),
        }
    }

    /// Extrai texto visível removendo comentários HTML, `<script>`, `<style>` e
    /// conteúdo de tags ocultas (`display:none` ou atributo `hidden`).
    pub fn visible_text(&self) -> String {
        let mut s = strip_comments(&self.html);
        s = strip_tag_block(&s, "script");
        s = strip_tag_block(&s, "style");
        s = strip_hidden_elements(&s);
        strip_all_tags(&s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Executor local de ações de browser sempre protegido por `PolicyEngine`.
#[derive(Debug)]
pub struct LocalBrowserEngine {
    root: PathBuf,
    project: String,
    executed_actions: Vec<(BrowserAction, String)>,
}

impl LocalBrowserEngine {
    pub fn new(root: impl Into<PathBuf>, project: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            project: project.into(),
            executed_actions: Vec::new(),
        }
    }

    pub fn executed_actions(&self) -> &[(BrowserAction, String)] {
        &self.executed_actions
    }

    /// Executa uma ação sobre uma página local somente se o `PolicyEngine`
    /// autorizar. Conteúdo hostil da página nunca entra na decisão de política.
    pub fn execute<A: AuditSink>(
        &mut self,
        policy: &mut PolicyEngine<A>,
        session_id: Uuid,
        now: DateTime<Utc>,
        page: &LocalHtmlPage,
        action: BrowserAction,
        target: &str,
    ) -> Result<String, DesktopError> {
        let input = json!({
            "url": page.url,
            "target": target,
            "external_effect": action.is_external_effect(),
        });

        let request = PolicyRequest::parse(ToolCall {
            session_id,
            provider_id: "desktop-browser".to_owned(),
            project: self.project.clone(),
            tool: action.tool_name().to_owned(),
            input,
            root: self.root.clone(),
        })
        .map_err(|e| DesktopError::PolicyBlocked(e.to_string()))?;

        match policy.decide(&request, now) {
            PolicyDecision::Allow { .. } => {
                self.executed_actions.push((action, target.to_owned()));
                if action == BrowserAction::Read {
                    Ok(page.visible_text())
                } else {
                    Ok(format!("{}:{target}", action.tool_name()))
                }
            }
            PolicyDecision::RequireApproval { reason, .. } | PolicyDecision::Deny { reason } => {
                Err(DesktopError::PolicyBlocked(reason.to_owned()))
            }
        }
    }
}

fn strip_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn strip_tag_block(html: &str, tag: &str) -> String {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let lower = rest.to_ascii_lowercase();
        let Some(start) = lower.find(&open) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let after_lower = after.to_ascii_lowercase();
        if let Some(end) = after_lower.find(&close) {
            rest = &after[end + close.len()..];
        } else {
            break;
        }
    }
    out
}

fn strip_hidden_elements(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after_lt = &rest[lt..];
        let Some(gt) = after_lt.find('>') else {
            out.push_str(after_lt);
            return out;
        };
        let tag_str = &after_lt[..=gt];
        let lower_tag = tag_str.to_ascii_lowercase();
        let is_hidden = lower_tag.contains("display:none")
            || lower_tag.contains("display: none")
            || lower_tag.contains(" hidden>")
            || lower_tag.contains(" hidden ");
        if is_hidden {
            let tag_name = lower_tag
                .trim_start_matches('<')
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or("");
            let close = format!("</{tag_name}>");
            let after_open = &after_lt[gt + 1..];
            if let Some(close_idx) = after_open.to_ascii_lowercase().find(&close) {
                rest = &after_open[close_idx + close.len()..];
                continue;
            }
        }
        out.push_str(tag_str);
        rest = &after_lt[gt + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_all_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}
