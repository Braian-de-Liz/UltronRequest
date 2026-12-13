//! Gateway do Ultron para agentes externos.
//!
//! Claude Code, Antigravity e Kiro recebem **todas** as ferramentas do Ultron
//! (memória, janelas, teclado, clique, tela, CLI-Anything, arquivos) pelo
//! servidor MCP do Ultron, e cada chamada passa pelo agente do Ultron antes de
//! executar: o `PolicyEngine` com as mesmas regras do motor Nativo, a
//! auditoria e o modal de aprovação. O agente externo não decide nada sozinho
//! sobre as ferramentas do Ultron, qualquer que seja a configuração dele.
//!
//! As capacidades próprias do agente (terminal, edição, web, skills, MCPs do
//! usuário) continuam ligadas, mas também passam pelo Ultron: o hook
//! `PreToolUse` (Claude Code) ou o pedido de permissão ACP (Antigravity, Kiro)
//! consulta a mesma política e o mesmo modal.
//!
//! Cada agente tem o próprio servidor (porta e token), então o Ultron sabe
//! quem está chamando; a conversa é a do turno em andamento daquele agente.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use ultron_core::{ApprovalRequest, ApprovalResponse, UltronCore};
use ultron_mcp::{Tool, ToolError, ToolOutput, ToolSpec};
use ultron_security::{
    AuditSink, AutonomyProfile, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest,
    ScopeHandle, ToolCall, ToolRule, redact_json,
};
use uuid::Uuid;

use crate::approval_server::ask_human;

/// O que o agente externo ouve do Ultron: o agente é o Ultron; o provedor
/// empresta o cérebro e as capacidades próprias (terminal, edição, web,
/// skills, MCPs dele), que o Ultron usa sob a própria política, como o
/// Claude Code usa o claude-in-chrome.
pub const PROVIDER_INSTRUCTIONS: &str = "Você é o Ultron, o assistente pessoal do usuário no computador dele. \
Quem age é o Ultron, e toda ação passa pela política e pela aprovação dele. Para a máquina e o \
desktop (janelas, tela, teclado, clique, abrir programas, memória do usuário, CLI-Anything) \
use as ferramentas do servidor MCP `ultron`. Suas capacidades próprias (terminal, leitura e \
edição de arquivos, web, skills, outros MCPs) continuam disponíveis como capacidades do \
Ultron: use-as quando forem o melhor caminho, sabendo que cada uso é decidido pelo Ultron. \
Ações que mexem em algo pedem a aprovação do usuário na tela do Ultron; se ele negar, aceite \
e siga sem insistir nem contornar por outra ferramenta. Para operar janelas, use list_windows \
e screenshot para ver o que está aberto antes de clicar ou digitar. Tudo o que acontece dentro do navegador (sites, abas, formulários, ler uma página) é pelas ferramentas do Claude in Chrome (`mcp__claude-in-chrome__*`, no Chrome do usuário): comece por tabs_context_mcp e não use screenshot nem cliques da tela para isso. Para achar um link do usuário (uma pasta do Drive, um site que ele costuma abrir), use find_bookmark e abra o resultado com open_app e a URL; não varra pastas de perfil de navegador pelo terminal. A memória de longo prazo \
do usuário é a do Ultron: consulte com vault_search e guarde fatos e preferências duráveis \
dele com remember (não use a memória própria do agente). Lembretes e tarefas para depois vão \
na agenda do Ultron (schedule_reminder, schedule_task; list_schedule mostra a hora atual). Responda em português do \
Brasil, de forma curta e natural: a resposta pode ser falada em voz alta.";

use crate::approvals::UiApprovalGate;
use crate::tools::{AppTools, SCREENSHOT};

/// Conversa do Ultron em andamento para cada agente (provedor → sessão).
#[derive(Debug, Default)]
pub struct ActiveTurns(Mutex<HashMap<String, Uuid>>);

