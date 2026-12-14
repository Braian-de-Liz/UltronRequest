//! Ferramentas reais do motor Nativo.
//!
//! Toda chamada chega aqui só depois de `Allow` auditado pelo `PolicyEngine`.
//! Mesmo assim, cada caminho é normalizado de novo sob a raiz do projeto
//! (defesa em profundidade): nada fora da raiz é lido ou escrito.
//!
//! Os nomes seguem o formato aceito pelas APIs de modelo (`[a-z_]`), sem ponto.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{Value, json};
use ultron_core::{ToolExecution, ToolOutput, ToolRuntime};
use ultron_desktop::{
    OsOperator, PowerAction, Screenshot, SystemControl, find_window, parse_point,
};
use ultron_memory::VaultIndex;
use ultron_providers::{LlmImage, ToolDefinition};
use ultron_security::{RiskLevel, ScopeHandle, ToolRule, normalize_in};

use crate::agenda::{Agenda, AgendaKind, Repeat, now_line, parse_when};
use crate::cli_anything::{self, Harness};
use crate::external_mcp::ExternalMcps;
use crate::input_policy::InputPolicy;
use crate::procedures::Procedures;
use crate::recall::ConversationMemory;

pub const READ_FILE: &str = "read_file";
pub const LIST_DIR: &str = "list_dir";
pub const SEARCH_FILES: &str = "search_files";
pub const WRITE_FILE: &str = "write_file";
pub const VAULT_SEARCH: &str = "vault_search";
pub const VAULT_READ: &str = "vault_read";
pub const LIST_PROCESSES: &str = "list_processes";
pub const LIST_WINDOWS: &str = "list_windows";
pub const FOCUS_WINDOW: &str = "focus_window";
pub const LAUNCH_APP: &str = "launch_app";
pub const OPEN_APP: &str = "open_app";
pub const CLOSE_WINDOW: &str = "close_window";
pub const MOVE_WINDOW: &str = "move_window";
pub const TYPE_TEXT: &str = "type_text";
pub const CLICK_ELEMENT: &str = "click_element";
pub const PRESS_KEYS: &str = "press_keys";
pub const SCREENSHOT: &str = "screenshot";

/// Leituras do estado da tela que o agente repete de propósito no mesmo
/// turno (antes e depois de agir): não contam como ciclo no loop nativo.
pub const REPEATABLE_TOOLS: &[&str] = &[SCREENSHOT, LIST_WINDOWS, LIST_PROCESSES];
pub const CLI_LIST: &str = "cli_list";
pub const CLI_HELP: &str = "cli_help";
pub const CLI_RUN: &str = "cli_run";
pub const CLIPBOARD_READ: &str = "clipboard_read";
pub const CLIPBOARD_WRITE: &str = "clipboard_write";
pub const SET_VOLUME: &str = "set_volume";
pub const SET_BRIGHTNESS: &str = "set_brightness";
pub const LOCK_SCREEN: &str = "lock_screen";
pub const POWER: &str = "power";
pub const OPEN_FOLDER: &str = "open_folder";
pub const FIND_BOOKMARK: &str = "find_bookmark";
pub const TRASH_FILE: &str = "trash_file";
pub const UNDO_LAST_CHANGE: &str = "undo_last_change";
pub const REMEMBER: &str = "remember";
pub const SCHEDULE_REMINDER: &str = "schedule_reminder";
pub const SCHEDULE_TASK: &str = "schedule_task";
pub const LIST_SCHEDULE: &str = "list_schedule";
pub const CANCEL_SCHEDULE: &str = "cancel_schedule";
pub const START_RECORDING: &str = "start_recording";
pub const STOP_RECORDING: &str = "stop_recording";
pub const LIST_PROCEDURES: &str = "list_procedures";
pub const RUN_PROCEDURE: &str = "run_procedure";

/// Quantas alterações de arquivo dá para desfazer.
const MAX_UNDO: usize = 20;
/// Arquivos maiores que isso não guardam cópia (não dá para desfazer).
const MAX_UNDO_BYTES: u64 = 8 * 1024 * 1024;

/// Tempo limite de um comando dos CLIs do CLI-Anything (render no Blender,
/// exportação no LibreOffice... podem demorar).
const CLI_RUN_TIMEOUT: Duration = Duration::from_secs(300);
const CLI_HELP_TIMEOUT: Duration = Duration::from_secs(20);

const MAX_READ_BYTES: usize = 64 * 1024;
const MAX_FILE_FOR_SEARCH: u64 = 1024 * 1024;
const MAX_SEARCH_HITS: usize = 50;
const MAX_LIST_ENTRIES: usize = 500;
const SKIP_DIRS: [&str; 6] = [
    ".git",
    "target",
    "node_modules",
    "dist",
    ".venv",
    "__pycache__",
];

/// Regras padrão da política para estas ferramentas. Ler é L0; o que dá
/// para desfazer (abrir programa pelo nome, escrever arquivo com cópia,
/// Lixeira) é L1: auditado, sem aprovação. O resto pede aprovação no
/// perfil Assisted.
pub fn default_tool_rules() -> Vec<ToolRule> {
    let rule = |tool: &str, risk: RiskLevel, external_effect: bool| ToolRule {
        tool: tool.to_owned(),
        risk,
        external_effect,
    };
    vec![
        rule(READ_FILE, RiskLevel::L0, false),
        rule(LIST_DIR, RiskLevel::L0, false),
        rule(SEARCH_FILES, RiskLevel::L0, false),
        // Escrita fica sob a raiz do projeto e guarda cópia para desfazer.
        rule(WRITE_FILE, RiskLevel::L1, false),
        rule(VAULT_SEARCH, RiskLevel::L0, false),
        rule(VAULT_READ, RiskLevel::L0, false),
        rule(LIST_PROCESSES, RiskLevel::L0, false),
        rule(LIST_WINDOWS, RiskLevel::L0, false),
        rule(FOCUS_WINDOW, RiskLevel::L1, false),
        // Fecha como o X da barra de título: o programa pergunta se há algo
        // por salvar. Auditado, sem aprovação; as janelas do Ultron ficam de fora.
        rule(CLOSE_WINDOW, RiskLevel::L1, false),
        // Foca a janela e só então a move ou redimensiona; as do Ultron ficam de fora.
        rule(MOVE_WINDOW, RiskLevel::L1, false),
        // Só o nome do programa, sem argumentos nem scripts: abrir não age
        // em nada. Com argumentos o programa pode ser um interpretador
        // (`powershell -c ...`), então `launch_app` segue pedindo aprovação.
        rule(OPEN_APP, RiskLevel::L1, false),
        rule(LAUNCH_APP, RiskLevel::L2, false),
        // Clicar, digitar e teclar num programa comum: auditado, sem
        // aprovação. O classificador (`input_policy`) olha a janela-alvo e
        // eleva para aprovação em terminal, caixa Executar, programa como
        // administrador, app sensível ou tecla destrutiva; sem identificar a
        // janela, também pede (falha fechada).
        rule(CLICK_ELEMENT, RiskLevel::L1, false),
        rule(TYPE_TEXT, RiskLevel::L1, false),
        rule(PRESS_KEYS, RiskLevel::L1, false),
        // Só olha, mas a imagem vai para o provedor do modelo e pode mostrar
        // o que estiver aberto: L1 (o perfil Observador nega).
        rule(SCREENSHOT, RiskLevel::L1, false),
        // CLI-Anything: listar é consulta; a ajuda roda o programa, mas só
        // para ler; o comando mexe de verdade no programa e nos arquivos
        // (e alguns, como n8n ou OBS, falam com o mundo): sempre aprovação.
        rule(CLI_LIST, RiskLevel::L0, false),
        rule(CLI_HELP, RiskLevel::L1, false),
        rule(CLI_RUN, RiskLevel::L2, true),
        // Área de transferência: pode ter senha copiada e vai para o modelo;
        // escrever substitui o que o usuário copiou. Auditado.
        rule(CLIPBOARD_READ, RiskLevel::L1, false),
        rule(CLIPBOARD_WRITE, RiskLevel::L1, false),
        rule(SET_VOLUME, RiskLevel::L1, false),
        rule(SET_BRIGHTNESS, RiskLevel::L1, false),
        rule(LOCK_SCREEN, RiskLevel::L1, false),
        rule(OPEN_FOLDER, RiskLevel::L1, false),
        // Só lê os favoritos dos navegadores (nunca senhas nem cookies); o
        // resultado vai ao provedor do modelo, então fica auditado.
        rule(FIND_BOOKMARK, RiskLevel::L1, false),
        // Desligar perde o que não foi salvo: sempre aprovação.
        rule(POWER, RiskLevel::L2, true),
        // Lixeira e desfazer mexem em arquivos, mas dá para voltar atrás
        // (restaurar da Lixeira, desfazer de novo): auditado, como write_file.
        rule(TRASH_FILE, RiskLevel::L1, false),
        rule(UNDO_LAST_CHANGE, RiskLevel::L1, false),
        // Grava só na pasta do Ultron no vault: auditado, sem aprovação.
        rule(REMEMBER, RiskLevel::L1, false),
        // Agenda: lembrete só avisa; tarefa roda um pedido depois, sem o
        // usuário olhando, então agendar pede aprovação. Na hora, cada ação
        // da tarefa passa de novo pela política e pelas aprovações.
        rule(LIST_SCHEDULE, RiskLevel::L0, false),
        rule(SCHEDULE_REMINDER, RiskLevel::L1, false),
        rule(SCHEDULE_TASK, RiskLevel::L2, false),
        rule(CANCEL_SCHEDULE, RiskLevel::L1, false),
        // Procedimentos: gravar e listar não mexem em nada; repetir só
        // devolve os passos, e cada passo passa pela política de novo.
        rule(START_RECORDING, RiskLevel::L1, false),
        rule(STOP_RECORDING, RiskLevel::L1, false),
        rule(LIST_PROCEDURES, RiskLevel::L0, false),
        rule(RUN_PROCEDURE, RiskLevel::L1, false),
    ]
}

