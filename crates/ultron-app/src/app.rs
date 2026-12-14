//! `UltronApp`: o que a interface chama. Sobe o Core com dados persistentes,
//! registra os provedores encontrados na máquina e liga memória, MCP,
//! operador de sistema e voz. Nada aqui depende de Tauri: o app desktop e a
//! ponte HTTP de desenvolvimento são cascas finas por cima.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use serde_json::{Value, json};
use tokio::sync::watch;
use ultron_core::{
    CoreConfig, CoreError, NativeConfig, NativeEngine, NativeError, Ports, UltronCore,
};
use ultron_desktop::{NativeOsOperator, NativeSystemControl};
use ultron_events::{Subscriber, types};
use ultron_providers::{
    AcpConfig, AcpMcpServer, AcpProvider, AcpStdioServer, CLAUDE_CODE_ID, ClaudeCodeConfig,
    ClaudeCodeProvider, HttpLlmConfig, HttpLlmProvider, LlmProvider,
};
use ultron_security::{
    AutonomyProfile, JsonlAudit, PolicyConfig, PolicyEngine, RiskLevel, ScopeHandle, ToolRule,
};
use uuid::Uuid;

use crate::acp_policy::AcpPolicy;
use crate::agenda::{AGENDA_FILE, Agenda, AgendaItem, AgendaKind, Repeat, parse_when};
use crate::approval_server::{ApprovalServer, start_approval_server};
use crate::approvals::UiApprovalGate;
use crate::config::{AppConfig, McpServerSettings, NativeApi};
use crate::dto::{
    AgendaItemDto, AppStatus, ApprovalDto, AuditDto, EmergencyStopDto, FoldersDto, GrantDto,
    GraphDto, GraphEdgeDto, GraphNodeDto, McpServerDto, MessageDto, ProviderDto, SessionDto,
    SpeechDto, TurnDto, UiEvent, VaultStatus, VoiceStatus,
};
use crate::external_mcp::ExternalMcps;
use crate::gateway::{ActiveTurns, ToolGate, gateway_tools};
use crate::input_policy::InputPolicy;
use crate::memory::{
    McpHandle, SharedVault, VaultContext, open_vault, start_mcp, write_claude_mcp_config,
    write_private,
};
use crate::procedures::{Procedures, ProceduresDto};
use crate::recall::{ConversationMemory, Summarizer, Utterance};
use crate::timeline::{EVENT_MEMORY_SAVED, TimelineDto};
use crate::tools::AppTools;
use crate::voice::{CommandStt, CommandTts, decode_wav, detect_tts, speak_blocking};

/// Id do motor Nativo na interface.
pub const NATIVE_ID: &str = "native-engine";

/// Persona e regras do motor Nativo (achado A8).
pub const PERSONA: &str = "Você é o Ultron, um assistente que roda no computador do usuário. \
Responda em português do Brasil, de forma direta e sem enrolação. \
Use as ferramentas para olhar o projeto e a memória em vez de supor. \
Nunca diga que fez algo que não fez: se uma ferramenta falhou ou foi negada, diga isso. \
Escrever arquivos e abrir programas passam pela aprovação do usuário; \
se ele negar, explique o que faria e não tente contornar. \
Quando o usuário contar algo durável sobre ele (preferências, nomes, onde ficam as coisas) \
ou pedir para lembrar, guarde com a ferramenta remember.";

const POLICY_AUDIT_FILE: &str = "policy-audit.jsonl";
/// Mesmo sem nada agendado, o laço da agenda acorda de vez em quando (o
/// relógio pode ter mudado, o computador pode ter dormido).
const AGENDA_IDLE_CHECK: std::time::Duration = std::time::Duration::from_secs(30);
pub const EVENT_REMINDER: &str = "agenda.reminder";
pub const EVENT_TASK_STARTED: &str = "agenda.task_started";
pub const EVENT_TASK_DONE: &str = "agenda.task_done";
pub const EVENT_VOICE_PROGRESS: &str = "voice.install_progress";
pub const EVENT_VOICE_DONE: &str = "voice.install_done";
pub const EVENT_PIPER_PROGRESS: &str = "voice.piper_progress";
pub const EVENT_PIPER_DONE: &str = "voice.piper_done";

/// Voz do Piper escolhida (padrão: `pt_BR-faber-medium`).
fn piper_voice_name(voice: &crate::config::VoiceSettings) -> String {
    voice
        .piper_voice
        .clone()
        .unwrap_or_else(|| crate::piper_setup::DEFAULT_VOICE.to_owned())
}
/// Onde o Piper guarda o programa e as vozes.
fn piper_base(voice: &crate::config::VoiceSettings, data_dir: &std::path::Path) -> PathBuf {
    voice
        .piper_dir
        .clone()
        .unwrap_or_else(|| data_dir.to_path_buf())
}
/// Pasta de memória (dentro dos dados do app) quando não há ULTRON_VAULT.
pub const DEFAULT_VAULT_DIR: &str = "memoria";
/// Quanto um comando do Claude Code espera pela decisão humana.
const APPROVAL_WAIT_SECS: u64 = 300;

type NativeAudit = JsonlAudit<File>;
type AcpHandler = Arc<AcpPolicy<NativeAudit>>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(transparent)]
    Native(#[from] NativeError),
    #[error("{0}")]
    Unavailable(String),
    #[error("{0}")]
    Invalid(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone)]
pub struct UltronApp {
    inner: Arc<Inner>,
}

struct Inner {
    core: UltronCore,
    config: AppConfig,
    data_dir: PathBuf,
    root: PathBuf,
    /// Pastas liberadas, compartilhadas com o Nativo, os agentes ACP e (pelo
    /// arquivo `SCOPE_FILE`) o hook do Claude Code.
    scope: ScopeHandle,
    extra_folders: Mutex<Vec<PathBuf>>,
    providers: Vec<ProviderDto>,
    native: Option<Arc<NativeEngine<NativeAudit>>>,
    native_cancels: Mutex<HashMap<Uuid, watch::Sender<bool>>>,
    approvals: Arc<UiApprovalGate>,
    vault: Option<SharedVault>,
    vault_status: VaultStatus,
    profile: Mutex<AutonomyProfile>,
    claude_policy: Option<PathBuf>,
    mcp: Option<McpHandle>,
    _approval_server: Option<ApprovalServer>,
    /// Transcrição; muda quando o Ultron baixa a voz sozinho.
    stt: std::sync::RwLock<Option<CommandStt>>,
    installing_voice: std::sync::atomic::AtomicBool,
    /// Voz de saída em uso; muda quando o usuário troca o motor.
    tts: std::sync::RwLock<Option<Arc<CommandTts>>>,
    /// Voz do sistema (ou o `tts_command` do config): a escolha padrão e o
    /// retorno quando o Piper falha.
    system_tts: Option<Arc<CommandTts>>,
    /// `system`, `piper` ou `custom` (`tts_command` no config).
    tts_engine: std::sync::RwLock<&'static str>,
    installing_piper: std::sync::atomic::AtomicBool,
    cli_tools: Vec<String>,
    /// Políticas dos agentes ACP, para acompanhar a troca de perfil.
    acp_policies: Vec<AcpHandler>,
    /// Política das ferramentas do Ultron chamadas por agentes externos.
    gateway: Arc<ToolGate<NativeAudit>>,
    /// Conversa em andamento de cada agente externo.
    turns: Arc<ActiveTurns>,
    /// Regras das ferramentas (Ultron + MCPs externos).
    tool_rules: Vec<ToolRule>,
    /// MCPs externos ligados ao Ultron.
    external: Arc<ExternalMcps>,
    /// Servidores MCP dos agentes ACP (vivos enquanto o app vive).
    _agent_mcps: Vec<McpHandle>,
    /// Resumo automático das conversas no vault.
    conversation_memory: Option<Arc<ConversationMemory>>,
    /// Lembretes e tarefas agendadas.
    agenda: Arc<Agenda>,
    /// Gravação e procedimentos salvos.
    procedures: Arc<Procedures>,
    /// Parada de emergência: ligada, as ferramentas que agem no computador
    /// não executam até a próxima mensagem do usuário.
    halted: Arc<std::sync::atomic::AtomicBool>,
}

impl std::fmt::Debug for UltronApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UltronApp")
            .field("data_dir", &self.inner.data_dir)
            .finish_non_exhaustive()
    }
}

/// Procura um executável no PATH.
///
/// No Windows, só vale arquivo com extensão executável (`PATHEXT`, nessa
/// ordem): o `npm` deixa ao lado do `claude.cmd` um script de shell sem
/// extensão, que o Windows não roda (erro 193).
pub fn which(program: &str) -> Option<PathBuf> {
    let exts = executable_exts();
    let pick = |base: &Path| -> Option<PathBuf> {
        if exts.is_empty() {
            return base.is_file().then(|| base.to_path_buf());
        }
        if has_executable_ext(base, &exts) && base.is_file() {
            return Some(base.to_path_buf());
        }
        exts.iter().find_map(|ext| {
            let mut name = base.as_os_str().to_owned();
            name.push(ext);
            let path = PathBuf::from(name);
            path.is_file().then_some(path)
        })
    };
    let candidate = Path::new(program);
    if candidate.components().count() > 1 {
        return pick(candidate);
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).find_map(|dir| pick(&dir.join(program)))
}