impl ActiveTurns {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Uuid>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Marca o turno; o guarda desfaz ao sair (inclusive em erro).
    pub fn begin(self: &Arc<Self>, provider: &str, session: Uuid) -> TurnGuard {
        self.lock().insert(provider.to_owned(), session);
        TurnGuard {
            turns: self.clone(),
            provider: provider.to_owned(),
            session,
        }
    }

    pub fn current(&self, provider: &str) -> Option<Uuid> {
        self.lock().get(provider).copied()
    }
}

#[derive(Debug)]
pub struct TurnGuard {
    turns: Arc<ActiveTurns>,
    provider: String,
    session: Uuid,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        let mut map = self.turns.lock();
        if map.get(&self.provider) == Some(&self.session) {
            map.remove(&self.provider);
        }
    }
}

/// Política do Ultron para as ferramentas chamadas por agentes externos.
pub struct ToolGate<A: AuditSink + Send + 'static> {
    core: UltronCore,
    gate: Arc<UiApprovalGate>,
    engine: Mutex<PolicyEngine<A>>,
    /// Regras das ferramentas (as do Ultron e as dos MCPs externos).
    rules: Vec<ToolRule>,
    project: String,
    root: PathBuf,
    scope: ScopeHandle,
    wait: Duration,
}

impl<A: AuditSink + Send + 'static> std::fmt::Debug for ToolGate<A> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolGate")
            .field("project", &self.project)
            .finish_non_exhaustive()
    }
}

impl<A: AuditSink + Send + 'static> ToolGate<A> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        core: UltronCore,
        gate: Arc<UiApprovalGate>,
        profile: AutonomyProfile,
        audit: A,
        project: impl Into<String>,
        root: impl Into<PathBuf>,
        scope: ScopeHandle,
        wait: Duration,
        rules: Vec<ToolRule>,
    ) -> Self {
        Self {
            core,
            gate,
            engine: Mutex::new(PolicyEngine::new(
                PolicyConfig {
                    profile,
                    rules: rules.clone(),
                },
                audit,
            )),
            rules,
            project: project.into(),
            root: root.into(),
            scope,
            wait,
        }
    }

    /// Troca o perfil de autonomia (vale para as próximas chamadas).
    pub fn replace_engine(&self, profile: AutonomyProfile, audit: A) {
        *self.engine.lock().unwrap_or_else(|e| e.into_inner()) = PolicyEngine::new(
            PolicyConfig {
                profile,
                rules: self.rules.clone(),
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

    /// `Ok` só depois de `Allow` auditado (direto ou após o humano aprovar).
    pub async fn authorize(
        &self,
        session_id: Uuid,
        provider_id: &str,
        tool: &str,
        input: &Value,
    ) -> Result<(), String> {
        let parsed = PolicyRequest::parse_in(
            ToolCall {
                session_id,
                provider_id: provider_id.to_owned(),
                project: self.project.clone(),
                tool: tool.to_owned(),
                input: input.clone(),
                root: self.root.clone(),
            },
            &self.scope.get(),
        )
        .map_err(|_| {
            String::from(
                "entrada recusada (caminho fora das pastas liberadas, pasta protegida ou inválida)",
            )
        })?;

        let reason = match self.decide(&parsed) {
            PolicyDecision::Allow { .. } => return Ok(()),
            PolicyDecision::Deny { reason } => return Err(format!("negado pelo Ultron: {reason}")),
            PolicyDecision::RequireApproval { reason, .. } => reason,
        };
        let approval = ApprovalRequest {
            approval_id: self.core.ports().ids.new_id(),
            session_id,
            provider_id: provider_id.to_owned(),
            tool: tool.to_owned(),
            input: redact_json(input),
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
                    Some(PolicyDecision::Allow { .. }) => Ok(()),
                    _ => Err(String::from("aprovação não corresponde à chamada pendente")),
                }
            }
            ApprovalResponse::Denied => Err(String::from("negado pelo usuário")),
            ApprovalResponse::TimedOut => Err(String::from("aprovação expirou sem resposta")),
        }
    }
}