/// Ferramentas que agem no computador (janelas, teclado, mouse, programas,
/// processos externos, energia): a parada de emergência as bloqueia.
fn acts_on_computer(tool: &str) -> bool {
    matches!(
        tool,
        FOCUS_WINDOW
            | CLOSE_WINDOW
            | MOVE_WINDOW
            | OPEN_APP
            | LAUNCH_APP
            | TYPE_TEXT
            | CLICK_ELEMENT
            | PRESS_KEYS
            | CLI_RUN
            | POWER
    )
}

/// Runtime das ferramentas do app.
#[derive(Clone)]
pub struct AppTools {
    root: PathBuf,
    vault: Option<Arc<Mutex<VaultIndex>>>,
    os: Option<Arc<dyn OsOperator>>,
    project: Option<String>,
    cli: Arc<Vec<Harness>>,
    /// Escala da última captura de cada janela (id → pixels reais por pixel
    /// da imagem), para `click_element` aceitar coordenadas da imagem.
    captures: Arc<Mutex<HashMap<String, f64>>>,
    /// Pastas liberadas (vazio: só `root`).
    scope: ScopeHandle,
    system: Option<Arc<dyn SystemControl>>,
    /// Servidores MCP externos ligados ao Ultron.
    external: Option<Arc<ExternalMcps>>,
    /// Alterações de arquivo feitas pelo Ultron, da mais antiga à mais nova.
    undo: Arc<Mutex<Vec<UndoEntry>>>,
    /// Memória automática (fatos do usuário e resumos das conversas).
    memory: Option<Arc<ConversationMemory>>,
    /// Lembretes e tarefas agendadas.
    agenda: Option<Arc<Agenda>>,
    /// Gravação e procedimentos salvos.
    procedures: Option<Arc<Procedures>>,
    /// Parada de emergência: enquanto ligada, nenhuma ferramenta que age no
    /// computador (clicar, digitar, abrir, fechar...) executa.
    halted: Arc<AtomicBool>,
    /// Confere, na hora de digitar ou teclar, se a janela ainda é a que a
    /// política checou.
    input_policy: Option<Arc<InputPolicy>>,
}

/// Como era o arquivo antes de uma escrita do Ultron.
#[derive(Debug, Clone)]
struct UndoEntry {
    path: PathBuf,
    /// `None`: o arquivo não existia (desfazer apaga).
    previous: Option<Vec<u8>>,
}

impl std::fmt::Debug for AppTools {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppTools")
            .field("root", &self.root)
            .field("vault", &self.vault.is_some())
            .field("os", &self.os.is_some())
            .field("cli", &self.cli.len())
            .finish()
    }
}

