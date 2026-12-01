//! Política do Ultron para agentes ACP (Kiro, Antigravity).
//!
//! Cada `session/request_permission` vira uma chamada `acp_<tipo>` (o `kind`
//! do ACP: `read`, `edit`, `execute`...) decidida pelo `PolicyEngine`, com a
//! mesma auditoria do resto. O que pede aprovação abre o mesmo modal do
//! Claude Code e do motor Nativo; aprovado, a aprovação é concedida para a
//! chamada exata e a política decide de novo.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::json;
use ultron_core::{ApprovalRequest, ApprovalResponse, UltronCore};
use ultron_providers::{AcpPermissionDecision, AcpPermissionHandler, AcpPermissionRequest};
use ultron_security::{
    AuditSink, AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest,
    RiskLevel, ScopeHandle, ToolCall, ToolRule, redact_json,
};

use crate::approval_server::ask_human;
use crate::approvals::UiApprovalGate;

/// Tipos de ferramenta do ACP (`ToolKind`). Qualquer outro vira `other`.
pub const ACP_KINDS: [&str; 10] = [
    "read",
    "search",
    "think",
    "switch_mode",
    "edit",
    "delete",
    "move",
    "execute",
    "fetch",
    "other",
];

/// Nome da regra para um `kind` do ACP.
pub fn acp_tool(kind: &str) -> String {
    let kind = if ACP_KINDS.contains(&kind) {
        kind
    } else {
        "other"
    };
    format!("acp_{kind}")
}

/// Regras padrão, no mesmo espírito das do Claude Code: ler e procurar são
/// consulta; trocar de modo e buscar na web são L1; mudar arquivos e rodar
/// comandos pedem aprovação; o que o agente não classifica também.
pub fn acp_tool_rules() -> Vec<ToolRule> {
    let rule = |kind: &str, risk: RiskLevel| ToolRule {
        tool: acp_tool(kind),
        risk,
        external_effect: false,
    };
    vec![
        rule("read", RiskLevel::L0),
        rule("search", RiskLevel::L0),
        rule("think", RiskLevel::L0),
        rule("switch_mode", RiskLevel::L1),
        rule("fetch", RiskLevel::L1),
        rule("edit", RiskLevel::L2),
        rule("delete", RiskLevel::L2),
        rule("move", RiskLevel::L2),
        rule("execute", RiskLevel::L2),
        rule("other", RiskLevel::L2),
    ]
}

/// Ponte `AcpPermissionHandler` → `PolicyEngine` + modal de aprovação.
pub struct AcpPolicy<A: AuditSink + Send + 'static> {
    core: UltronCore,
    gate: Arc<UiApprovalGate>,
    engine: Mutex<PolicyEngine<A>>,
    project: String,
    root: PathBuf,
    scope: ScopeHandle,
    wait: Duration,
}

impl<A: AuditSink + Send + 'static> std::fmt::Debug for AcpPolicy<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcpPolicy")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl<A: AuditSink + Send + 'static> AcpPolicy<A> {
    pub fn new(
        core: UltronCore,
        gate: Arc<UiApprovalGate>,
        profile: AutonomyProfile,
        audit: A,
        project: impl Into<String>,
        root: impl Into<PathBuf>,
        wait: Duration,
    ) -> Self {
        Self {
            core,
            gate,
            engine: Mutex::new(PolicyEngine::new(
                PolicyConfig {
                    profile,
                    rules: acp_tool_rules(),
                },
                audit,
            )),
            project: project.into(),
            root: root.into(),
            scope: ScopeHandle::default(),
            wait,
        }
    }

    /// Pastas liberadas para os caminhos que o agente usa (vazio: só `root`).
    pub fn with_scope(mut self, scope: ScopeHandle) -> Self {
        self.scope = scope;
        self
    }

    /// Troca o perfil de autonomia (vale para os próximos pedidos).
    pub fn replace_engine(&self, profile: AutonomyProfile, audit: A) {
        *self.engine.lock().unwrap_or_else(|e| e.into_inner()) = PolicyEngine::new(
            PolicyConfig {
                profile,
                rules: acp_tool_rules(),
            },
            audit,
        );
    }

    fn decide(&self, request: &PolicyRequest) -> PolicyDecision {
        let now = self.core.ports().clock.now();
        self.engine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .decide(request, now)
    }
}

fn deny(reason: impl Into<String>) -> AcpPermissionDecision {
    AcpPermissionDecision::Deny {
        reason: reason.into(),
    }
}

#[async_trait]
impl<A: AuditSink + Send + 'static> AcpPermissionHandler for AcpPolicy<A> {
    async fn authorize(&self, request: AcpPermissionRequest) -> AcpPermissionDecision {
        let Some(session_id) = request.ultron_session_id else {
            return deny("sessão do agente sem conversa do Ultron associada");
        };
        let tool = acp_tool(&request.kind);
        // A entrada vai num objeto (o ACP permite qualquer valor); caminhos
        // dentro dela continuam sendo conferidos contra as pastas liberadas.
        let input = json!({ "title": request.title, "input": request.input });
        let Ok(parsed) = PolicyRequest::parse_in(
            ToolCall {
                session_id,
                provider_id: request.provider_id.clone(),
                project: self.project.clone(),
                tool: tool.clone(),
                input: input.clone(),
                root: self.root.clone(),
            },
            &self.scope.get(),
        ) else {
            return deny(
                "entrada recusada (caminho fora das pastas liberadas, pasta protegida ou inválida)",
            );
        };

        let reason = match self.decide(&parsed) {
            PolicyDecision::Allow { .. } => return AcpPermissionDecision::Allow,
            PolicyDecision::Deny { reason } => return deny(reason),
            PolicyDecision::RequireApproval { reason, .. } => reason,
        };

        let approval = ApprovalRequest {
            approval_id: self.core.ports().ids.new_id(),
            session_id,
            provider_id: request.provider_id,
            tool: if request.title.is_empty() {
                tool
            } else {
                format!("{tool}: {}", request.title)
            },
            input: redact_json(&input),
            call_hash: parsed.call_hash(),
            reason: reason.to_owned(),
        };
        let approval_id = approval.approval_id;
        match ask_human(&self.core, &self.gate, approval, self.wait).await {
            ApprovalResponse::Approved => {
                let now = self.core.ports().clock.now();
                let mut engine = self.engine.lock().unwrap_or_else(|e| e.into_inner());
                let granted = engine.grant_pending_approval(
                    &parsed,
                    approval_id,
                    now,
                    chrono::Duration::minutes(5),
                );
                match granted.map(|_| engine.decide(&parsed, now)) {
                    Some(PolicyDecision::Allow { .. }) => AcpPermissionDecision::Allow,
                    _ => deny("aprovação não corresponde à chamada pendente"),
                }
            }
            ApprovalResponse::Denied => deny("negado pelo usuário"),
            ApprovalResponse::TimedOut => deny("aprovação expirou sem resposta"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tipos_desconhecidos_caem_em_other() {
        assert_eq!(acp_tool("read"), "acp_read");
        assert_eq!(acp_tool("execute"), "acp_execute");
        assert_eq!(acp_tool("rm -rf"), "acp_other");
        assert_eq!(acp_tool(""), "acp_other");
    }

    #[test]
    fn toda_regra_tem_um_tipo_e_todo_tipo_tem_regra() {
        let rules = acp_tool_rules();
        assert_eq!(rules.len(), ACP_KINDS.len());
        for kind in ACP_KINDS {
            assert!(rules.iter().any(|r| r.tool == acp_tool(kind)), "{kind}");
        }
    }
}