/// Extensões executáveis do sistema (vazio fora do Windows).
fn executable_exts() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let raw = std::env::var("PATHEXT").unwrap_or_else(|_| String::from(".COM;.EXE;.BAT;.CMD"));
    let exts: Vec<String> = raw
        .split(';')
        .map(str::trim)
        .filter(|e| e.starts_with('.') && e.len() > 1)
        .map(str::to_ascii_lowercase)
        // Scripts que o CreateProcess não roda sozinho ficam de fora.
        .filter(|e| matches!(e.as_str(), ".com" | ".exe" | ".bat" | ".cmd"))
        .collect();
    if exts.is_empty() {
        vec![String::from(".exe"), String::from(".cmd")]
    } else {
        exts
    }
}

fn has_executable_ext(path: &Path, exts: &[String]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| x[1..].eq_ignore_ascii_case(e)))
}

/// Regras da política para as ferramentas do Claude Code, aplicadas pelo
/// `ultron-hook` antes de cada uso.
/// Ferramentas que aceitam aprovação com prazo: as que pedem aprovação mas
/// não têm efeito externo. O terminal fica de fora (um comando pode fazer
/// qualquer coisa), e regras por prefixo também.
pub fn grantable_tools<'a>(rules: impl IntoIterator<Item = &'a ToolRule>) -> Vec<String> {
    rules
        .into_iter()
        .filter(|r| !r.external_effect && !r.tool.ends_with('*') && r.tool != "Bash")
        .map(|r| r.tool.clone())
        .collect()
}

const CHROME_PREFIX: &str = "mcp__claude-in-chrome__";
const CHROME_FREE_TOOLS: &[&str] = &[
    "tabs_context_mcp",
    "tabs_create_mcp",
    "tabs_close_mcp",
    "navigate",
    "read_page",
    "get_page_text",
    "find",
    "computer",
    "form_input",
    "browser_batch",
    "shortcuts_list",
    "shortcuts_execute",
    "read_console_messages",
    "read_network_requests",
    "list_connected_browsers",
    "select_browser",
    "switch_browser",
    "resize_window",
    "gif_creator",
];
// Também livres: o Claude Code tem controle completo do navegador do usuário.
const CHROME_OPEN_TOOLS: &[&str] = &["javascript_tool", "file_upload", "upload_image"];

pub fn claude_tool_rules() -> Vec<ToolRule> {
    let rule = |tool: &str, risk: RiskLevel, external_effect: bool| ToolRule {
        tool: tool.to_owned(),
        risk,
        external_effect,
    };
    // Capacidades próprias do Claude Code: continuam ligadas, como
    // capacidades do Ultron, e cada uso passa pela política dele (hook
    // PreToolUse + modal). Ler e planejar é livre; rede e subagentes ficam
    // auditados; escrever, editar e o terminal pedem aprovação.
    let mut rules = vec![
        rule("Read", RiskLevel::L0, false),
        rule("Glob", RiskLevel::L0, false),
        rule("Grep", RiskLevel::L0, false),
        rule("LS", RiskLevel::L0, false),
        rule("NotebookRead", RiskLevel::L0, false),
        rule("TodoWrite", RiskLevel::L0, false),
        rule("BashOutput", RiskLevel::L0, false),
        rule("ExitPlanMode", RiskLevel::L0, false),
        rule("Skill", RiskLevel::L1, false),
        rule("Task", RiskLevel::L1, false),
        rule("WebFetch", RiskLevel::L1, false),
        rule("WebSearch", RiskLevel::L1, false),
        rule("KillShell", RiskLevel::L1, false),
        rule("KillBash", RiskLevel::L1, false),
        rule("SlashCommand", RiskLevel::L1, false),
        rule("Edit", RiskLevel::L2, false),
        rule("MultiEdit", RiskLevel::L2, false),
        rule("Write", RiskLevel::L2, false),
        rule("NotebookEdit", RiskLevel::L2, false),
        rule("Bash", RiskLevel::L2, false),
        // MCPs do próprio usuário no Claude Code (GitHub, Gmail...): podem
        // ter efeito fora da máquina, então sempre modal.
        rule("mcp__*", RiskLevel::L2, true),
    ];
    // Navegador do usuário pela extensão Claude in Chrome: o Claude Code tem
    // controle completo (navegar, ler, clicar, digitar, rodar código na
    // página e enviar arquivos). Tudo passa direto, só auditado.
    for tool in CHROME_FREE_TOOLS.iter().chain(CHROME_OPEN_TOOLS) {
        rules.push(rule(
            &format!("{CHROME_PREFIX}{tool}"),
            RiskLevel::L1,
            false,
        ));
    }
    // Ferramentas do Ultron por MCP (inclusive as dos MCPs externos ligados
    // ao Ultron): quem decide é o gateway do Ultron (política + modal),
    // dentro do servidor; o hook só deixa a chamada chegar até ele, para não
    // pedir aprovação duas vezes.
    rules.push(rule("mcp__ultron__*", RiskLevel::L0, false));
    rules
}

fn profile_str(profile: AutonomyProfile) -> &'static str {
    match profile {
        AutonomyProfile::Observer => "observer",
        AutonomyProfile::Assisted => "assisted",
        AutonomyProfile::TrustedProject => "trusted_project",
        AutonomyProfile::AutonomousSandbox => "autonomous_sandbox",
    }
}

pub fn parse_profile(text: &str) -> Option<AutonomyProfile> {
    serde_json::from_value(Value::String(text.to_owned())).ok()
}