impl AppTools {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            vault: None,
            os: None,
            project: None,
            cli: Arc::new(Vec::new()),
            captures: Arc::new(Mutex::new(HashMap::new())),
            scope: ScopeHandle::default(),
            system: None,
            external: None,
            undo: Arc::new(Mutex::new(Vec::new())),
            memory: None,
            agenda: None,
            procedures: None,
            halted: Arc::new(AtomicBool::new(false)),
            input_policy: None,
        }
    }

    /// Liga a parada de emergência compartilhada com o app.
    pub fn with_halt(mut self, halted: Arc<AtomicBool>) -> Self {
        self.halted = halted;
        self
    }

    /// Liga a gravação de procedimentos.
    pub fn with_procedures(mut self, procedures: Arc<Procedures>) -> Self {
        self.procedures = Some(procedures);
        self
    }

    /// Ação que deu certo: entra na gravação, se houver uma.
    fn observe(&self, tool: &str, input: &Value, result: &Result<String, String>) {
        if let (Some(procedures), Ok(output)) = (&self.procedures, result) {
            procedures.record(tool, input, output);
        }
    }

    fn procedure_call(&self, tool: &str, input: &Value) -> Result<String, String> {
        let procedures = self
            .procedures
            .as_ref()
            .ok_or_else(|| String::from("procedimentos desligados"))?;
        match tool {
            START_RECORDING => procedures.start(),
            STOP_RECORDING => procedures.stop(str_field(input, "name")?).map(|s| {
                format!(
                    "procedimento \"{}\" salvo com {} passos; para repetir: run_procedure",
                    s.title, s.steps
                )
            }),
            LIST_PROCEDURES => {
                let saved = procedures.list();
                let mut out = match procedures.recording() {
                    Some(n) => format!("Gravando agora ({n} passos)."),
                    None => String::from("Sem gravação em andamento."),
                };
                if saved.is_empty() {
                    out.push_str("\nNenhum procedimento salvo.");
                }
                for s in saved {
                    out.push_str(&format!("\n- {} ({} passos)", s.title, s.steps));
                }
                Ok(out)
            }
            _ => procedures.replay_instructions(str_field(input, "name")?),
        }
    }

    /// Liga as ferramentas da agenda.
    pub fn with_agenda(mut self, agenda: Arc<Agenda>) -> Self {
        self.agenda = Some(agenda);
        self
    }

    fn agenda_call(&self, tool: &str, input: &Value) -> Result<String, String> {
        let agenda = self
            .agenda
            .as_ref()
            .ok_or_else(|| String::from("agenda desligada"))?;
        match tool {
            LIST_SCHEDULE => {
                let items = agenda.list();
                let mut out = now_line();
                if items.is_empty() {
                    out.push_str("\nA agenda está vazia.");
                }
                for item in items {
                    out.push('\n');
                    out.push_str(&item.describe());
                }
                Ok(out)
            }
            CANCEL_SCHEDULE => {
                let removed = agenda.cancel(str_field(input, "id")?)?;
                Ok(format!("cancelado: {}", removed.describe()))
            }
            _ => {
                let (kind, field) = if tool == SCHEDULE_TASK {
                    (AgendaKind::Task, "prompt")
                } else {
                    (AgendaKind::Reminder, "text")
                };
                let due = parse_when(input, chrono::Local::now())?;
                let repeat = Repeat::parse(input.get("repeat").and_then(Value::as_str))?;
                let item = agenda.add(kind, str_field(input, field)?, due, repeat, "ultron")?;
                Ok(format!("agendado: {}", item.describe()))
            }
        }
    }

    /// Liga a ferramenta `remember`.
    pub fn with_memory(mut self, memory: Arc<ConversationMemory>) -> Self {
        self.memory = Some(memory);
        self
    }

    /// Ferramentas dos servidores MCP externos.
    pub fn with_external(mut self, external: Arc<ExternalMcps>) -> Self {
        self.external = Some(external);
        self
    }

    /// Regras da política: as do Ultron e as dos MCPs externos.
    pub fn rules(&self) -> Vec<ToolRule> {
        let mut rules = default_tool_rules();
        if let Some(external) = &self.external {
            rules.extend(external.rules());
        }
        rules
    }

    pub fn is_external(&self, tool: &str) -> bool {
        self.external.as_ref().is_some_and(|e| e.is_external(tool))
    }

    pub async fn call_external(&self, tool: &str, input: Value) -> Result<String, String> {
        let result = match &self.external {
            Some(external) => external.call(tool, input.clone()).await,
            None => Err(format!("ferramenta desconhecida: {tool}")),
        };
        self.observe(tool, &input, &result);
        result
    }

    /// Controles do sistema (área de transferência, volume, energia...).
    pub fn with_system(mut self, system: Arc<dyn SystemControl>) -> Self {
        self.system = Some(system);
        self
    }

    fn system(&self) -> Result<&Arc<dyn SystemControl>, String> {
        self.system
            .as_ref()
            .ok_or_else(|| String::from("controles do sistema desligados"))
    }

    fn system_call(&self, tool: &str, input: &Value) -> Result<String, String> {
        let system = self.system()?;
        let percent = |field: &str| -> Result<Option<u8>, String> {
            match input.get(field) {
                None | Some(Value::Null) => Ok(None),
                Some(v) => v
                    .as_u64()
                    .filter(|n| *n <= 100)
                    .map(|n| Some(n as u8))
                    .ok_or_else(|| format!("'{field}' deve ser um número de 0 a 100")),
            }
        };
        match tool {
            CLIPBOARD_READ => {
                let text = system.clipboard_text().map_err(|e| e.to_string())?;
                Ok(if text.is_empty() {
                    String::from("(área de transferência vazia ou sem texto)")
                } else if text.len() > MAX_READ_BYTES {
                    let mut end = MAX_READ_BYTES;
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    format!("{}\n… [truncado]", &text[..end])
                } else {
                    text
                })
            }
            CLIPBOARD_WRITE => {
                let text = str_field(input, "text")?;
                system.set_clipboard_text(text).map_err(|e| e.to_string())?;
                Ok(format!("copiado ({} caracteres)", text.chars().count()))
            }
            SET_VOLUME => {
                let level = percent("level")?;
                let muted = input.get("muted").and_then(Value::as_bool);
                if level.is_none() && muted.is_none() {
                    return Err(String::from("informe 'level' (0-100) ou 'muted'"));
                }
                system.set_volume(level, muted).map_err(|e| e.to_string())
            }
            SET_BRIGHTNESS => {
                let level = percent("level")?
                    .ok_or_else(|| String::from("campo obrigatório 'level' (0-100) ausente"))?;
                system.set_brightness(level).map_err(|e| e.to_string())?;
                Ok(format!("brilho em {level}%"))
            }
            LOCK_SCREEN => {
                system.lock_screen().map_err(|e| e.to_string())?;
                Ok(String::from("tela bloqueada"))
            }
            POWER => {
                let raw = str_field(input, "action")?;
                let action = PowerAction::parse(raw).ok_or_else(|| {
                    format!("ação '{raw}' desconhecida: use shutdown, restart ou sleep")
                })?;
                system.power(action).map_err(|e| e.to_string())?;
                Ok(format!("pedido para {} enviado", action.label()))
            }
            OPEN_FOLDER => {
                let raw = input.get("path").and_then(Value::as_str).unwrap_or(".");
                let path = self.resolve(raw)?;
                if !path.exists() {
                    return Err(format!("não existe: {}", self.rel(&path)));
                }
                system
                    .open_in_file_manager(&path)
                    .map_err(|e| e.to_string())?;
                Ok(format!("aberto: {}", path.display()))
            }
            TRASH_FILE => {
                let path = self.resolve(str_field(input, "path")?)?;
                if !path.exists() {
                    return Err(format!("não existe: {}", self.rel(&path)));
                }
                let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
                if path == root || self.scope.get().roots.contains(&path) {
                    return Err(String::from(
                        "não mando para a lixeira uma pasta liberada inteira",
                    ));
                }
                system.move_to_trash(&path).map_err(|e| e.to_string())?;
                Ok(format!(
                    "na lixeira (dá para restaurar de lá): {}",
                    self.rel(&path)
                ))
            }
            other => Err(format!("ferramenta desconhecida: {other}")),
        }
    }

    /// Guarda como o arquivo está antes de o Ultron mudar.
    fn remember(&self, path: &Path) {
        let previous = match std::fs::metadata(path) {
            Ok(meta) if meta.len() > MAX_UNDO_BYTES => return,
            Ok(_) => match std::fs::read(path) {
                Ok(bytes) => Some(bytes),
                Err(_) => return,
            },
            Err(_) => None,
        };
        let mut undo = self.undo.lock().unwrap_or_else(|e| e.into_inner());
        undo.push(UndoEntry {
            path: path.to_path_buf(),
            previous,
        });
        if undo.len() > MAX_UNDO {
            undo.remove(0);
        }
    }

    fn undo_last_change(&self) -> Result<String, String> {
        let entry = self
            .undo
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop()
            .ok_or_else(|| String::from("nada para desfazer nesta sessão do Ultron"))?;
        let shown = self.rel(&entry.path);
        match entry.previous {
            Some(bytes) => {
                std::fs::write(&entry.path, bytes)
                    .map_err(|e| format!("não foi possível restaurar {shown}: {e}"))?;
                Ok(format!("restaurado como estava antes: {shown}"))
            }
            None => {
                if entry.path.exists() {
                    std::fs::remove_file(&entry.path)
                        .map_err(|e| format!("não foi possível remover {shown}: {e}"))?;
                }
                Ok(format!("removido (não existia antes): {shown}"))
            }
        }
    }

    /// CLIs do CLI-Anything que o agente pode usar (ver `cli_anything::discover`).
    pub fn with_cli_harnesses(mut self, harnesses: Vec<Harness>) -> Self {
        self.cli = Arc::new(harnesses);
        self
    }

    fn harness(&self, input: &Value) -> Result<&Harness, String> {
        let name = str_field(input, "program")?;
        self.cli.iter().find(|h| h.name == name).ok_or_else(|| {
            format!(
                "CLI '{name}' não instalado; disponíveis: {}",
                self.cli_names()
            )
        })
    }

    fn cli_names(&self) -> String {
        if self.cli.is_empty() {
            return String::from("nenhum");
        }
        self.cli
            .iter()
            .map(|h| h.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn cli_call(&self, tool: &str, input: &Value) -> Result<String, String> {
        match tool {
            CLI_LIST => Ok(if self.cli.is_empty() {
                String::from("nenhum CLI do CLI-Anything instalado")
            } else {
                self.cli
                    .iter()
                    .map(|h| format!("{} ({}{})", h.name, cli_anything::PREFIX, h.name))
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
            CLI_HELP => {
                let harness = self.harness(input)?;
                let mut args: Vec<String> = string_array(input, "command")?;
                args.push(String::from("--help"));
                cli_anything::run(&harness.path, &args, &self.root, CLI_HELP_TIMEOUT)
            }
            CLI_RUN => {
                let harness = self.harness(input)?;
                let args = string_array(input, "args")?;
                if args.is_empty() {
                    return Err(String::from(
                        "campo 'args' vazio; o modo interativo não é usado pelo agente",
                    ));
                }
                // `--json` primeiro: resposta organizada, que o modelo lê melhor.
                let json = input.get("json").and_then(Value::as_bool).unwrap_or(true);
                let mut full = Vec::with_capacity(args.len() + 1);
                if json && !args.iter().any(|a| a == "--json") {
                    full.push(String::from("--json"));
                }
                full.extend(args);
                cli_anything::run(&harness.path, &full, &self.root, CLI_RUN_TIMEOUT)
            }
            _ => Err(format!("ferramenta desconhecida: {tool}")),
        }
    }

    pub fn with_vault(mut self, vault: Arc<Mutex<VaultIndex>>, project: Option<String>) -> Self {
        self.vault = Some(vault);
        self.project = project;
        self
    }

    /// Pastas em que as ferramentas de arquivo podem mexer (além de `root`,
    /// que é só o ponto de partida dos caminhos relativos).
    pub fn with_scope(mut self, scope: ScopeHandle) -> Self {
        self.scope = scope;
        self
    }

    /// Classificador de entradas simuladas: na execução, confere se a
    /// janela de `type_text` e `press_keys` ainda é a checada pela política.
    pub fn with_input_policy(mut self, policy: Arc<InputPolicy>) -> Self {
        self.input_policy = Some(policy);
        self
    }

    pub fn with_os(mut self, os: Arc<dyn OsOperator>) -> Self {
        self.os = Some(os);
        self
    }

    fn resolve(&self, raw: &str) -> Result<PathBuf, String> {
        let root = std::fs::canonicalize(&self.root).map_err(|e| format!("raiz inválida: {e}"))?;
        normalize_in(&root, &self.scope.get(), raw).map_err(|e| format!("caminho recusado: {e}"))
    }

    fn rel(&self, path: &Path) -> String {
        let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        path.strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    fn read_file(&self, input: &Value) -> Result<String, String> {
        let path = self.resolve(str_field(input, "path")?)?;
        let bytes = std::fs::read(&path).map_err(|e| format!("não foi possível ler: {e}"))?;
        if bytes.contains(&0) {
            return Err(String::from("arquivo binário"));
        }
        let text = String::from_utf8_lossy(&bytes);
        Ok(if text.len() > MAX_READ_BYTES {
            let mut end = MAX_READ_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            format!(
                "{}\n… [truncado: {} de {} bytes]",
                &text[..end],
                end,
                text.len()
            )
        } else {
            text.into_owned()
        })
    }

    fn list_dir(&self, input: &Value) -> Result<String, String> {
        let raw = input.get("path").and_then(Value::as_str).unwrap_or(".");
        let dir = self.resolve(raw)?;
        let mut entries: Vec<String> = std::fs::read_dir(&dir)
            .map_err(|e| format!("não foi possível listar: {e}"))?
            .filter_map(Result::ok)
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    format!("{name}/")
                } else {
                    name
                }
            })
            .collect();
        entries.sort();
        let total = entries.len();
        entries.truncate(MAX_LIST_ENTRIES);
        let mut out = entries.join("\n");
        if total > MAX_LIST_ENTRIES {
            out.push_str(&format!(
                "\n… [{total} entradas, mostrando {MAX_LIST_ENTRIES}]"
            ));
        }
        if out.is_empty() {
            out = String::from("(pasta vazia)");
        }
        Ok(out)
    }

    fn search_files(&self, input: &Value) -> Result<String, String> {
        let query = str_field(input, "query")?;
        let needle = query.to_lowercase();
        let raw = input.get("path").and_then(Value::as_str).unwrap_or(".");
        let start = self.resolve(raw)?;
        let mut hits = Vec::new();
        let mut stack = vec![start];
        while let Some(dir) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<_> = read.filter_map(Result::ok).collect();
            children.sort_by_key(|e| e.file_name());
            for entry in children {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_symlink() {
                    continue;
                }
                if kind.is_dir() {
                    let name = entry.file_name();
                    if !SKIP_DIRS.iter().any(|s| name == *s) {
                        stack.push(path);
                    }
                    continue;
                }
                if entry
                    .metadata()
                    .is_ok_and(|m| m.len() > MAX_FILE_FOR_SEARCH)
                {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                if bytes.contains(&0) {
                    continue;
                }
                let text = String::from_utf8_lossy(&bytes);
                for (n, line) in text.lines().enumerate() {
                    if line.to_lowercase().contains(&needle) {
                        let line = line.trim();
                        let line: String = line.chars().take(200).collect();
                        hits.push(format!("{}:{}: {line}", self.rel(&path), n + 1));
                        if hits.len() >= MAX_SEARCH_HITS {
                            hits.push(format!("… [parado em {MAX_SEARCH_HITS} resultados]"));
                            return Ok(hits.join("\n"));
                        }
                    }
                }
            }
        }
        Ok(if hits.is_empty() {
            format!("nenhum resultado para \"{query}\"")
        } else {
            hits.join("\n")
        })
    }

    fn write_file(&self, input: &Value) -> Result<String, String> {
        let path = self.resolve(str_field(input, "path")?)?;
        let content = input
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| String::from("campo obrigatório 'content' ausente"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("não foi possível criar a pasta: {e}"))?;
        }
        self.remember(&path);
        std::fs::write(&path, content).map_err(|e| format!("não foi possível gravar: {e}"))?;
        Ok(format!(
            "gravado: {} ({} bytes)",
            self.rel(&path),
            content.len()
        ))
    }

    fn vault(&self) -> Result<std::sync::MutexGuard<'_, VaultIndex>, String> {
        self.vault
            .as_ref()
            .ok_or_else(|| String::from("nenhum vault configurado"))
            .map(|v| v.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn vault_search(&self, input: &Value) -> Result<String, String> {
        let query = str_field(input, "query")?;
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(8)
            .clamp(1, 25) as usize;
        let hits = self
            .vault()?
            .vault_search(query, None, limit)
            .map_err(|e| e.to_string())?;
        if hits.is_empty() {
            return Ok(format!("nenhuma nota para \"{query}\""));
        }
        Ok(hits
            .into_iter()
            .map(|h| {
                let heading = h.heading.map(|x| format!(" › {x}")).unwrap_or_default();
                format!("{}{heading} ({})\n{}", h.title, h.path, h.snippet)
            })
            .collect::<Vec<_>>()
            .join("\n\n"))
    }

    fn vault_read(&self, input: &Value) -> Result<String, String> {
        let note = str_field(input, "note")?;
        let heading = input.get("heading").and_then(Value::as_str);
        let excerpt = self
            .vault()?
            .vault_read(note, heading, MAX_READ_BYTES)
            .map_err(|e| e.to_string())?;
        Ok(if excerpt.truncated {
            format!("{}\n… [truncado]", excerpt.content)
        } else {
            excerpt.content
        })
    }

    fn os(&self) -> Result<&Arc<dyn OsOperator>, String> {
        self.os
            .as_ref()
            .ok_or_else(|| String::from("operador de sistema desligado"))
    }

    fn os_call(&self, tool: &str, input: &Value) -> Result<String, String> {
        let os = self.os()?;
        if let Some(policy) = &self.input_policy {
            policy.confirm(tool, input)?;
        }
        match tool {
            LIST_PROCESSES => {
                let mut procs = os.list_processes().map_err(|e| e.to_string())?;
                procs.sort_by(|a, b| a.name.cmp(&b.name));
                Ok(procs
                    .into_iter()
                    .take(300)
                    .map(|p| format!("{} {}", p.pid, p.name))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            LIST_WINDOWS => Ok(os
                .list_windows()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|w| format!("{} {}", w.id, w.title))
                .collect::<Vec<_>>()
                .join("\n")),
            FOCUS_WINDOW => {
                let w = os
                    .focus_window(str_field(input, "title")?)
                    .map_err(|e| e.to_string())?;
                Ok(format!("janela em foco: {}", w.title))
            }
            MOVE_WINDOW => {
                let title = str_field(input, "title")?;
                let int = |field: &str| {
                    input.get(field).and_then(Value::as_i64).map(|v| {
                        i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX })
                    })
                };
                let state = match input.get("state").and_then(Value::as_str) {
                    None => None,
                    Some("maximize") => Some(ultron_desktop::ShowState::Maximize),
                    Some("minimize") => Some(ultron_desktop::ShowState::Minimize),
                    Some("restore") => Some(ultron_desktop::ShowState::Restore),
                    Some(other) => {
                        return Err(format!(
                            "state '{other}' inválido: use maximize, minimize ou restore"
                        ));
                    }
                };
                let placement = ultron_desktop::Placement {
                    state,
                    x: int("x"),
                    y: int("y"),
                    width: int("width"),
                    height: int("height"),
                };
                if placement == ultron_desktop::Placement::default() {
                    return Err(String::from("informe state e/ou x, y, width, height"));
                }
                let w = os
                    .move_window(title, placement)
                    .map_err(|e| e.to_string())?;
                Ok(format!("janela ajustada: {}", w.title))
            }
            CLOSE_WINDOW => {
                let w = os
                    .close_window(str_field(input, "title")?)
                    .map_err(|e| e.to_string())?;
                Ok(format!(
                    "pedido de fechar enviado a: {} (se o programa perguntar algo, como salvar, a janela continua aberta)",
                    w.title
                ))
            }
            OPEN_APP => {
                let app = plain_app_target(str_field(input, "app")?)?;
                let pid = os.launch_app(app, &[]).map_err(|e| e.to_string())?;
                Ok(if pid == 0 {
                    format!("{app} aberto")
                } else {
                    format!("{app} iniciado (pid {pid})")
                })
            }
            LAUNCH_APP => {
                let app = str_field(input, "app")?;
                let args: Vec<String> = input
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let pid = os.launch_app(app, &args).map_err(|e| e.to_string())?;
                // pid 0: aberto pelo Windows (app da Store, atalho...), sem
                // um processo próprio conhecido.
                Ok(if pid == 0 {
                    format!("{app} aberto")
                } else {
                    format!("{app} iniciado (pid {pid})")
                })
            }
            TYPE_TEXT => {
                let window = str_field(input, "window")?;
                let text = input
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| String::from("campo obrigatório 'text' ausente"))?;
                os.type_text(window, text).map_err(|e| e.to_string())?;
                Ok(format!(
                    "digitado em {window}: {} caracteres",
                    text.chars().count()
                ))
            }
            CLICK_ELEMENT => {
                let window = str_field(input, "window")?;
                let element = str_field(input, "element")?;
                // Coordenada de uma captura reduzida → coordenada real.
                if let Some((x, y)) = parse_point(element)
                    && let Some((id, scale)) = self.capture_scale(os.as_ref(), window)
                {
                    let real = |v: u32| (f64::from(v) * scale).round() as u32;
                    let (rx, ry) = (real(x), real(y));
                    os.click_element(&id, &format!("{rx},{ry}"))
                        .map_err(|e| e.to_string())?;
                    return Ok(if (rx, ry) == (x, y) {
                        format!("clicado em {x},{y} em {window}")
                    } else {
                        format!("clicado em {x},{y} da captura ({rx},{ry} na janela) em {window}")
                    });
                }
                os.click_element(window, element)
                    .map_err(|e| e.to_string())?;
                Ok(format!("clicado: {element} em {window}"))
            }
            PRESS_KEYS => {
                let keys = str_field(input, "keys")?;
                let window = input
                    .get("window")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|w| !w.is_empty());
                os.press_keys(window, keys).map_err(|e| e.to_string())?;
                Ok(match window {
                    Some(w) => format!("teclas {keys} em {w}"),
                    None => format!("teclas {keys} na janela em foco"),
                })
            }
            _ => Err(format!("ferramenta desconhecida: {tool}")),
        }
    }
}