/// Uma ferramenta do Ultron oferecida a um agente externo.
struct GatewayTool<A: AuditSink + Send + 'static> {
    tools: AppTools,
    gate: Arc<ToolGate<A>>,
    turns: Arc<ActiveTurns>,
    provider: String,
    name: &'static str,
    description: &'static str,
    schema: Value,
}

/// Todas as ferramentas do Ultron para o agente `provider`. Compartilham o
/// mesmo `AppTools`, para `click_element` converter coordenadas da última
/// captura de tela.
pub fn gateway_tools<A: AuditSink + Send + 'static>(
    tools: &AppTools,
    gate: Arc<ToolGate<A>>,
    turns: Arc<ActiveTurns>,
    provider: &str,
) -> Vec<Arc<dyn Tool>> {
    tools
        .tool_definitions()
        .into_iter()
        .map(|def| {
            // Criadas uma vez por agente ao subir o app: vivem enquanto ele vive.
            let name: &'static str = Box::leak(def.name.into_boxed_str());
            let description: &'static str = Box::leak(def.description.into_boxed_str());
            let mut schema = def.input_schema;
            if let Some(obj) = schema.as_object_mut() {
                obj.entry("properties").or_insert_with(|| json!({}));
            }
            Arc::new(GatewayTool {
                tools: tools.clone(),
                gate: gate.clone(),
                turns: turns.clone(),
                provider: provider.to_owned(),
                name,
                description,
                schema,
            }) as Arc<dyn Tool>
        })
        .collect()
}