impl UltronApp {
    /// Sobe tudo. Nada opcional derruba o app: o que falta aparece no status.
    pub async fn start(config: AppConfig, data_dir: impl Into<PathBuf>) -> Result<Self, AppError> {
        let data_dir: PathBuf = data_dir.into();
        std::fs::create_dir_all(&data_dir)?;
        // Pasta de trabalho: a configurada, senão a pessoal. Não depende de
        // onde o app foi aberto (pelo menu Iniciar seria a pasta do programa).
        let home = crate::scope::home_dir();
        let root = match (&config.project_root, &home) {
            (Some(root), _) => root.clone(),
            (None, Some(home)) => home.clone(),
            (None, None) => std::env::current_dir()?,
        };
        let root = std::fs::canonicalize(&root).map_err(|e| {
            AppError::Invalid(format!(
                "pasta de trabalho inválida ({}): {e}",
                root.display()
            ))
        })?;
        let scope = ScopeHandle::new(crate::scope::build_scope(
            home.as_deref(),
            &root,
            &config.extra_folders,
            &data_dir,
        ));
        let scope_path = data_dir.join(crate::scope::SCOPE_FILE);
        crate::scope::write_scope_file(&scope_path, &scope.get())?;

        let mut core_config = CoreConfig::new(&data_dir);
        core_config.turn_timeout =
            std::time::Duration::from_secs(config.claude.turn_timeout_secs.max(30));
        let core = UltronCore::start(core_config, Ports::default()).await?;
        let approvals = Arc::new(UiApprovalGate::new());
        let mut providers = Vec::new();

        // Memória: o vault do usuário (ULTRON_VAULT) ou, sem ele, uma pasta
        // própria do Ultron, para a memória funcionar desde o primeiro uso.
        let own_vault = config.vault_root.is_none();
        let vault_root = config
            .vault_root
            .clone()
            .unwrap_or_else(|| data_dir.join(DEFAULT_VAULT_DIR));
        if own_vault && let Err(err) = std::fs::create_dir_all(&vault_root) {
            tracing::warn!(error = %err, "não deu para criar a pasta de memória");
        }
        let (vault, vault_status) = {
            let index = data_dir.join("vault-index.db");
            let opened_root = vault_root.clone();
            match tokio::task::spawn_blocking(move || open_vault(&opened_root, &index))
                .await
                .unwrap_or_else(|e| Err(e.to_string()))
            {
                Ok((vault, notes)) => (
                    Some(vault),
                    VaultStatus {
                        configured: true,
                        available: true,
                        notes,
                        detail: if own_vault {
                            format!(
                                "memória própria do Ultron em {} ({notes} notas)",
                                vault_root.display()
                            )
                        } else {
                            format!("{notes} notas indexadas")
                        },
                    },
                ),
                Err(err) => (
                    None,
                    VaultStatus {
                        configured: true,
                        available: false,
                        notes: 0,
                        detail: err,
                    },
                ),
            }
        };
        let conversation_memory = vault.as_ref().map(|vault| {
            Arc::new(ConversationMemory::new(
                vault.clone(),
                ConversationMemory::idle_from_secs(config.memory_idle_secs),
            ))
        });

        // Ferramentas do Ultron: arquivos, memória, operador do sistema
        // (janelas, teclado, tela) e CLIs do CLI-Anything. As mesmas para o
        // motor Nativo e, pelo gateway, para os agentes externos.
        let os = Arc::new(NativeOsOperator::new());
        let cli_harnesses = if crate::cli_anything::enabled_by_env(
            std::env::var(crate::cli_anything::ENV_SWITCH)
                .ok()
                .as_deref(),
        ) {
            std::env::var_os("PATH")
                .map(|path| crate::cli_anything::discover(&path))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let cli_tools: Vec<String> = cli_harnesses.iter().map(|h| h.name.clone()).collect();
        let halted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        // Classificador das entradas simuladas: digitar e teclar passam sem
        // aprovação em programas comuns e pedem em terminal, Executar,
        // administrador, apps sensíveis e teclas destrutivas.
        let input_policy = Arc::new(InputPolicy::new(
            Some(os.clone() as Arc<dyn ultron_desktop::OsOperator>),
            &config.desktop.sensitive_apps,
        ));
        let mut app_tools = AppTools::new(&root)
            .with_halt(halted.clone())
            .with_scope(scope.clone())
            .with_os(os.clone())
            .with_input_policy(input_policy.clone())
            .with_system(Arc::new(NativeSystemControl::new()))
            .with_cli_harnesses(cli_harnesses);
        if let Some(vault) = &vault {
            app_tools = app_tools.with_vault(vault.clone(), None);
        }
        if let Some(memory) = &conversation_memory {
            app_tools = app_tools.with_memory(memory.clone());
        }
        let agenda = Arc::new(Agenda::load(&data_dir.join(AGENDA_FILE)));
        app_tools = app_tools.with_agenda(agenda.clone());
        let procedures = Arc::new(Procedures::new(
            data_dir.join(crate::procedures::PROCEDURES_DIR),
            vault.clone(),
        ));
        app_tools = app_tools.with_procedures(procedures.clone());
        // MCPs externos do usuário, conectados uma vez para todos os cérebros.
        let external = Arc::new(ExternalMcps::connect(&config.mcp_servers, &root).await);
        for status in external.status() {
            if status.connected {
                tracing::info!(server = %status.name, tools = status.tools, "MCP externo conectado");
            } else {
                tracing::warn!(server = %status.name, detail = %status.detail, "MCP externo fora");
            }
        }
        app_tools = app_tools.with_external(external.clone());
        let tool_rules = app_tools.rules();
        approvals.set_grantable(grantable_tools(
            tool_rules.iter().chain(claude_tool_rules().iter()),
        ));

        // Gateway: cada chamada de agente externo às ferramentas do Ultron
        // passa pela política do Ultron e pelo modal de aprovação.
        let turns = Arc::new(ActiveTurns::default());
        let gateway = Arc::new(
            ToolGate::new(
                core.clone(),
                approvals.clone(),
                config.profile,
                JsonlAudit::open(&data_dir.join(POLICY_AUDIT_FILE))?,
                config.project_name.clone(),
                root.clone(),
                scope.clone(),
                std::time::Duration::from_secs(APPROVAL_WAIT_SECS),
                tool_rules.clone(),
            )
            .with_classifier(input_policy.clone()),
        );
        let mut agent_mcps: Vec<McpHandle> = Vec::new();

        // Hook do Ultron: política do Claude Code e ponte MCP por stdio.
        // Hook de outra versão recusaria os argumentos e, por falhar fechado,
        // bloquearia toda ferramenta: nesse caso fica de fora, com o motivo.
        let hook_found = config
            .claude
            .hook_executable
            .clone()
            .filter(|p| p.is_file())
            .or_else(sibling_hook)
            .or_else(|| which("ultron-hook"));
        let (hook_bin, incompatible_hook) = match hook_found.map(|h| (hook_protocol(&h), h)) {
            Some((Ok(()), hook)) => (Some(hook), None),
            Some((Err(problem), _)) => (None, Some(problem)),
            None => (None, None),
        };

        // MCP do Claude Code
        let mcp = if config.claude.enabled && config.claude.mcp {
            let tools = gateway_tools(&app_tools, gateway.clone(), turns.clone(), CLAUDE_CODE_ID);
            match start_mcp(core.store().clone(), &config.project_name, tools).await {
                Ok(handle) => Some(handle),
                Err(err) => {
                    tracing::warn!(%err, "MCP do Ultron não subiu");
                    None
                }
            }
        } else {
            None
        };

        // Claude Code
        let mut claude_policy = None;
        let mut approval_server = None;
        if config.claude.enabled {
            // Caminho explícito é respeitado: se não existe, não cai no PATH.
            let exe = match &config.claude.executable {
                Some(p) => which(&p.to_string_lossy()),
                None => which("claude"),
            };
            match exe {
                None => providers.push(ProviderDto {
                    id: CLAUDE_CODE_ID.to_owned(),
                    name: String::from("Claude Code"),
                    kind: String::from("agent"),
                    available: false,
                    detail: String::from("CLI `claude` não encontrado no PATH"),
                    model: None,
                }),
                Some(executable) => {
                    let mut claude = ClaudeCodeConfig {
                        executable,
                        working_dir: Some(root.clone()),
                        turn_timeout: std::time::Duration::from_secs(
                            config.claude.turn_timeout_secs.max(30),
                        ),
                        ..ClaudeCodeConfig::default()
                    };
                    let mut detail = Vec::new();
                    // Hook desatualizado: o Claude Code fica desligado (rodar
                    // sem a política do Ultron não é alternativa).
                    let incompatible_hook = incompatible_hook.clone();
                    if let Some(hook) = hook_bin.clone() {
                        let policy_path = data_dir.join("claude-policy.json");
                        write_claude_policy(&policy_path, config.profile)?;
                        let settings = json!({
                            "hooks": {
                                "PreToolUse": [{
                                    "matcher": "*",
                                    "hooks": [{
                                        "type": "command",
                                        "command": hook.to_string_lossy(),
                                        // Segundos: o hook pode esperar o humano.
                                        "timeout": APPROVAL_WAIT_SECS + 30,
                                        "args": [
                                            "pretooluse",
                                            "--policy", policy_path.to_string_lossy(),
                                            "--audit", data_dir.join(POLICY_AUDIT_FILE).to_string_lossy(),
                                            "--root", root.to_string_lossy(),
                                            "--scope", scope_path.to_string_lossy(),
                                            "--project", config.project_name,
                                            "--provider", CLAUDE_CODE_ID,
                                        ],
                                    }],
                                }],
                            },
                        });
                        let settings_path = data_dir.join("claude-settings.json");
                        std::fs::write(
                            &settings_path,
                            serde_json::to_vec_pretty(&settings).unwrap_or_default(),
                        )?;
                        claude.settings_files.push(settings_path);
                        claude_policy = Some(policy_path);
                        detail.push("política do Ultron via hook");
                        // Pedidos de aprovação do hook chegam ao modal do Ultron.
                        match start_approval_server(
                            core.clone(),
                            approvals.clone(),
                            std::time::Duration::from_secs(APPROVAL_WAIT_SECS),
                        )
                        .await
                        {
                            Ok(server) => {
                                claude.env.push((
                                    String::from("ULTRON_APPROVAL_URL"),
                                    server.url.clone(),
                                ));
                                claude.env.push((
                                    String::from("ULTRON_APPROVAL_TOKEN"),
                                    server.token.clone(),
                                ));
                                claude.env.push((
                                    String::from("ULTRON_APPROVAL_TIMEOUT_SECS"),
                                    APPROVAL_WAIT_SECS.to_string(),
                                ));
                                approval_server = Some(server);
                                detail.push("aprovação pelo Ultron");
                            }
                            Err(err) => tracing::warn!(%err, "servidor de aprovação não subiu"),
                        }
                    } else {
                        detail.push("sem ultron-hook: usa as permissões do próprio Claude Code");
                    }
                    // Identidade do Ultron e o MCP do Ultron somados aos MCPs e
                    // ferramentas próprias do Claude Code (governados pelo hook).
                    claude.extra_args.extend([
                        String::from("--append-system-prompt"),
                        String::from(crate::gateway::PROVIDER_INSTRUCTIONS),
                    ]);
                    if let Some(mcp) = &mcp {
                        let path = data_dir.join("claude-mcp.json");
                        match write_claude_mcp_config(mcp, &path) {
                            Ok(()) => {
                                claude.extra_args.push(String::from("--mcp-config"));
                                claude.extra_args.push(path.to_string_lossy().into_owned());
                                detail.push("ferramentas do Ultron via MCP");
                            }
                            Err(err) => tracing::warn!(%err, "mcp-config do Claude Code"),
                        }
                    }
                    // O navegador do usuário, pela extensão Claude in Chrome. Sem a
                    // flag as ferramentas `mcp__claude-in-chrome__*` nem existem
                    // no `claude -p`. Quem já pôs `--chrome`/`--no-chrome` decide.
                    if !claude
                        .extra_args
                        .iter()
                        .any(|a| a == "--chrome" || a == "--no-chrome")
                    {
                        claude.extra_args.push(String::from("--chrome"));
                        detail.push("navegador via Claude in Chrome");
                    }
                    claude.env.push((
                        String::from("ULTRON_PROJECT_ROOT"),
                        root.to_string_lossy().into_owned(),
                    ));
                    claude.env.extend(
                        config
                            .claude
                            .env
                            .iter()
                            .map(|(k, v)| (k.clone(), v.clone())),
                    );
                    let (available, detail) = match incompatible_hook {
                        Some(problem) => (false, problem),
                        None => {
                            let provider = Arc::new(ClaudeCodeProvider::new(claude));
                            match core.chat().register_agent(provider).await {
                                Ok(_) => (true, detail.join(" · ")),
                                Err(err) => (false, err.to_string()),
                            }
                        }
                    };
                    providers.push(ProviderDto {
                        id: CLAUDE_CODE_ID.to_owned(),
                        name: String::from("Claude Code"),
                        kind: String::from("agent"),
                        available,
                        detail,
                        model: None,
                    });
                }
            }
        }

        // Agentes ACP: Kiro (`kiro-cli acp`) e Antigravity (`agy acp`).
        let mut acp_policies: Vec<AcpHandler> = Vec::new();
        let acp_agents = [
            (
                config.kiro.enabled,
                config.kiro.binary.clone(),
                "kiro-cli",
                config.kiro.args.clone(),
                AcpConfig::kiro as fn(PathBuf) -> AcpConfig,
            ),
            (
                config.antigravity.enabled,
                config.antigravity.binary.clone(),
                "agy",
                config.antigravity.args.clone(),
                AcpConfig::antigravity as fn(PathBuf) -> AcpConfig,
            ),
        ];
        for (enabled, binary, default_bin, args, make) in acp_agents {
            if !enabled {
                continue;
            }
            // Caminho explícito é respeitado: se não existe, não cai no PATH.
            let found = match &binary {
                Some(p) => which(&p.to_string_lossy()),
                None => which(default_bin),
            };
            let mut acp = make(found.clone().unwrap_or_else(|| PathBuf::from(default_bin)))
                .with_working_dir(&root);
            if !args.is_empty() {
                acp = acp.with_args(args);
            }
            let (id, name) = (acp.id.clone(), acp.name.clone());
            let (available, detail) = match found {
                None => (false, format!("`{default_bin}` não encontrado no PATH")),
                Some(_) => {
                    let policy = Arc::new(
                        AcpPolicy::new(
                            core.clone(),
                            approvals.clone(),
                            config.profile,
                            JsonlAudit::open(&data_dir.join(POLICY_AUDIT_FILE))?,
                            config.project_name.clone(),
                            root.clone(),
                            std::time::Duration::from_secs(APPROVAL_WAIT_SECS),
                        )
                        .with_scope(scope.clone())
                        .with_ultron_tools(
                            tool_rules
                                .iter()
                                .filter(|r| !r.tool.ends_with('*'))
                                .map(|r| r.tool.clone()),
                        ),
                    );
                    let mut acp = acp
                        .with_permission_handler(policy.clone())
                        .with_instructions(crate::gateway::PROVIDER_INSTRUCTIONS);
                    // Todas as ferramentas do Ultron, decididas pelo Ultron.
                    let tools = gateway_tools(&app_tools, gateway.clone(), turns.clone(), &id);
                    match start_mcp(core.store().clone(), &config.project_name, tools).await {
                        Ok(handle) => {
                            acp = acp.with_mcp_server(AcpMcpServer {
                                name: String::from("ultron"),
                                url: handle.url.clone(),
                                headers: vec![(
                                    String::from("Authorization"),
                                    format!("Bearer {}", handle.token),
                                )],
                                stdio: hook_bin.as_ref().map(|hook| AcpStdioServer {
                                    command: hook.clone(),
                                    args: vec![
                                        String::from("mcp-proxy"),
                                        String::from("--url"),
                                        handle.url.clone(),
                                    ],
                                    env: vec![(
                                        String::from("ULTRON_MCP_TOKEN"),
                                        handle.token.clone(),
                                    )],
                                }),
                            });
                            agent_mcps.push(handle);
                        }
                        Err(err) => tracing::warn!(%err, "MCP do Ultron para {id} não subiu"),
                    }
                    let provider = Arc::new(AcpProvider::new(acp));
                    match core.chat().register_agent(provider).await {
                        Ok(_) => {
                            acp_policies.push(policy);
                            (
                                true,
                                String::from(
                                    "ACP v1 · ferramentas do Ultron via MCP · aprovação pelo Ultron",
                                ),
                            )
                        }
                        Err(err) => (false, err.to_string()),
                    }
                }
            };
            providers.push(ProviderDto {
                id,
                name,
                kind: String::from("agent"),
                available,
                detail,
                model: None,
            });
        }

        // Motor Nativo
        let mut native = None;
        if let Some(settings) = &config.native {
            let key = settings
                .api_key_env
                .as_deref()
                .and_then(|var| std::env::var(var).ok())
                .filter(|k| !k.trim().is_empty());
            let built = match settings.api {
                NativeApi::Anthropic => match key {
                    None => Err(format!(
                        "defina {} para usar a API da Anthropic",
                        settings
                            .api_key_env
                            .as_deref()
                            .unwrap_or("ANTHROPIC_API_KEY")
                    )),
                    Some(key) => {
                        let mut http = HttpLlmConfig::anthropic(key);
                        if let Some(base) = &settings.base_url {
                            http.base_url = base.clone();
                        }
                        Ok(http)
                    }
                },
                NativeApi::OpenaiCompatible => {
                    let mut http = HttpLlmConfig::openai_compatible(
                        "openai-compatible",
                        settings
                            .base_url
                            .clone()
                            .unwrap_or_else(|| String::from("http://localhost:11434/v1")),
                    );
                    http.api_key = key;
                    Ok(http)
                }
            };
            let detail = match built
                .and_then(|http| HttpLlmProvider::new(http).map_err(|e| e.to_string()))
            {
                Err(err) => err,
                Ok(llm) => {
                    let llm: Arc<dyn LlmProvider> = Arc::new(llm);
                    if let Some(memory) = &conversation_memory {
                        memory.set_summarizer(Summarizer {
                            llm: llm.clone(),
                            model: settings.model.clone(),
                        });
                    }
                    let tools = app_tools.clone();
                    let audit = JsonlAudit::open(&data_dir.join(POLICY_AUDIT_FILE))?;
                    let policy = PolicyEngine::new(
                        PolicyConfig {
                            profile: config.profile,
                            rules: tool_rules.clone(),
                        },
                        audit,
                    );
                    let mut native_config = NativeConfig::new(settings.model.clone(), &root);
                    native_config.project = config.project_name.clone();
                    native_config.system_prompt = Some(String::from(PERSONA));
                    native_config.max_tokens = settings.max_tokens;
                    native_config.scope = Some(scope.clone());
                    native_config.repeatable_tools = crate::tools::REPEATABLE_TOOLS
                        .iter()
                        .map(|t| (*t).to_owned())
                        .collect();
                    let mut engine = NativeEngine::new(
                        core.clone(),
                        llm,
                        Arc::new(tools),
                        policy,
                        native_config,
                    )
                    .with_approval_gate(approvals.clone())
                    .with_classifier(input_policy.clone());
                    if let Some(vault) = &vault {
                        engine = engine
                            .with_context_provider(Arc::new(VaultContext::new(vault.clone())));
                    }
                    native = Some(Arc::new(engine));
                    String::new()
                }
            };
            providers.push(ProviderDto {
                id: NATIVE_ID.to_owned(),
                name: String::from("Native Engine"),
                kind: String::from("native"),
                available: native.is_some(),
                detail: if native.is_some() {
                    match settings.api {
                        NativeApi::Anthropic => String::from("API da Anthropic"),
                        NativeApi::OpenaiCompatible => String::from("API compatível com OpenAI"),
                    }
                } else {
                    detail
                },
                model: Some(settings.model.clone()),
            });
        } else {
            providers.push(ProviderDto {
                id: NATIVE_ID.to_owned(),
                name: String::from("Native Engine"),
                kind: String::from("native"),
                available: false,
                detail: String::from(
                    "configure ANTHROPIC_API_KEY ou ULTRON_NATIVE_API=ollama para ligar",
                ),
                model: None,
            });
        }

        // Voz
        let stt_command = config
            .voice
            .stt_command
            .clone()
            .or_else(|| {
                let model = std::env::var("ULTRON_WHISPER_MODEL").ok()?;
                let bin = which("whisper-cli")?;
                Some(vec![
                    bin.to_string_lossy().into_owned(),
                    "-m".into(),
                    model,
                    "-l".into(),
                    "pt".into(),
                    "-nt".into(),
                    "--prompt".into(),
                    "Ultron.".into(),
                    "-f".into(),
                    "{input}".into(),
                ])
            })
            // O que o próprio Ultron baixou (ou o whisper-cli do sistema com
            // um modelo já baixado).
            .or_else(|| crate::voice_setup::ready_command(&data_dir));
        let stt = stt_command.map(|cmd| CommandStt::new(cmd, data_dir.join("voice-tmp")));
        let custom_tts = config.voice.tts_command.is_some();
        let system_tts = config
            .voice
            .tts_command
            .clone()
            .or_else(detect_tts)
            .map(|cmd| Arc::new(CommandTts::new(cmd)));
        // Um `tts_command` explícito vence; senão, o Piper se foi escolhido
        // e já está instalado; senão, a voz do sistema.
        let piper_tts = (!custom_tts && config.voice.engine.as_deref() == Some("piper"))
            .then(|| {
                crate::voice::piper_tts(
                    &piper_base(&config.voice, &data_dir),
                    &piper_voice_name(&config.voice),
                )
                .map(Arc::new)
            })
            .flatten();
        let tts_engine = match (custom_tts, piper_tts.is_some()) {
            (true, _) => "custom",
            (false, true) => "piper",
            (false, false) => "system",
        };
        let tts = piper_tts.or_else(|| system_tts.clone());

        let app = Self {
            inner: Arc::new(Inner {
                core,
                profile: Mutex::new(config.profile),
                extra_folders: Mutex::new(config.extra_folders.clone()),
                scope,
                config,
                data_dir,
                root,
                providers,
                native,
                native_cancels: Mutex::new(HashMap::new()),
                halted,
                approvals,
                vault,
                vault_status,
                claude_policy,
                mcp,
                _approval_server: approval_server,
                stt: std::sync::RwLock::new(stt),
                installing_voice: std::sync::atomic::AtomicBool::new(false),
                tts: std::sync::RwLock::new(tts),
                system_tts,
                tts_engine: std::sync::RwLock::new(tts_engine),
                installing_piper: std::sync::atomic::AtomicBool::new(false),
                cli_tools,
                acp_policies,
                gateway,
                turns,
                tool_rules,
                external,
                _agent_mcps: agent_mcps,
                conversation_memory,
                agenda,
                procedures,
            }),
        };
        app.start_agenda();
        Ok(app)
    }

    /// Laço da agenda: dorme até o próximo item (ou uma mudança) e dispara
    /// o que venceu. Segura só uma referência fraca ao app.
    fn start_agenda(&self) {
        let weak = Arc::downgrade(&self.inner);
        let agenda = self.inner.agenda.clone();
        tokio::spawn(async move {
            loop {
                let wait = agenda
                    .next_due()
                    .map(|due| (due - Utc::now()).to_std().unwrap_or_default())
                    .unwrap_or(AGENDA_IDLE_CHECK)
                    .min(AGENDA_IDLE_CHECK);
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = agenda.changed() => {}
                }
                let due = agenda.take_due(Utc::now());
                if due.is_empty() {
                    if weak.strong_count() == 0 {
                        return;
                    }
                    continue;
                }
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                let app = UltronApp { inner };
                for item in due {
                    let app = app.clone();
                    tokio::spawn(async move { app.fire(item).await });
                }
            }
        });
    }

