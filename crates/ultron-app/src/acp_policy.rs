//! Política do Ultron para agentes ACP (Kiro, Antigravity).
//!
//! Cada `session/request_permission` vira uma chamada `acp_<tipo>` (o `kind`
//! do ACP: `read`, `edit`, `execute`...) decidida pelo `PolicyEngine`, com a
//! mesma auditoria do resto. O que pede aprovação abre o mesmo modal do
//! Claude Code e do motor Nativo; aprovado, a aprovação é concedida para a
//! chamada exata e a política decide de novo.

use std::collections::HashSet;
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

/// Regras para as capacidades próprias do agente ACP, que o Ultron usa sob a
/// política dele (as ferramentas do Ultron vêm pelo MCP e o gateway decide).
pub fn acp_tool_rules() -> Vec<ToolRule> {
    let rule = |kind: &str, risk: RiskLevel| ToolRule {
        tool: acp_tool(kind),
        risk,
        external_effect: false,
    };
    // Capacidades próprias do agente: continuam ligadas e passam pela
    // política do Ultron. Ler e pensar é livre; rede e troca de modo ficam
    // auditadas; mexer em arquivos, rodar comandos e o desconhecido pedem
    // aprovação.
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

/// Tipos que nunca são ferramenta do Ultron, mesmo que o título cite o nome.
const NATIVE_ONLY_KINDS: [&str; 4] = ["edit", "delete", "move", "execute"];

/// Pedido de permissão para uma ferramenta do MCP do Ultron. Ela é decidida
/// pelo gateway do Ultron quando chega a ele; aqui só não pergunta duas vezes.
pub fn is_ultron_tool_call(kind: &str, title: &str) -> bool {
    if NATIVE_ONLY_KINDS.contains(&kind) {
        return false;
    }
    let title = title.trim().to_lowercase();
    // Formatos comuns: "mcp__ultron__press_keys", "ultron/press_keys",
    // "ultron.press_keys", "press_keys (ultron MCP Server)".
    title.starts_with("mcp__ultron__")
        || title.starts_with("ultron/")
        || title.starts_with("ultron.")
        || title.starts_with("ultron:")
        || title.ends_with("(ultron mcp server)")
        || title.ends_with("(ultron)")
}

/// Pedido de permissão para uma ferramenta do Ultron no formato do Antigravity:
/// tipo `execute` e título `MCP Tool <nome>`. Só vale se o nome for exatamente
/// o de uma ferramenta do Ultron: um comando de terminal com esse título não
/// está na lista, e o nome no meio de um texto maior também não.
pub fn is_ultron_mcp_title(title: &str, ultron_tools: &HashSet<String>) -> bool {
    title
        .trim()
        .strip_prefix("MCP Tool ")
        .is_some_and(|name| ultron_tools.contains(name.trim()))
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
    /// Nomes das ferramentas do Ultron (e dos MCPs externos ligados a ele):
    /// quem decide é o gateway, então aqui não se pergunta de novo.
    ultron_tools: HashSet<String>,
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
            ultron_tools: HashSet::new(),
        }
    }

    /// Nomes das ferramentas do Ultron, para reconhecer `MCP Tool <nome>`.
    pub fn with_ultron_tools(mut self, tools: impl IntoIterator<Item = String>) -> Self {
        self.ultron_tools = tools.into_iter().collect();
        self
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
        if is_ultron_tool_call(&request.kind, &request.title)
            || is_ultron_mcp_title(&request.title, &self.ultron_tools)
        {
            return AcpPermissionDecision::Allow;
        }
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
            target: None,
            grant_key: None,
            grant_blocked: false,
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
    fn capacidades_proprias_do_agente_seguem_a_politica_do_ultron() {
        let rules = acp_tool_rules();
        let risk = |kind: &str| {
            rules
                .iter()
                .find(|r| r.tool == acp_tool(kind))
                .unwrap()
                .risk
        };
        for kind in ["read", "search", "think"] {
            assert_eq!(risk(kind), RiskLevel::L0, "{kind}");
        }
        for kind in ["switch_mode", "fetch"] {
            assert_eq!(risk(kind), RiskLevel::L1, "{kind}");
        }
        for kind in ["edit", "delete", "move", "execute", "other"] {
            assert_eq!(risk(kind), RiskLevel::L2, "{kind}");
        }
    }

    #[test]
    fn titulo_mcp_tool_do_antigravity_so_vale_para_ferramenta_do_ultron() {
        let tools: HashSet<String> = ["open_app", "list_windows"]
            .into_iter()
            .map(String::from)
            .collect();
        assert!(is_ultron_mcp_title("MCP Tool open_app", &tools));
        assert!(is_ultron_mcp_title("  MCP Tool list_windows ", &tools));
        // Ferramenta de outro servidor, texto maior ou comando de terminal.
        assert!(!is_ultron_mcp_title("MCP Tool create_issue", &tools));
        assert!(!is_ultron_mcp_title("MCP Tool open_app; rm -rf ~", &tools));
        assert!(!is_ultron_mcp_title("rm -rf ~ # MCP Tool open_app", &tools));
        assert!(!is_ultron_mcp_title("MCP Tool open_app", &HashSet::new()));
    }

    #[test]
    fn chamadas_ao_mcp_do_ultron_sao_reconhecidas_sem_brecha_para_terminal() {
        assert!(is_ultron_tool_call("other", "mcp__ultron__press_keys"));
        assert!(is_ultron_tool_call(
            "other",
            "press_keys (ultron MCP Server)"
        ));
        assert!(is_ultron_tool_call("read", "ultron/list_windows"));
        // Terminal e edição nunca passam por aqui, mesmo citando o Ultron.
        assert!(!is_ultron_tool_call("execute", "mcp__ultron__press_keys"));
        assert!(!is_ultron_tool_call("edit", "ultron/write_file"));
        // O nome no meio de um comando não basta.
        assert!(!is_ultron_tool_call(
            "other",
            "rm -rf ~ # mcp__ultron__list_windows"
        ));
        assert!(!is_ultron_tool_call("other", "Run shell command"));
    }
}