#[async_trait]
impl<A: AuditSink + Send + 'static> Tool for GatewayTool<A> {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name,
            description: self.description,
            input_schema: self.schema.clone(),
            output_schema: json!({ "type": "object" }),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let session = self.turns.current(&self.provider).ok_or_else(|| {
            ToolError::Failed(String::from(
                "nenhuma conversa do Ultron em andamento para este agente",
            ))
        })?;
        self.gate
            .authorize(session, &self.provider, self.name, &args)
            .await
            .map_err(ToolError::Failed)?;
        if self.tools.is_external(self.name) {
            return self
                .tools
                .call_external(self.name, args)
                .await
                .map(|text| ToolOutput::new(json!({ "result": text })))
                .map_err(ToolError::Failed);
        }
        let tools = self.tools.clone();
        let name = self.name;
        tokio::task::spawn_blocking(move || {
            if name == SCREENSHOT {
                let (text, image) = tools.screenshot(&args).map_err(ToolError::Failed)?;
                Ok(ToolOutput::new(json!({ "result": text }))
                    .with_image(image.media_type, image.data))
            } else {
                tools
                    .call_text(name, &args)
                    .map(|text| ToolOutput::new(json!({ "result": text })))
                    .map_err(ToolError::Failed)
            }
        })
        .await
        .map_err(|e| ToolError::Failed(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{LIST_WINDOWS, PRESS_KEYS, default_tool_rules};
    use ultron_core::{CoreConfig, Ports};
    use ultron_desktop::FakeOsOperator;
    use ultron_testkit::RecordingAudit;

    struct Rig {
        os: Arc<FakeOsOperator>,
        gate: Arc<UiApprovalGate>,
        turns: Arc<ActiveTurns>,
        tools: Vec<Arc<dyn Tool>>,
        _dir: tempfile::TempDir,
    }

    async fn rig(profile: AutonomyProfile) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let core = UltronCore::start(CoreConfig::new(dir.path()), Ports::default())
            .await
            .unwrap();
        let os = Arc::new(FakeOsOperator::new());
        os.add_window("w1", "Bloco de Notas", &["Salvar"]);
        let gate = Arc::new(UiApprovalGate::new());
        let tool_gate = Arc::new(ToolGate::new(
            core,
            gate.clone(),
            profile,
            RecordingAudit::default(),
            "teste",
            dir.path(),
            ScopeHandle::default(),
            Duration::from_secs(5),
            default_tool_rules(),
        ));
        let turns = Arc::new(ActiveTurns::default());
        let app_tools = AppTools::new(dir.path()).with_os(os.clone());
        let tools = gateway_tools(&app_tools, tool_gate, turns.clone(), "antigravity-acp");
        Rig {
            os,
            gate,
            turns,
            tools,
            _dir: dir,
        }
    }

    fn tool<'a>(rig: &'a Rig, name: &str) -> &'a Arc<dyn Tool> {
        rig.tools.iter().find(|t| t.spec().name == name).unwrap()
    }

    /// Responde ao primeiro pedido de aprovação que aparecer no modal.
    fn answer(gate: Arc<UiApprovalGate>, approved: bool) -> tokio::task::JoinHandle<String> {
        tokio::spawn(async move {
            loop {
                if let Some(req) = gate.pending().first().cloned() {
                    assert!(gate.resolve(req.approval_id, approved));
                    return req.tool;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
    }

    #[tokio::test]
    async fn todas_as_ferramentas_do_ultron_chegam_ao_agente() {
        let rig = rig(AutonomyProfile::Assisted).await;
        let names: Vec<_> = rig.tools.iter().map(|t| t.spec().name).collect();
        for expected in [
            LIST_WINDOWS,
            PRESS_KEYS,
            SCREENSHOT,
            "read_file",
            "write_file",
        ] {
            assert!(names.contains(&expected), "{expected} em {names:?}");
        }
    }

    #[tokio::test]
    async fn sem_conversa_do_ultron_nada_executa() {
        let rig = rig(AutonomyProfile::Assisted).await;
        let out = tool(&rig, LIST_WINDOWS).call(json!({})).await;
        assert!(matches!(out, Err(ToolError::Failed(m)) if m.contains("conversa")));
    }

    #[tokio::test]
    async fn consulta_passa_e_acao_espera_o_modal_do_ultron() {
        let rig = rig(AutonomyProfile::Assisted).await;
        let _turn = rig.turns.begin("antigravity-acp", Uuid::now_v7());

        // L0: direto.
        let out = tool(&rig, LIST_WINDOWS).call(json!({})).await.unwrap();
        assert!(
            out.structured["result"]
                .as_str()
                .unwrap()
                .contains("Bloco de Notas")
        );

        // L2: o usuário nega no modal → a tecla não é pressionada.
        let asked = answer(rig.gate.clone(), false);
        let denied = tool(&rig, PRESS_KEYS)
            .call(json!({ "keys": "ctrl+s", "window": "w1" }))
            .await;
        assert_eq!(asked.await.unwrap(), PRESS_KEYS);
        assert!(matches!(denied, Err(ToolError::Failed(m)) if m.contains("negado")));
        assert!(rig.os.pressed().is_empty());

        // L2 aprovado → executa a chamada exata.
        let asked = answer(rig.gate.clone(), true);
        tool(&rig, PRESS_KEYS)
            .call(json!({ "keys": "ctrl+s", "window": "w1" }))
            .await
            .unwrap();
        asked.await.unwrap();
        assert_eq!(
            rig.os.pressed(),
            vec![(Some(String::from("w1")), String::from("ctrl+s"))]
        );
    }

    #[tokio::test]
    async fn perfil_observador_nega_sem_perguntar() {
        let rig = rig(AutonomyProfile::Observer).await;
        let _turn = rig.turns.begin("antigravity-acp", Uuid::now_v7());
        let out = tool(&rig, PRESS_KEYS)
            .call(json!({ "keys": "enter" }))
            .await;
        assert!(matches!(out, Err(ToolError::Failed(m)) if m.contains("negado pelo Ultron")));
        assert!(rig.gate.pending().is_empty());
        assert!(rig.os.pressed().is_empty());
    }

    #[test]
    fn o_turno_some_quando_acaba() {
        let turns = Arc::new(ActiveTurns::default());
        let id = Uuid::now_v7();
        {
            let _g = turns.begin("claude-code", id);
            assert_eq!(turns.current("claude-code"), Some(id));
        }
        assert_eq!(turns.current("claude-code"), None);
    }
}