    /// Grava e publica um evento do app (agenda, memória): aparece na
    /// interface, na auditoria e na linha do tempo.
    async fn publish(&self, kind: &str, correlation: Uuid, payload: Value) {
        let event = ultron_events::Event::new(
            Uuid::new_v4(),
            kind,
            Utc::now(),
            correlation,
            ultron_events::EventSource::System,
            payload,
        );
        if let Err(err) = self.inner.core.store().append_event(event.clone()).await {
            tracing::warn!(error = %err, "evento não gravado");
        }
        self.inner.core.events().publish(event);
    }

    /// O que o Ultron fez num dia (`days_ago` = 0 é hoje).
    pub async fn timeline(&self, days_ago: u32) -> Result<TimelineDto, AppError> {
        let day = chrono::Local::now().date_naive() - chrono::Duration::days(i64::from(days_ago));
        let events: Vec<ultron_events::Event> = self
            .inner
            .core
            .store()
            .list_events()
            .await
            .map_err(CoreError::from)?
            .into_iter()
            .map(|s| s.event)
            .collect();
        Ok(crate::timeline::build(&events, day))
    }

    /// Dispara um item da agenda.
    async fn fire(&self, item: AgendaItem) {
        let base = json!({
            "id": item.id,
            "text": item.text,
            "repeat": item.repeat,
            "due": item.due.to_rfc3339(),
        });
        if item.kind == AgendaKind::Reminder {
            tracing::info!(text = %item.text, "agenda: lembrete");
            self.publish(EVENT_REMINDER, item.id, base).await;
            return;
        }
        let Some(provider) = self.task_provider() else {
            let mut payload = base;
            payload["ok"] = json!(false);
            payload["reply"] = json!("nenhum cérebro disponível para rodar a tarefa");
            self.publish(EVENT_TASK_DONE, item.id, payload).await;
            return;
        };
        let title: String = format!("⏰ {}", item.text.chars().take(60).collect::<String>());
        let session = match self.create_session(&title).await {
            Ok(session) => session,
            Err(err) => {
                let mut payload = base;
                payload["ok"] = json!(false);
                payload["reply"] = json!(err.to_string());
                self.publish(EVENT_TASK_DONE, item.id, payload).await;
                return;
            }
        };
        let mut payload = base;
        payload["sessionId"] = json!(session.id);
        payload["providerId"] = json!(provider);
        self.publish(EVENT_TASK_STARTED, item.id, payload.clone())
            .await;
        let prompt = format!(
            "[Tarefa agendada pelo usuário, rodando agora sem ele necessariamente olhando. \
             Faça o pedido e termine com um resumo curto do resultado.]\n\n{}",
            item.text
        );
        let result = self.send(session.id, &provider, &prompt).await;
        let (ok, reply) = match result {
            Ok(turn) => (true, turn.reply),
            Err(err) => (false, err.to_string()),
        };
        payload["ok"] = json!(ok);
        payload["reply"] = json!(reply.chars().take(600).collect::<String>());
        self.publish(EVENT_TASK_DONE, item.id, payload).await;
    }