impl AppTools {
    /// Janela capturada antes → (id, escala).
    fn capture_scale(&self, os: &dyn OsOperator, window: &str) -> Option<(String, f64)> {
        let captures = self.captures.lock().unwrap_or_else(|e| e.into_inner());
        if captures.is_empty() {
            return None;
        }
        let id = find_window(os.list_windows().ok()?, window).ok()?.id;
        captures.get(&id).map(|scale| (id, *scale))
    }

    /// Captura da tela ou de uma janela: texto para o modelo + a imagem.
    pub(crate) fn screenshot(&self, input: &Value) -> Result<(String, LlmImage), String> {
        let os = self.os()?;
        let window = input
            .get("window")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|w| !w.is_empty());
        let (text, shot) = match window {
            None => {
                let shot = os.capture_screen().map_err(|e| e.to_string())?;
                let text = format!(
                    "Captura da tela inteira: imagem {}x{} (tela real {}x{}). Para clicar, \
                     capture a janela desejada com screenshot(window) e use as coordenadas \
                     daquela imagem.",
                    shot.width, shot.height, shot.source_width, shot.source_height
                );
                (text, shot)
            }
            Some(query) => {
                let (info, shot) = os.capture_window(query).map_err(|e| e.to_string())?;
                self.captures
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(info.id.clone(), shot.scale());
                let text = format!(
                    "Captura da janela {} ({}): imagem {}x{} (área real {}x{}). \
                     click_element aceita \"x,y\" nas coordenadas desta imagem; o Ultron \
                     converte para a janela.",
                    info.id,
                    info.title,
                    shot.width,
                    shot.height,
                    shot.source_width,
                    shot.source_height
                );
                (text, shot)
            }
        };
        Ok((text, png_image(&shot)))
    }
}