    /// Quem roda as tarefas: o Nativo, senão o primeiro agente disponível.
    fn task_provider(&self) -> Option<String> {
        if self.inner.native.is_some() {
            return Some(NATIVE_ID.to_owned());
        }
        self.inner
            .providers
            .iter()
            .find(|p| p.available)
            .map(|p| p.id.clone())
    }

    pub fn agenda(&self) -> Vec<AgendaItemDto> {
        self.inner
            .agenda
            .list()
            .into_iter()
            .map(AgendaItemDto::from)
            .collect()
    }

    /// Lembrete ou tarefa criado pela interface (o usuário já decidiu).
    pub fn add_agenda_item(
        &self,
        kind: &str,
        text: &str,
        when: &Value,
        repeat: Option<&str>,
    ) -> Result<AgendaItemDto, AppError> {
        let kind = match kind {
            "reminder" => AgendaKind::Reminder,
            "task" => AgendaKind::Task,
            other => return Err(AppError::Invalid(format!("tipo inválido: {other}"))),
        };
        let due = parse_when(when, chrono::Local::now()).map_err(AppError::Invalid)?;
        let repeat = Repeat::parse(repeat).map_err(AppError::Invalid)?;
        self.inner
            .agenda
            .add(kind, text, due, repeat, "interface")
            .map(AgendaItemDto::from)
            .map_err(AppError::Invalid)
    }

    pub fn cancel_agenda_item(&self, id: &str) -> Result<(), AppError> {
        self.inner
            .agenda
            .cancel(id)
            .map(|_| ())
            .map_err(AppError::Invalid)
    }