fn png_image(shot: &Screenshot) -> LlmImage {
    LlmImage {
        media_type: String::from("image/png"),
        data: ultron_desktop::image::base64(&shot.png),
    }
}

/// Extensões que o Windows executa como script ou instalador ao abrir.
const SCRIPT_EXTS: [&str; 16] = [
    "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "msi", "msp",
    "scr", "reg", "url",
];

/// Nome de programa aceito por `open_app`: só o nome de algo instalado
/// (PATH, programas registrados, menu Iniciar). Caminho, script e
/// instalador ficam de fora: rodariam um arquivo qualquer sem aprovação.
fn plain_app_target(app: &str) -> Result<&str, String> {
    match web_address(app) {
        Some(url) => Ok(url),
        None => plain_app_name(app),
    }
}

/// Endereço web `http(s)://` simples, que abre no navegador padrão. Só
/// esses dois esquemas e sem espaço ou controle: o resto (`file:`, `ms-*:`,
/// `javascript:`) seguiria para outro programa.
fn web_address(app: &str) -> Option<&str> {
    let app = app.trim();
    let rest = app
        .strip_prefix("https://")
        .or_else(|| app.strip_prefix("http://"))?;
    let ok = !rest.is_empty() && !app.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(app)
}

fn plain_app_name(app: &str) -> Result<&str, String> {
    let app = app.trim();
    if app.is_empty() {
        return Err(String::from("programa vazio"));
    }
    if app.contains(['/', '\\', ':']) || app.starts_with('.') {
        return Err(format!(
            "{app}: open_app aceita só o nome do programa, não um caminho; use launch_app (pede aprovação)"
        ));
    }
    let ext = Path::new(app)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if ext.is_some_and(|e| SCRIPT_EXTS.contains(&e.as_str())) {
        return Err(format!(
            "{app}: scripts e instaladores não abrem por open_app; use launch_app (pede aprovação)"
        ));
    }
    Ok(app)
}

fn str_field<'a>(input: &'a Value, field: &str) -> Result<&'a str, String> {
    input
        .get(field)
        .and_then(Value::as_str)
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("campo obrigatório '{field}' ausente"))
}

/// Lista de strings opcional; qualquer item que não seja texto é erro (em
/// vez de ser descartado em silêncio e mudar o comando).
fn string_array(input: &Value, field: &str) -> Result<Vec<String>, String> {
    match input.get(field) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| format!("'{field}' deve ser uma lista de textos"))
            })
            .collect(),
        Some(_) => Err(format!("'{field}' deve ser uma lista de textos")),
    }
}

fn def(name: &str, description: &str, schema: Value) -> ToolDefinition {
    ToolDefinition {
        name: name.to_owned(),
        description: description.to_owned(),
        input_schema: schema,
    }
}

#[async_trait]
impl ToolRuntime for AppTools {
    async fn run(&self, call: ToolExecution) -> ToolOutput {
        if self.is_external(&call.tool) {
            return match self.call_external(&call.tool, call.input.clone()).await {
                Ok(text) => ToolOutput::ok(text),
                Err(text) => ToolOutput::err(text),
            };
        }
        let this = self.clone();
        let tool = call.tool.clone();
        let input = call.input.clone();
        // Disco e processos são bloqueantes: fora do executor assíncrono.
        let result = tokio::task::spawn_blocking(move || match tool.as_str() {
            SCREENSHOT => this
                .screenshot(&input)
                .map(|(text, image)| (text, Some(image))),
            other => this.call_text(other, &input).map(|text| (text, None)),
        })
        .await
        .unwrap_or_else(|e| Err(format!("ferramenta falhou: {e}")));
        match result {
            Ok((text, None)) => ToolOutput::ok(text),
            Ok((text, Some(image))) => ToolOutput::ok(text).with_image(image),
            Err(text) => ToolOutput::err(text),
        }
    }

    fn definitions(&self) -> Vec<ToolDefinition> {
        self.tool_definitions()
    }
}

impl AppTools {
    pub(crate) fn call_text(&self, tool: &str, input: &Value) -> Result<String, String> {
        let result = self.dispatch(tool, input);
        self.observe(tool, input, &result);
        result
    }