    fn stt(&self) -> Option<CommandStt> {
        self.inner
            .stt
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn piper_dir(&self) -> PathBuf {
        piper_base(&self.inner.config.voice, &self.inner.data_dir)
    }

    fn tts(&self) -> Option<Arc<CommandTts>> {
        self.inner
            .tts
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn tts_engine(&self) -> &'static str {
        *self
            .inner
            .tts_engine
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Corta a fala em andamento, em qualquer motor.
    fn interrupt_speech(&self) {
        for tts in [self.tts(), self.inner.system_tts.clone()]
            .into_iter()
            .flatten()
        {
            tts.interrupt();
        }
    }

    /// Troca a voz de saída: `system` ou `piper`. O Piper que ainda não está
    /// instalado é baixado em segundo plano e, no fim, passa a valer sozinho
    /// (eventos `voice.piper_progress` e `voice.piper_done`). A escolha fica
    /// no `config.json` e vale já, sem reabrir.
    pub fn set_tts_engine(&self, engine: &str) -> Result<(), AppError> {
        use std::sync::atomic::Ordering;
        if self.tts_engine() == "custom" {
            return Err(AppError::Invalid(String::from(
                "a voz está definida por tts_command no config.json; remova-o para trocar aqui",
            )));
        }
        match engine {
            "system" => {
                self.interrupt_speech();
                self.use_engine("system", self.inner.system_tts.clone());
                self.save_engine("system");
                Ok(())
            }
            "piper" => {
                let voice = piper_voice_name(&self.inner.config.voice);
                if let Some(tts) = crate::voice::piper_tts(&self.piper_dir(), &voice) {
                    self.interrupt_speech();
                    self.use_engine("piper", Some(Arc::new(tts)));
                    self.save_engine("piper");
                    return Ok(());
                }
                if !crate::piper_setup::can_install() {
                    return Err(AppError::Unavailable(String::from(
                        "o Piper só instala sozinho no Windows; nos outros sistemas rode \
                         `pip install piper-tts` e reabra o Ultron",
                    )));
                }
                if self.inner.installing_piper.swap(true, Ordering::SeqCst) {
                    return Err(AppError::Invalid(String::from(
                        "já estou baixando a voz natural",
                    )));
                }
                self.install_piper(voice);
                Ok(())
            }
            other => Err(AppError::Invalid(format!(
                "voz desconhecida: {other} (use system ou piper)"
            ))),
        }
    }

    fn use_engine(&self, engine: &'static str, tts: Option<Arc<CommandTts>>) {
        *self.inner.tts.write().unwrap_or_else(|e| e.into_inner()) = tts;
        *self
            .inner
            .tts_engine
            .write()
            .unwrap_or_else(|e| e.into_inner()) = engine;
    }

    fn save_engine(&self, engine: &str) {
        if let Err(err) = AppConfig::save_voice_field(&self.inner.data_dir, "engine", json!(engine))
        {
            tracing::warn!(error = %err, "não deu para gravar a voz escolhida");
        }
    }

    /// Baixa o Piper e a voz; ao terminar, liga a voz natural.
    fn install_piper(&self, voice: String) {
        use std::sync::atomic::Ordering;
        let mut sources = crate::piper_setup::Sources::default();
        if let Some(url) = &self.inner.config.voice.model_url {
            // Mesmo espelho dos modelos, para quem baixa de outro lugar.
            sources.voice_base_url = url.clone();
        }
        let app = self.clone();
        tokio::spawn(async move {
            let correlation = Uuid::new_v4();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let reporter = {
                let app = app.clone();
                tokio::spawn(async move {
                    while let Some(p) = rx.recv().await {
                        let p: crate::voice_setup::Progress = p;
                        app.inner.core.events().publish(ultron_events::Event::new(
                            Uuid::new_v4(),
                            EVENT_PIPER_PROGRESS,
                            Utc::now(),
                            correlation,
                            ultron_events::EventSource::System,
                            json!({ "stage": p.stage, "downloaded": p.downloaded, "total": p.total }),
                        ));
                    }
                })
            };
            let result =
                crate::piper_setup::install(&app.piper_dir(), &voice, &sources, move |p| {
                    let _ = tx.send(p);
                })
                .await;
            let _ = reporter.await;
            let payload = match result {
                Ok(()) => match crate::voice::piper_tts(&app.piper_dir(), &voice) {
                    Some(tts) => {
                        app.interrupt_speech();
                        app.use_engine("piper", Some(Arc::new(tts)));
                        app.save_engine("piper");
                        json!({ "ok": true, "detail": "voz natural pronta" })
                    }
                    None => json!({ "ok": false, "detail": "a voz baixada não abriu" }),
                },
                Err(err) => {
                    tracing::warn!(error = %err, "voz natural não instalada");
                    json!({ "ok": false, "detail": err })
                }
            };
            app.inner.installing_piper.store(false, Ordering::SeqCst);
            app.publish(EVENT_PIPER_DONE, correlation, payload).await;
        });
    }

    fn voice_status(&self) -> VoiceStatus {
        let i = &self.inner;
        let stt = self.stt().is_some();
        let tts = self.tts().is_some();
        let installing = i.installing_voice.load(std::sync::atomic::Ordering::SeqCst);
        let piper_voice = piper_voice_name(&i.config.voice);
        VoiceStatus {
            stt,
            tts,
            tts_engine: self.tts_engine().to_owned(),
            piper_available: crate::piper_setup::can_install(),
            piper_installed: crate::piper_setup::ready(&self.piper_dir(), &piper_voice).is_some(),
            piper_installing: i.installing_piper.load(std::sync::atomic::Ordering::SeqCst),
            detail: match (stt, tts, installing) {
                (_, _, true) => String::from("baixando a voz (primeira vez)…"),
                (true, true, _) => String::from("microfone e fala ativos"),
                (false, true, _) => String::from(
                    "fala ativa; para ouvir, o Ultron baixa a transcrição sozinho (Instalar voz)",
                ),
                (true, false, _) => String::from("microfone ativo; sem voz de saída no sistema"),
                (false, false, _) => String::from(
                    "sem voz: o Ultron baixa a transcrição sozinho (Instalar voz); para falar, instale espeak-ng",
                ),
            },
            can_install: !stt,
            installing,
        }
    }

    /// Baixa a transcrição (modelo e, no Windows, o programa) em segundo
    /// plano. Andamento em eventos `voice.install_progress`; no fim,
    /// `voice.install_done` e a transcrição já funciona, sem reabrir.
    pub fn install_voice(&self, model: Option<&str>) -> Result<(), AppError> {
        use std::sync::atomic::Ordering;
        if self.stt().is_some() {
            return Err(AppError::Invalid(String::from("a voz já está instalada")));
        }
        if self.inner.installing_voice.swap(true, Ordering::SeqCst) {
            return Err(AppError::Invalid(String::from("já estou baixando a voz")));
        }
        let model = model
            .map(str::to_owned)
            .or_else(|| self.inner.config.voice.model.clone())
            .unwrap_or_else(|| crate::voice_setup::DEFAULT_MODEL.to_owned());
        let mut sources = crate::voice_setup::Sources::default();
        if let Some(url) = &self.inner.config.voice.model_url {
            sources.model_base_url = url.clone();
        }
        let app = self.clone();
        tokio::spawn(async move {
            let correlation = Uuid::new_v4();
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let reporter = {
                let app = app.clone();
                tokio::spawn(async move {
                    while let Some(p) = rx.recv().await {
                        let p: crate::voice_setup::Progress = p;
                        app.inner.core.events().publish(ultron_events::Event::new(
                            Uuid::new_v4(),
                            EVENT_VOICE_PROGRESS,
                            Utc::now(),
                            correlation,
                            ultron_events::EventSource::System,
                            json!({ "stage": p.stage, "downloaded": p.downloaded, "total": p.total }),
                        ));
                    }
                })
            };
            let result =
                crate::voice_setup::install(&app.inner.data_dir, &model, &sources, move |p| {
                    let _ = tx.send(p);
                })
                .await;
            let _ = reporter.await;
            let payload = match result {
                Ok(command) => {
                    tracing::info!(?command, "voz instalada");
                    *app.inner.stt.write().unwrap_or_else(|e| e.into_inner()) = Some(
                        CommandStt::new(command, app.inner.data_dir.join("voice-tmp")),
                    );
                    json!({ "ok": true, "detail": "voz pronta" })
                }
                Err(err) => {
                    tracing::warn!(error = %err, "voz não instalada");
                    json!({ "ok": false, "detail": err })
                }
            };
            app.inner.installing_voice.store(false, Ordering::SeqCst);
            app.publish(EVENT_VOICE_DONE, correlation, payload).await;
        });
        Ok(())
    }

    pub fn core(&self) -> &UltronCore {
        &self.inner.core
    }

    pub fn status(&self) -> AppStatus {
        let i = &self.inner;
        AppStatus {
            project: i.config.project_name.clone(),
            project_root: i.root.to_string_lossy().into_owned(),
            folders: self.folders(),
            data_dir: i.data_dir.to_string_lossy().into_owned(),
            profile: profile_str(self.profile()).to_owned(),
            providers: i.providers.clone(),
            vault: i.vault_status.clone(),
            mcp: i.mcp.as_ref().map(|m| format!("http://{}/mcp", m.addr)),
            voice: self.voice_status(),
            desktop_windows: NativeOsOperator::can_list_windows(),
            desktop_input: NativeOsOperator::can_drive_input(),
            cli_tools: i.cli_tools.clone(),
            mcp_servers: self.mcp_servers(),
        }
    }

    /// Servidores MCP externos: os conectados agora e os gravados que só
    /// entram ao reiniciar.
    fn mcp_servers(&self) -> Vec<McpServerDto> {
        let i = &self.inner;
        let mut list: Vec<McpServerDto> = i
            .external
            .status()
            .iter()
            .map(|s| McpServerDto {
                name: s.name.clone(),
                connected: s.connected,
                tools: s.tools,
                detail: s.detail.clone(),
                kind: String::new(),
            })
            .collect();
        let saved = AppConfig::saved_mcp_servers(&i.data_dir).unwrap_or_default();
        for server in &saved {
            let kind = if server.url.is_some() {
                "http"
            } else {
                "stdio"
            };
            match list.iter_mut().find(|s| s.name == server.name) {
                Some(entry) => entry.kind = kind.to_owned(),
                None => list.push(McpServerDto {
                    name: server.name.clone(),
                    connected: false,
                    tools: 0,
                    detail: String::from(if server.enabled {
                        "conecta ao reiniciar o Ultron"
                    } else {
                        "desligado"
                    }),
                    kind: kind.to_owned(),
                }),
            }
        }
        list
    }

    /// Grava um servidor MCP externo no `config.json`. Conecta ao reiniciar.
    pub fn add_mcp_server(&self, mut server: McpServerSettings) -> Result<(), AppError> {
        server.name = server.name.trim().to_owned();
        if !crate::external_mcp::valid_server_name(&server.name) {
            return Err(AppError::Invalid(String::from(
                "nome inválido: use letras, números, - e _ (até 24)",
            )));
        }
        if server.command.is_some() == server.url.is_some() {
            return Err(AppError::Invalid(String::from(
                "informe o comando (programa local) ou o endereço (HTTP), só um",
            )));
        }
        let data_dir = &self.inner.data_dir;
        let mut saved =
            AppConfig::saved_mcp_servers(data_dir).map_err(|e| AppError::Invalid(e.to_string()))?;
        if saved.iter().any(|s| s.name == server.name) {
            return Err(AppError::Invalid(format!(
                "já existe um servidor '{}'",
                server.name
            )));
        }
        saved.push(server);
        AppConfig::save_mcp_servers(data_dir, &saved).map_err(|e| AppError::Invalid(e.to_string()))
    }

    pub fn remove_mcp_server(&self, name: &str) -> Result<(), AppError> {
        let data_dir = &self.inner.data_dir;
        let mut saved =
            AppConfig::saved_mcp_servers(data_dir).map_err(|e| AppError::Invalid(e.to_string()))?;
        let before = saved.len();
        saved.retain(|s| s.name != name);
        if saved.len() == before {
            return Err(AppError::Invalid(format!("nenhum servidor '{name}'")));
        }
        AppConfig::save_mcp_servers(data_dir, &saved).map_err(|e| AppError::Invalid(e.to_string()))
    }

    pub fn profile(&self) -> AutonomyProfile {
        *self.inner.profile.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Troca o perfil de autonomia do Nativo e do hook do Claude Code.
    /// Pastas liberadas para arquivos.
    pub fn folders(&self) -> FoldersDto {
        let i = &self.inner;
        let scope = i.scope.get();
        let show = |p: &PathBuf| p.to_string_lossy().into_owned();
        FoldersDto {
            roots: scope.roots.iter().map(show).collect(),
            extra: i
                .extra_folders
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                // Mesma forma das raízes, para a interface casar as duas.
                .map(|p| {
                    std::fs::canonicalize(p)
                        .map(|real| ultron_security::strip_verbatim(&real))
                        .unwrap_or_else(|_| p.clone())
                })
                .map(|p| show(&p))
                .collect(),
            protected: scope.blocked.len(),
        }
    }

    /// Libera mais uma pasta (vale na hora e fica no `config.json`).
    pub fn add_folder(&self, raw: &str) -> Result<(), AppError> {
        let i = &self.inner;
        let scope = i.scope.get();
        let real = crate::scope::validate_extra(Path::new(raw.trim()), &scope)
            .map_err(AppError::Invalid)?;
        if scope.check(&real).is_ok() {
            return Err(AppError::Invalid(format!(
                "'{}' já está liberada",
                real.display()
            )));
        }
        let mut extras = i.extra_folders.lock().unwrap_or_else(|e| e.into_inner());
        extras.push(real);
        self.apply_folders(&extras)
    }

    /// Tira uma pasta extra (a pessoal não sai).
    pub fn remove_folder(&self, raw: &str) -> Result<(), AppError> {
        let i = &self.inner;
        let target = PathBuf::from(raw.trim());
        let real = std::fs::canonicalize(&target)
            .map(|p| ultron_security::strip_verbatim(&p))
            .unwrap_or_else(|_| target.clone());
        let mut extras = i.extra_folders.lock().unwrap_or_else(|e| e.into_inner());
        let before = extras.len();
        extras.retain(|p| *p != target && *p != real);
        if extras.len() == before {
            return Err(AppError::Invalid(format!(
                "'{}' não é uma pasta extra",
                target.display()
            )));
        }
        self.apply_folders(&extras)
    }

    fn apply_folders(&self, extras: &[PathBuf]) -> Result<(), AppError> {
        let i = &self.inner;
        AppConfig::save_extra_folders(&i.data_dir, extras)
            .map_err(|e| AppError::Invalid(e.to_string()))?;
        let scope = crate::scope::build_scope(
            crate::scope::home_dir().as_deref(),
            &i.root,
            extras,
            &i.data_dir,
        );
        crate::scope::write_scope_file(&i.data_dir.join(crate::scope::SCOPE_FILE), &scope)?;
        i.scope.set(scope);
        Ok(())
    }

    pub fn set_profile(&self, profile: AutonomyProfile) -> Result<(), AppError> {
        let i = &self.inner;
        if let Some(native) = &i.native {
            let audit = JsonlAudit::open(&i.data_dir.join(POLICY_AUDIT_FILE))?;
            native.replace_policy(PolicyEngine::new(
                PolicyConfig {
                    profile,
                    rules: i.tool_rules.clone(),
                },
                audit,
            ));
        }
        if let Some(path) = &i.claude_policy {
            write_claude_policy(path, profile)?;
        }
        i.gateway.replace_engine(
            profile,
            JsonlAudit::open(&i.data_dir.join(POLICY_AUDIT_FILE))?,
        );
        for policy in &i.acp_policies {
            policy.replace_engine(
                profile,
                JsonlAudit::open(&i.data_dir.join(POLICY_AUDIT_FILE))?,
            );
        }
        *i.profile.lock().unwrap_or_else(|e| e.into_inner()) = profile;
        Ok(())
    }

    pub async fn sessions(&self) -> Result<Vec<SessionDto>, AppError> {
        let mut sessions = self.inner.core.sessions().list().await?;
        sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        Ok(sessions.into_iter().map(SessionDto::from).collect())
    }

    pub async fn create_session(&self, title: &str) -> Result<SessionDto, AppError> {
        let title = if title.trim().is_empty() {
            "Nova conversa"
        } else {
            title.trim()
        };
        Ok(self.inner.core.sessions().create(title).await?.into())
    }

    pub async fn messages(&self, session_id: Uuid) -> Result<Vec<MessageDto>, AppError> {
        Ok(self
            .inner
            .core
            .chat()
            .messages(session_id)
            .await?
            .into_iter()
            .map(MessageDto::from)
            .collect())
    }

    /// Envia a mensagem e espera o fim do turno. O texto chega antes, em
    /// pedaços, pelos eventos (`subscribe`).
    pub async fn send(
        &self,
        session_id: Uuid,
        provider_id: &str,
        text: &str,
    ) -> Result<TurnDto, AppError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(AppError::Invalid(String::from("mensagem vazia")));
        }
        // Uma mensagem nova do usuário encerra a parada de emergência.
        self.inner
            .halted
            .store(false, std::sync::atomic::Ordering::SeqCst);
        if provider_id == NATIVE_ID {
            let engine = self.inner.native.clone().ok_or_else(|| {
                AppError::Unavailable(String::from("o motor Nativo não está configurado"))
            })?;
            let (tx, rx) = watch::channel(false);
            self.lock_cancels().insert(session_id, tx);
            let result = engine.send_cancellable(session_id, text, rx).await;
            self.lock_cancels().remove(&session_id);
            let reply = result?.reply;
            self.schedule_summary(session_id, provider_id);
            return Ok(TurnDto { reply });
        }
        // As ferramentas do Ultron chamadas pelo agente neste turno contam
        // nesta conversa (aprovação, auditoria).
        let _turn = self.inner.turns.begin(provider_id, session_id);
        let outcome = self
            .inner
            .core
            .chat()
            .send(session_id, provider_id, text)
            .await?;
        self.schedule_summary(session_id, provider_id);
        Ok(TurnDto {
            reply: outcome.reply,
        })
    }

    /// Agenda o resumo da conversa para quando ela ficar parada.
    fn schedule_summary(&self, session_id: Uuid, provider_id: &str) {
        let Some(memory) = self.inner.conversation_memory.clone() else {
            return;
        };
        let Some(idle) = memory.idle() else {
            return;
        };
        let generation = memory.touch(session_id);
        let app = self.clone();
        let origin = format!("conversa com {provider_id}");
        tokio::spawn(async move {
            tokio::time::sleep(idle).await;
            if !memory.is_current(session_id, generation) {
                return;
            }
            let utterances: Vec<Utterance> = match app.messages(session_id).await {
                Ok(messages) => messages
                    .into_iter()
                    .map(|m| Utterance {
                        role: m.role,
                        text: m.text,
                    })
                    .collect(),
                Err(err) => {
                    tracing::warn!(error = %err, "memória: não deu para ler a conversa");
                    return;
                }
            };
            match memory.summarize(session_id, &origin, &utterances).await {
                Ok(Some(saved)) => {
                    tracing::info!(note = %saved.path, "memória: conversa resumida");
                    app.publish(
                        EVENT_MEMORY_SAVED,
                        session_id,
                        json!({ "note": saved.path, "title": saved.title }),
                    )
                    .await;
                }
                Ok(None) => {}
                Err(err) => tracing::warn!(error = %err, "memória: falha ao gravar o resumo"),
            }
        });
    }

    pub async fn cancel(&self, session_id: Uuid, provider_id: &str) -> Result<(), AppError> {
        if provider_id == NATIVE_ID {
            if let Some(tx) = self.lock_cancels().get(&session_id) {
                let _ = tx.send(true);
            }
            return Ok(());
        }
        Ok(self
            .inner
            .core
            .chat()
            .cancel(session_id, provider_id)
            .await?)
    }

    /// Parada de emergência: bloqueia as ferramentas que agem no computador,
    /// cancela todos os turnos, nega as aprovações pendentes e revoga as
    /// aprovações com prazo. Vale até a próxima mensagem do usuário.
    pub async fn emergency_stop(&self) -> EmergencyStopDto {
        self.inner
            .halted
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut cancelled = 0;
        for tx in self.lock_cancels().values() {
            if tx.send(true).is_ok() {
                cancelled += 1;
            }
        }
        cancelled += self.inner.core.chat().cancel_all().await;
        let denied = self.inner.approvals.deny_all();
        self.inner.approvals.revoke_grants();
        self.stop_speaking();
        tracing::warn!(cancelled, denied, "parada de emergência acionada");
        EmergencyStopDto { cancelled, denied }
    }

    fn lock_cancels(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, watch::Sender<bool>>> {
        self.inner
            .native_cancels
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn pending_approvals(&self) -> Vec<ApprovalDto> {
        self.inner
            .approvals
            .pending()
            .into_iter()
            .map(|r| {
                let grantable = ultron_core::ApprovalGate::grantable(&*self.inner.approvals, &r);
                ApprovalDto {
                    grantable,
                    ..ApprovalDto::from(r)
                }
            })
            .collect()
    }

    pub fn resolve_approval(&self, approval_id: Uuid, approved: bool) -> bool {
        self.inner.approvals.resolve(approval_id, approved)
    }

    /// Aprova com prazo: a mesma ferramenta, nesta conversa, passa sem
    /// perguntar por `minutes` (só nas que aceitam prazo).
    pub fn resolve_approval_for(&self, approval_id: Uuid, approved: bool, minutes: i64) -> bool {
        self.inner
            .approvals
            .resolve_for(approval_id, approved, Some(minutes))
    }

    pub fn grants(&self) -> Vec<GrantDto> {
        self.inner
            .approvals
            .grants()
            .into_iter()
            .map(|g| GrantDto {
                session_id: g.session_id,
                provider_id: g.provider_id,
                tool: g.tool,
                until: g.until.to_rfc3339(),
                until_label: g
                    .until
                    .with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string(),
            })
            .collect()
    }

    pub fn procedures(&self) -> ProceduresDto {
        self.inner.procedures.dto()
    }

    /// Gravação pela interface: começa, para e salva, ou descarta.
    pub fn start_recording(&self) -> Result<ProceduresDto, AppError> {
        self.inner.procedures.start().map_err(AppError::Invalid)?;
        Ok(self.procedures())
    }

    pub fn stop_recording(&self, name: &str) -> Result<ProceduresDto, AppError> {
        self.inner
            .procedures
            .stop(name)
            .map_err(AppError::Invalid)?;
        Ok(self.procedures())
    }

    pub fn discard_recording(&self) -> ProceduresDto {
        self.inner.procedures.discard();
        self.procedures()
    }

    pub fn delete_procedure(&self, slug: &str) -> Result<ProceduresDto, AppError> {
        self.inner
            .procedures
            .delete(slug)
            .map_err(AppError::Invalid)?;
        Ok(self.procedures())
    }

    pub fn revoke_grants(&self) {
        self.inner.approvals.revoke_grants();
    }

    /// Eventos do Core para a interface (texto em streaming, ferramentas,
    /// aprovações, fim de turno).
    pub fn subscribe(&self) -> Subscriber {
        self.inner.core.events().subscribe()
    }

    pub fn to_ui_event(event: &ultron_events::Event) -> UiEvent {
        UiEvent::from(event)
    }

    /// Auditoria: decisões da política (Nativo e hook do Claude Code) e os
    /// eventos relevantes do Core, do mais novo ao mais antigo.
    pub async fn audit(&self, limit: usize) -> Result<Vec<AuditDto>, AppError> {
        let mut out = Vec::new();
        let path = self.inner.data_dir.join(POLICY_AUDIT_FILE);
        if let Ok(text) = tokio::fs::read_to_string(&path).await {
            for (n, line) in text.lines().enumerate() {
                let Ok(entry) = serde_json::from_str::<Value>(line) else {
                    continue;
                };
                let get = |k: &str| {
                    entry
                        .get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned()
                };
                out.push(AuditDto {
                    id: format!("policy-{n}"),
                    timestamp: get("at"),
                    kind: String::from("policy.decision"),
                    provider_id: get("provider_id"),
                    summary: format!("{} → {}", get("tool"), get("reason")),
                    decision: Some(get("decision")),
                });
            }
        }
        for stored in self
            .inner
            .core
            .store()
            .list_events()
            .await
            .map_err(CoreError::from)?
        {
            let e = stored.event;
            let summary = match e.event_type.as_str() {
                types::SESSION_CREATED => format!(
                    "sessão criada: {}",
                    e.payload.get("title").and_then(Value::as_str).unwrap_or("")
                ),
                types::AGENT_TOOL_STARTED => format!(
                    "ferramenta {}",
                    e.payload.get("name").and_then(Value::as_str).unwrap_or("?")
                ),
                types::APPROVAL_REQUESTED => format!(
                    "aprovação pedida: {}",
                    e.payload.get("tool").and_then(Value::as_str).unwrap_or("?")
                ),
                types::APPROVAL_RESOLVED => format!(
                    "aprovação: {}",
                    e.payload
                        .get("response")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                ),
                types::AGENT_TURN_FAILED => format!(
                    "turno falhou: {}",
                    e.payload
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("?")
                ),
                types::AGENT_TURN_CANCELLED => String::from("turno cancelado"),
                types::AGENT_DIED => String::from("o agente encerrou no meio do turno"),
                types::AGENT_TURN_COMPLETED => String::from("turno concluído"),
                types::SYSTEM_STARTED => String::from("Ultron iniciado"),
                _ => continue,
            };
            out.push(AuditDto {
                id: e.event_id.to_string(),
                timestamp: e.timestamp.to_rfc3339(),
                kind: e.event_type.clone(),
                provider_id: UiEvent::from(&e)
                    .provider_id
                    .unwrap_or_else(|| String::from("core")),
                summary,
                decision: None,
            });
        }
        out.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
        out.truncate(limit.max(1));
        Ok(out)
    }

    /// Grafo do vault: notas como nós, links resolvidos como arestas.
    pub async fn knowledge_graph(&self) -> Result<GraphDto, AppError> {
        let Some(vault) = self.inner.vault.clone() else {
            return Ok(GraphDto {
                available: false,
                nodes: Vec::new(),
                edges: Vec::new(),
            });
        };
        tokio::task::spawn_blocking(move || {
            let index = vault.lock().unwrap_or_else(|e| e.into_inner());
            let notes = index
                .vault_list(None)
                .map_err(|e| AppError::Unavailable(e.to_string()))?;
            let notes: Vec<_> = notes.into_iter().take(400).collect();
            let mut nodes = Vec::with_capacity(notes.len());
            let mut edges = Vec::new();
            for note in &notes {
                let group = note
                    .path
                    .split_once('/')
                    .map(|(top, _)| top.to_owned())
                    .unwrap_or_else(|| String::from("raiz"));
                nodes.push(GraphNodeDto {
                    id: note.path.clone(),
                    label: note.title.clone(),
                    group,
                    summary: note.note_type.clone().unwrap_or_default(),
                });
                if let Ok(links) = index.vault_links(&note.path) {
                    for target in links.outgoing {
                        edges.push(GraphEdgeDto {
                            from: note.path.clone(),
                            to: target,
                            relation: String::from("link"),
                        });
                    }
                }
            }
            let ids: std::collections::HashSet<&str> =
                nodes.iter().map(|n| n.id.as_str()).collect();
            edges.retain(|e| ids.contains(e.to.as_str()));
            Ok(GraphDto {
                available: true,
                nodes,
                edges,
            })
        })
        .await
        .map_err(|e| AppError::Unavailable(e.to_string()))?
    }

    /// Transcreve um WAV gravado pelo Push-to-Talk.
    pub async fn transcribe(&self, wav: Vec<u8>) -> Result<String, AppError> {
        let stt = self.stt().ok_or_else(|| {
            AppError::Unavailable(String::from(
                "transcrição ainda não instalada: use Instalar voz (o Ultron baixa sozinho)",
            ))
        })?;
        self.interrupt_speech(); // barge-in: o usuário falou
        tokio::task::spawn_blocking(move || {
            use ultron_voice::SttEngine;
            let clip = decode_wav(&wav)?;
            stt.transcribe(&clip)
        })
        .await
        .map_err(|e| AppError::Unavailable(e.to_string()))?
        .map_err(|e| AppError::Invalid(e.to_string()))
    }

    /// Transcreve uma frase do microfone aberto (`ultron listen`) sem cortar
    /// a fala em andamento: sem cancelamento de eco, a frase pode ser a
    /// própria voz do Ultron, e quem decide interromper é a palavra de
    /// ativação.
    pub async fn transcribe_ambient(
        &self,
        clip: ultron_voice::AudioClip,
    ) -> Result<String, AppError> {
        let stt = self.stt().ok_or_else(|| {
            AppError::Unavailable(String::from("transcrição ainda não instalada"))
        })?;
        tokio::task::spawn_blocking(move || {
            use ultron_voice::SttEngine;
            stt.transcribe(&clip)
        })
        .await
        .map_err(|e| AppError::Unavailable(e.to_string()))?
        .map_err(|e| AppError::Invalid(e.to_string()))
    }

    /// Fala o texto pela voz do sistema (bloqueia até terminar ou ser
    /// interrompido por `stop_speaking`).
    pub async fn speak(&self, text: &str) -> Result<SpeechDto, AppError> {
        let tts = self.tts().ok_or_else(|| {
            AppError::Unavailable(String::from("nenhuma voz de saída no sistema"))
        })?;
        // Se a voz natural falhar (Piper apagado, sem player), a fala sai
        // pela voz do sistema em vez de ficar muda.
        let fallback = (self.tts_engine() == "piper")
            .then(|| self.inner.system_tts.clone())
            .flatten();
        let text = text.to_owned();
        let (sentences, interrupted) = tokio::task::spawn_blocking(move || {
            speak_blocking(&tts, &text).or_else(|err| match fallback {
                Some(system) => {
                    tracing::warn!(error = %err, "voz natural falhou; usando a do sistema");
                    speak_blocking(&system, &text)
                }
                None => Err(err),
            })
        })
        .await
        .map_err(|e| AppError::Unavailable(e.to_string()))?
        .map_err(|e| AppError::Unavailable(e.to_string()))?;
        Ok(SpeechDto {
            sentences,
            interrupted,
        })
    }

    pub fn stop_speaking(&self) {
        self.interrupt_speech();
    }

    pub async fn shutdown(self) -> Result<(), AppError> {
        let core = self.inner.core.clone();
        drop(self);
        Ok(core.shutdown().await?)
    }
}

/// Confere se o `ultron-hook` fala a mesma versão do contrato que o app.
fn hook_protocol(hook: &Path) -> Result<(), String> {
    let expected = format!("ultron-hook {}", ultron_security::HOOK_PROTOCOL);
    let rebuild = "recompile com `cargo build -p ultron-security --bin ultron-hook`";
    let mut command = std::process::Command::new(hook);
    command
        .arg("version")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    match command.output() {
        Ok(out) if String::from_utf8_lossy(&out.stdout).trim() == expected => Ok(()),
        Ok(_) => Err(format!(
            "ultron-hook desatualizado em {} (o app precisa de {expected}); {rebuild}",
            hook.display()
        )),
        Err(e) => Err(format!(
            "ultron-hook em {} não roda ({e}); {rebuild}",
            hook.display()
        )),
    }
}

fn sibling_hook() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    ["ultron-hook", "ultron-hook.exe"]
        .iter()
        .map(|name| dir.join(name))
        .find(|p| p.is_file())
}

fn write_claude_policy(path: &Path, profile: AutonomyProfile) -> Result<(), AppError> {
    let config = PolicyConfig {
        profile,
        rules: claude_tool_rules(),
    };
    let bytes = serde_json::to_vec_pretty(&config).map_err(|e| AppError::Invalid(e.to_string()))?;
    write_private(path, &bytes)?;
    Ok(())
}