    fn dispatch(&self, tool: &str, input: &Value) -> Result<String, String> {
        if self.halted.load(Ordering::SeqCst) && acts_on_computer(tool) {
            return Err(String::from(
                "parada de emergência ativa: o usuário interrompeu o Ultron. Nada foi                  executado; espere a próxima mensagem do usuário.",
            ));
        }
        match tool {
            START_RECORDING | STOP_RECORDING | LIST_PROCEDURES | RUN_PROCEDURE => {
                self.procedure_call(tool, input)
            }
            READ_FILE => self.read_file(input),
            LIST_DIR => self.list_dir(input),
            SEARCH_FILES => self.search_files(input),
            WRITE_FILE => self.write_file(input),
            VAULT_SEARCH => self.vault_search(input),
            VAULT_READ => self.vault_read(input),
            LIST_PROCESSES | LIST_WINDOWS | FOCUS_WINDOW | CLOSE_WINDOW | MOVE_WINDOW
            | OPEN_APP | LAUNCH_APP | TYPE_TEXT | CLICK_ELEMENT | PRESS_KEYS => {
                self.os_call(tool, input)
            }
            CLI_LIST | CLI_HELP | CLI_RUN => self.cli_call(tool, input),
            CLIPBOARD_READ | CLIPBOARD_WRITE | SET_VOLUME | SET_BRIGHTNESS | LOCK_SCREEN
            | POWER | OPEN_FOLDER | TRASH_FILE => self.system_call(tool, input),
            UNDO_LAST_CHANGE => self.undo_last_change(),
            FIND_BOOKMARK => {
                let query = str_field(input, "query")?;
                let limit = input
                    .get("limit")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok());
                Ok(crate::bookmarks::search(
                    &crate::bookmarks::browser_roots(),
                    query,
                    limit,
                ))
            }
            LIST_SCHEDULE | SCHEDULE_REMINDER | SCHEDULE_TASK | CANCEL_SCHEDULE => {
                self.agenda_call(tool, input)
            }
            REMEMBER => match &self.memory {
                Some(memory) => memory.remember(str_field(input, "fact")?),
                None => Err(String::from("memória desligada (nenhum vault)")),
            },
            other => Err(format!("ferramenta desconhecida: {other}")),
        }
    }

    pub(crate) fn tool_definitions(&self) -> Vec<ToolDefinition> {
        let path = json!({ "type": "string", "description": "Caminho relativo à raiz do projeto" });
        let mut defs = vec![
            def(
                READ_FILE,
                "Lê um arquivo de texto do projeto.",
                json!({ "type": "object", "properties": { "path": path }, "required": ["path"] }),
            ),
            def(
                LIST_DIR,
                "Lista uma pasta do projeto (padrão: a raiz).",
                json!({ "type": "object", "properties": { "path": path } }),
            ),
            def(
                FIND_BOOKMARK,
                "Procura nos favoritos dos navegadores (Chrome, Edge, Brave, Opera, Vivaldi) pelo nome, pasta ou link e devolve título e URL. Use para achar um link do usuário (pasta do Drive, um site) e abra depois com open_app e a URL. Lê só os favoritos: não varra o perfil do navegador pelo terminal.",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Palavras do nome, da pasta ou do link; todas precisam aparecer. Sem diferenciar acentos." },
                        "limit": { "type": "integer", "description": "Máximo de resultados (1 a 25, padrão 10)" },
                    },
                    "required": ["query"],
                }),
            ),
            def(
                SEARCH_FILES,
                "Procura um texto nos arquivos do projeto e devolve arquivo:linha.",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "path": path,
                    },
                    "required": ["query"],
                }),
            ),
            def(
                WRITE_FILE,
                "Cria ou substitui um arquivo do projeto. Pede aprovação do usuário.",
                json!({
                    "type": "object",
                    "properties": { "path": path, "content": { "type": "string" } },
                    "required": ["path", "content"],
                }),
            ),
        ];
        if self.vault.is_some() {
            defs.push(def(
                VAULT_SEARCH,
                "Busca nas notas do vault (memória de longo prazo do usuário).",
                json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 25 },
                    },
                    "required": ["query"],
                }),
            ));
            defs.push(def(
                VAULT_READ,
                "Lê uma nota do vault (caminho relativo ao vault), opcionalmente só uma seção.",
                json!({
                    "type": "object",
                    "properties": {
                        "note": { "type": "string" },
                        "heading": { "type": "string" },
                    },
                    "required": ["note"],
                }),
            ));
        }
        if self.os.is_some() {
            let empty = json!({ "type": "object", "properties": {} });
            defs.push(def(
                LIST_PROCESSES,
                "Lista os processos em execução.",
                empty.clone(),
            ));
            defs.push(def(
                LIST_WINDOWS,
                "Lista as janelas abertas: id e título (no Windows, com o programa entre colchetes). Quando um título se repete ou é vago, use o id nas outras ferramentas: um título que casa com várias janelas é recusado com a lista das candidatas.",
                empty,
            ));
            defs.push(def(
                FOCUS_WINDOW,
                "Traz para a frente a janela pelo id ou por parte do título (se várias casarem, use o id). Não foca as janelas do próprio Ultron.",
                json!({ "type": "object", "properties": { "title": { "type": "string" } }, "required": ["title"] }),
            ));
            defs.push(def(
                MOVE_WINDOW,
                "Foca a janela (id ou parte do título) e a move, redimensiona, maximiza, minimiza ou restaura. Use esta ferramenta, e não press_keys com win+setas ou alt+espaço, para mover janelas: o alvo é sempre a janela indicada, nunca o Ultron. x, y, width e height em pixels de tela (opcionais); state: maximize, minimize ou restore. Não pede aprovação.",
                json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "x": { "type": "integer" },
                        "y": { "type": "integer" },
                        "width": { "type": "integer" },
                        "height": { "type": "integer" },
                        "state": { "type": "string", "enum": ["maximize", "minimize", "restore"] },
                    },
                    "required": ["title"],
                }),
            ));
            defs.push(def(
                CLOSE_WINDOW,
                "Fecha uma janela pelo id ou parte do título, como o X da barra de título (o programa pode perguntar se salva). Use esta ferramenta, e não press_keys com alt+f4, para encerrar uma janela: não depende de foco e nunca fecha o Ultron. Não pede aprovação.",
                json!({ "type": "object", "properties": { "title": { "type": "string" } }, "required": ["title"] }),
            ));
            defs.push(def(
                OPEN_APP,
                "Abre um programa pelo nome (ex.: \"spotify\", \"notepad\", \"Calculadora\"), sem argumentos: executável no PATH ou, no Windows, o nome no menu Iniciar. Também abre um endereço web http(s):// no navegador padrão (ex.: \"https://www.youtube.com\"). Não pede aprovação. Para passar argumentos use launch_app.",
                json!({ "type": "object", "properties": { "app": { "type": "string" } }, "required": ["app"] }),
            ));
            defs.push(def(
                LAUNCH_APP,
                "Abre um programa (sem shell) com argumentos: executável ou caminho; no Windows também o nome no menu Iniciar (apps da Store) ou um atalho. Pede aprovação do usuário (o usuário pode aprovar o mesmo programa por 15 minutos, exceto shells e interpretadores); para só abrir um programa ou um endereço web, use open_app.",
                json!({
                    "type": "object",
                    "properties": {
                        "app": { "type": "string" },
                        "args": { "type": "array", "items": { "type": "string" } },
                    },
                    "required": ["app"],
                }),
            ));
            defs.push(def(
                TYPE_TEXT,
                "Digita um texto na janela indicada (id ou parte do título; se várias casarem, use o id). Nunca digita nas janelas do próprio Ultron. Não pede aprovação em programas comuns; pede em terminal, caixa Executar, programa como administrador e apps sensíveis (senhas, login).",
                json!({
                    "type": "object",
                    "properties": {
                        "window": { "type": "string" },
                        "text": { "type": "string" },
                    },
                    "required": ["window", "text"],
                }),
            ));
            defs.push(def(
                PRESS_KEYS,
                "Pressiona teclas e atalhos, como um teclado: \"enter\", \"ctrl+s\", \"alt+tab\", \"win+r\", \"ctrl+shift+esc\"; vários em sequência separados por espaço (\"ctrl+a delete\"). Nomes: letras, números, f1-f24, enter, tab, esc, space, backspace, delete, home, end, pageup, pagedown, up/down/left/right, volumeup/volumedown/mute, playpause. Com 'window' (id ou parte do título) foca a janela antes; sem, vale para a janela em foco, e é recusado se ela for o próprio Ultron. Prefira sempre informar 'window'. Para fechar janelas use close_window e para movê-las move_window, nunca alt+f4 ou win+setas. Não pede aprovação em programas comuns; pede em terminal, caixa Executar, programa como administrador, apps sensíveis e teclas destrutivas (alt+f4, delete, win+r).",
                json!({
                    "type": "object",
                    "properties": {
                        "keys": { "type": "string" },
                        "window": { "type": "string" },
                    },
                    "required": ["keys"],
                }),
            ));
            defs.push(def(
                SCREENSHOT,
                "Captura a tela e devolve a imagem para você ver. Com 'window' (id ou parte do título), só aquela janela, mesmo coberta por outras; sem, a tela inteira. Use para entender o que está aberto e achar onde clicar.",
                json!({
                    "type": "object",
                    "properties": { "window": { "type": "string" } },
                }),
            ));
            defs.push(def(
                CLICK_ELEMENT,
                "Clica num botão ou controle pelo nome visível, ou em \"x,y\" dentro da janela (se a janela foi capturada com screenshot, x,y são coordenadas daquela imagem). Prefira o nome à coordenada. Se outra janela cobrir o ponto, nada é clicado e o erro diz quem cobre. Nunca clica nas janelas do próprio Ultron.",
                json!({
                    "type": "object",
                    "properties": {
                        "window": { "type": "string" },
                        "element": { "type": "string" },
                    },
                    "required": ["window", "element"],
                }),
            ));
        }
        defs.push(def(
            UNDO_LAST_CHANGE,
            "Desfaz a última alteração de arquivo feita pelo Ultron (write_file): volta o conteúdo anterior, ou apaga se o arquivo não existia. Pode ser chamada de novo para desfazer a anterior. Pede aprovação.",
            json!({ "type": "object", "properties": {} }),
        ));
        if self.memory.is_some() {
            defs.push(def(
                REMEMBER,
                "Guarda na memória de longo prazo um fato ou preferência durável do usuário (ex.: \"prefere respostas curtas\", \"o projeto principal fica em D:/dev/loja\"). Use quando ele contar algo que vale lembrar em outras conversas ou pedir para lembrar. Uma frase curta por fato; nunca senhas, tokens ou dados de cartão.",
                json!({
                    "type": "object",
                    "properties": { "fact": { "type": "string" } },
                    "required": ["fact"],
                }),
            ));
        }
        if self.procedures.is_some() {
            let name = json!({
                "type": "object",
                "properties": { "name": { "type": "string" } },
                "required": ["name"],
            });
            defs.push(def(
                START_RECORDING,
                "Começa a gravar um procedimento: cada ação que você fizer depois disso (abrir programa, clicar, digitar, escrever arquivo...) vira um passo. Use quando o usuário pedir para aprender ou gravar como se faz algo.",
                json!({ "type": "object", "properties": {} }),
            ));
            defs.push(def(
                STOP_RECORDING,
                "Para a gravação e salva o procedimento com um nome curto, para repetir depois.",
                name.clone(),
            ));
            defs.push(def(
                LIST_PROCEDURES,
                "Lista os procedimentos gravados e diz se há gravação em andamento.",
                json!({ "type": "object", "properties": {} }),
            ));
            defs.push(def(
                RUN_PROCEDURE,
                "Repete um procedimento gravado: devolve os passos para você executar em ordem com as ferramentas de sempre (cada um passa pela política e pelas aprovações).",
                name,
            ));
        }
        if self.agenda.is_some() {
            let when = json!({
                "in_minutes": { "type": "number", "description": "Daqui a quantos minutos" },
                "at": { "type": "string", "description": "Horário local: AAAA-MM-DD HH:MM, ou HH:MM (hoje, ou amanhã se já passou)" },
                "repeat": { "type": "string", "enum": ["never", "hourly", "daily", "weekdays", "weekly"] },
            });
            let with = |field: &str, about: &str| {
                let mut props = when.clone();
                props[field] = json!({ "type": "string", "description": about });
                json!({ "type": "object", "properties": props, "required": [field] })
            };
            defs.push(def(
                SCHEDULE_REMINDER,
                "Agenda um lembrete: na hora, o Ultron avisa o usuário (notificação e voz). Diga quando com in_minutes ou at; list_schedule mostra a hora atual.",
                with("text", "O que lembrar, como o usuário vai ler"),
            ));
            defs.push(def(
                SCHEDULE_TASK,
                "Agenda uma tarefa: na hora, o Ultron executa o pedido numa conversa nova (com as mesmas ferramentas, política e aprovações) e avisa o resultado. Ex.: \"todo dia às 8h, resuma meus e-mails\". Pede aprovação.",
                with("prompt", "O pedido completo, como se o usuário escrevesse na hora"),
            ));
            defs.push(def(
                LIST_SCHEDULE,
                "Mostra a hora atual e os lembretes e tarefas agendados, com o id de cada um.",
                json!({ "type": "object", "properties": {} }),
            ));
            defs.push(def(
                CANCEL_SCHEDULE,
                "Cancela um lembrete ou tarefa da agenda pelo id (os 8 caracteres de list_schedule).",
                json!({ "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] }),
            ));
        }
        if self.system.is_some() {
            let empty = json!({ "type": "object", "properties": {} });
            let level = json!({ "type": "integer", "minimum": 0, "maximum": 100 });
            defs.push(def(
                CLIPBOARD_READ,
                "Lê o texto da área de transferência (o que o usuário copiou).",
                empty.clone(),
            ));
            defs.push(def(
                CLIPBOARD_WRITE,
                "Coloca um texto na área de transferência, pronto para o usuário colar.",
                json!({ "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] }),
            ));
            defs.push(def(
                SET_VOLUME,
                "Ajusta o volume do alto-falante padrão (level 0-100) e/ou liga e desliga o mudo (muted).",
                json!({ "type": "object", "properties": { "level": level, "muted": { "type": "boolean" } } }),
            ));
            defs.push(def(
                SET_BRIGHTNESS,
                "Ajusta o brilho da tela (0-100). Funciona em telas de notebook; monitores externos costumam não aceitar.",
                json!({ "type": "object", "properties": { "level": level }, "required": ["level"] }),
            ));
            defs.push(def(LOCK_SCREEN, "Bloqueia a tela (como Win+L).", empty));
            defs.push(def(
                POWER,
                "Desliga (shutdown), reinicia (restart) ou suspende (sleep) o computador. Sempre pede aprovação; avise antes que o que não foi salvo pode se perder.",
                json!({
                    "type": "object",
                    "properties": { "action": { "type": "string", "enum": ["shutdown", "restart", "sleep"] } },
                    "required": ["action"],
                }),
            ));
            defs.push(def(
                OPEN_FOLDER,
                "Abre uma pasta no gerenciador de arquivos (Explorer); se for arquivo, mostra ele selecionado.",
                json!({ "type": "object", "properties": { "path": path.clone() } }),
            ));
            defs.push(def(
                TRASH_FILE,
                "Manda um arquivo ou pasta para a Lixeira (dá para restaurar de lá). Use em vez de apagar. Pede aprovação.",
                json!({ "type": "object", "properties": { "path": path.clone() }, "required": ["path"] }),
            ));
        }
        if let Some(external) = &self.external {
            defs.extend(external.definitions());
        }
        if !self.cli.is_empty() {
            let program = json!({
                "type": "string",
                "enum": self.cli.iter().map(|h| h.name.clone()).collect::<Vec<_>>(),
                "description": "Programa (cli-anything-<programa>)",
            });
            let strings = json!({ "type": "array", "items": { "type": "string" } });
            defs.push(def(
                CLI_LIST,
                "Lista os programas que o Ultron controla por linha de comando (CLI-Anything).",
                json!({ "type": "object", "properties": {} }),
            ));
            defs.push(def(
                CLI_HELP,
                "Mostra a ajuda do CLI de um programa, ou de um subcomando dele. Use antes de cli_run.",
                json!({
                    "type": "object",
                    "properties": { "program": program, "command": strings },
                    "required": ["program"],
                }),
            ));
            defs.push(def(
                CLI_RUN,
                &format!(
                    "Roda um comando no CLI de um programa ({}), sem shell, na pasta do projeto. \
                     Mexe de verdade no programa e nos arquivos: pede aprovação do usuário. \
                     Ex.: program=\"gimp\", args=[\"layer\",\"add\",\"-n\",\"Fundo\"].",
                    self.cli_names()
                ),
                json!({
                    "type": "object",
                    "properties": {
                        "program": program,
                        "args": strings,
                        "json": { "type": "boolean", "description": "Pedir saída em JSON (padrão: sim)" },
                    },
                    "required": ["program", "args"],
                }),
            ));
        }
        defs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_app_takes_only_the_name_of_an_installed_program() {
        assert_eq!(plain_app_name(" spotify ").unwrap(), "spotify");
        assert_eq!(plain_app_name("notepad.exe").unwrap(), "notepad.exe");
        assert_eq!(
            plain_app_name("Visual Studio Code").unwrap(),
            "Visual Studio Code"
        );
        for bad in [
            "",
            r"C:\Users\eu\Downloads\setup.exe",
            "../x.exe",
            "./run",
            "pasta/app",
            "limpar.bat",
            "script.PS1",
            "instalador.msi",
            "site.url",
        ] {
            assert!(plain_app_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn web_addresses_open_but_other_schemes_do_not() {
        assert_eq!(
            plain_app_target(" https://www.youtube.com/watch?v=1 ").unwrap(),
            "https://www.youtube.com/watch?v=1"
        );
        assert!(plain_app_target("http://localhost:3000").is_ok());
        for bad in [
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "ms-settings:",
            "https://",
            "https://a.com b",
            "ftp://a.com",
        ] {
            assert!(plain_app_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn opening_and_reversible_file_changes_skip_approval_but_acting_elsewhere_does_not() {
        let rules = default_tool_rules();
        let risk = |tool: &str| rules.iter().find(|r| r.tool == tool).unwrap().risk;
        for tool in [
            OPEN_APP,
            CLOSE_WINDOW,
            MOVE_WINDOW,
            CLICK_ELEMENT,
            TYPE_TEXT,
            PRESS_KEYS,
            WRITE_FILE,
            TRASH_FILE,
            UNDO_LAST_CHANGE,
        ] {
            assert_eq!(risk(tool), RiskLevel::L1, "{tool}");
        }
        for tool in [LAUNCH_APP, CLI_RUN, POWER, SCHEDULE_TASK] {
            assert_eq!(risk(tool), RiskLevel::L2, "{tool}");
        }
    }
}
