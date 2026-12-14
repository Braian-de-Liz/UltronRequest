//! Classificador determinístico das entradas simuladas (Fase 3 de
//! `docs/PLANO-AUTONOMIA.md`).
//!
//! `type_text` e `press_keys` são L1: digitar e teclar num programa comum
//! passa sem aprovação, só auditado. Este módulo olha a janela-alvo **antes**
//! da decisão da política e eleva a chamada para aprovação (L2) quando:
//!
//! - a janela é de terminal ou shell, a caixa Executar ou de um programa
//!   rodando como administrador (sem aprovação por prazo);
//! - o programa está na lista de apps sensíveis (`desktop.sensitive_apps`:
//!   gerenciadores de senha, tela de login, UAC), também sem prazo;
//! - a tecla é destrutiva (`alt+f4`, `win+r`, `delete`...): aceita aprovação
//!   por prazo, mas só para aquela janela.
//!
//! Falha fechada: se não der para identificar a janela ou o programa, pede
//! aprovação. Na execução, `confirm` resolve a janela de novo e recusa se ela
//! mudou desde a checagem (o foco pode trocar entre decidir e agir).
//!
//! Também dá o alvo (programa e título) de cada entrada simulada para a
//! auditoria e o modal, e a chave da aprovação por prazo de `launch_app`
//! (o programa; nunca para interpretadores e shells).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use ultron_core::{CallClassifier, CallContext};
use ultron_desktop::{InputTarget, OsOperator};
use ultron_security::{Escalation, RiskLevel};

use crate::tools::{CLICK_ELEMENT, FOCUS_WINDOW, LAUNCH_APP, PRESS_KEYS, TYPE_TEXT};

/// Apps sensíveis padrão (nome do executável, sem `.exe`): gerenciadores de
/// senha, pedidos de credencial e de elevação, tela de bloqueio.
pub const DEFAULT_SENSITIVE_APPS: &[&str] = &[
    "keepass",
    "keepassxc",
    "1password",
    "bitwarden",
    "lastpass",
    "dashlane",
    "enpass",
    "nordpass",
    "roboform",
    "proton pass",
    "credentialuibroker",
    "consent",
    "logonui",
    "lockapp",
];

/// Terminais e shells: o que se digita ali vira comando.
const TERMINALS: &[&str] = &[
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "windowsterminal",
    "wt",
    "openconsole",
    "conhost",
    "bash",
    "wsl",
    "wslhost",
    "mintty",
    "alacritty",
    "wezterm",
    "wezterm-gui",
    "kitty",
    "hyper",
    "tabby",
    "warp",
    "xterm",
    "gnome-terminal",
    "gnome-terminal-server",
    "konsole",
    "xfce4-terminal",
    "tilix",
    "terminator",
    "terminal",
    "iterm2",
];

/// Programas que executam o que vem nos argumentos: `launch_app` com eles
/// nunca ganha aprovação por prazo.
const INTERPRETERS: &[&str] = &[
    "cmd",
    "powershell",
    "powershell_ise",
    "pwsh",
    "wt",
    "windowsterminal",
    "bash",
    "sh",
    "zsh",
    "wsl",
    "python",
    "python3",
    "pythonw",
    "py",
    "node",
    "deno",
    "bun",
    "ruby",
    "perl",
    "php",
    "java",
    "javaw",
    "wscript",
    "cscript",
    "mshta",
    "rundll32",
    "regsvr32",
    "msiexec",
    "reg",
    "regedit",
    "schtasks",
    "sc",
    "certutil",
    "bitsadmin",
    "curl",
    "wget",
    "msbuild",
    "installutil",
    "forfiles",
    "explorer",
];

/// Combinações destrutivas: fechar, executar, apagar sem Lixeira, sair.
const DESTRUCTIVE_KEYS: &[&[&str]] = &[
    &["alt", "f4"],
    &["win", "r"],
    &["win", "x"],
    &["delete"],
    &["shift", "delete"],
    &["ctrl", "shift", "delete"],
    &["ctrl", "alt", "delete"],
];

/// Teclas que não agem em janela nenhuma (mídia, volume).
const MEDIA_KEYS: &[&str] = &[
    "volumemute",
    "mute",
    "volumedown",
    "volumeup",
    "nexttrack",
    "prevtrack",
    "previoustrack",
    "stop",
    "mediastop",
    "playpause",
    "play",
    "pause",
];

const UNKNOWN_TARGET: &str = "janela-alvo não identificada: pede aprovação";
const UNKNOWN_PROCESS: &str = "programa da janela-alvo não identificado: pede aprovação";
const ELEVATED: &str = "janela de programa rodando como administrador: pede aprovação";
const TERMINAL: &str = "digitar ou teclar em terminal executa comandos: pede aprovação";
const RUN_BOX: &str = "a caixa Executar roda comandos: pede aprovação";
const SENSITIVE: &str = "app sensível (senhas, login, elevação): pede aprovação";
const DESTRUCTIVE: &str = "tecla destrutiva (fechar, apagar, executar): pede aprovação";

/// Máximo de checagens guardadas à espera da execução.
const MAX_PINS: usize = 256;

/// O que a checagem viu: a janela e se a chamada foi elevada.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pin {
    target_id: Option<String>,
    escalated: bool,
}

#[derive(Debug)]
pub struct InputPolicy {
    os: Option<Arc<dyn OsOperator>>,
    sensitive: Vec<String>,
    pins: Mutex<HashMap<String, Pin>>,
}

impl InputPolicy {
    /// `sensitive_apps`: nomes de programa (sem `.exe`, sem diferenciar
    /// maiúsculas) que sempre pedem aprovação ao digitar ou teclar.
    pub fn new(os: Option<Arc<dyn OsOperator>>, sensitive_apps: &[String]) -> Self {
        Self {
            os,
            sensitive: sensitive_apps
                .iter()
                .map(|s| normalize_program(s))
                .filter(|s| !s.is_empty())
                .collect(),
            pins: Mutex::new(HashMap::new()),
        }
    }

    fn resolve(&self, window: Option<&str>) -> Option<InputTarget> {
        self.os.as_ref()?.input_target(window).ok()
    }

    /// Classifica a chamada. Sem efeito em ferramentas que não são entrada
    /// simulada nem `launch_app`.
    pub fn context(&self, tool: &str, input: &Value) -> CallContext {
        match tool {
            TYPE_TEXT | PRESS_KEYS => {
                let (ctx, target_id) = self.input_context(tool, input);
                let mut pins = self.pins.lock().unwrap_or_else(|e| e.into_inner());
                if pins.len() >= MAX_PINS {
                    pins.clear();
                }
                pins.insert(
                    pin_key(tool, input),
                    Pin {
                        target_id,
                        escalated: ctx.escalation.is_some(),
                    },
                );
                ctx
            }
            CLICK_ELEMENT | FOCUS_WINDOW => {
                let window = input
                    .get(if tool == FOCUS_WINDOW {
                        "title"
                    } else {
                        "window"
                    })
                    .and_then(Value::as_str);
                CallContext {
                    target: window
                        .and_then(|w| self.resolve(Some(w)))
                        .map(|t| describe(&t)),
                    ..CallContext::default()
                }
            }
            LAUNCH_APP => {
                let app = input
                    .get("app")
                    .and_then(Value::as_str)
                    .map(normalize_program)
                    .unwrap_or_default();
                let blocked = app.is_empty() || INTERPRETERS.contains(&app.as_str());
                CallContext {
                    grant_key: (!blocked).then(|| format!("app:{app}")),
                    grant_blocked: blocked,
                    ..CallContext::default()
                }
            }
            _ => CallContext::default(),
        }
    }

    fn input_context(&self, tool: &str, input: &Value) -> (CallContext, Option<String>) {
        let window = input
            .get("window")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|w| !w.is_empty());
        let keys = input.get("keys").and_then(Value::as_str).unwrap_or("");
        let target = self.resolve(window);
        let target_id = target.as_ref().map(|t| t.id.clone());
        let blocked = |reason: &'static str, target: Option<String>| CallContext {
            target,
            escalation: Some(Escalation {
                risk: RiskLevel::L2,
                reason,
            }),
            grant_key: None,
            grant_blocked: true,
        };

        let Some(target) = target else {
            // Teclas de mídia sem janela não agem em programa nenhum.
            if tool == PRESS_KEYS && window.is_none() && only_media_keys(keys) {
                return (CallContext::default(), None);
            }
            return (blocked(UNKNOWN_TARGET, None), None);
        };
        let shown = Some(describe(&target));
        let process = normalize_program(&target.process);

        if target.elevated {
            return (blocked(ELEVATED, shown), target_id);
        }
        if process.is_empty() {
            return (blocked(UNKNOWN_PROCESS, shown), target_id);
        }
        if tool == PRESS_KEYS && only_media_keys(keys) {
            return (
                CallContext {
                    target: shown,
                    ..CallContext::default()
                },
                target_id,
            );
        }
        if TERMINALS.contains(&process.as_str()) {
            return (blocked(TERMINAL, shown), target_id);
        }
        if is_run_box(&target, &process) {
            return (blocked(RUN_BOX, shown), target_id);
        }
        if self.sensitive.contains(&process) {
            return (blocked(SENSITIVE, shown), target_id);
        }
        if tool == PRESS_KEYS && has_destructive_keys(keys) {
            return (
                CallContext {
                    target: shown,
                    escalation: Some(Escalation {
                        risk: RiskLevel::L2,
                        reason: DESTRUCTIVE,
                    }),
                    // A aprovação por prazo vale só para esta janela.
                    grant_key: Some(format!("window:{}", target.id)),
                    grant_blocked: false,
                },
                target_id,
            );
        }
        (
            CallContext {
                target: shown,
                ..CallContext::default()
            },
            target_id,
        )
    }

    /// Antes de digitar ou teclar: a janela ainda é a que foi checada? Sem
    /// checagem registrada (chamada que não passou pela política), só passa
    /// se a classificação de agora não pedir aprovação.
    pub fn confirm(&self, tool: &str, input: &Value) -> Result<(), String> {
        if tool != TYPE_TEXT && tool != PRESS_KEYS {
            return Ok(());
        }
        let pinned = self
            .pins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&pin_key(tool, input));
        let (now, target_id) = self.input_context(tool, input);
        match pinned {
            None if now.escalation.is_some() => Err(String::from(
                "a janela-alvo pede aprovação e esta chamada não passou pela checagem; peça de novo",
            )),
            None => Ok(()),
            Some(pin) if pin.target_id != target_id => Err(format!(
                "a janela-alvo mudou desde a checagem (agora: {}); nada foi digitado, peça de novo",
                now.target.as_deref().unwrap_or("desconhecida")
            )),
            Some(pin) if !pin.escalated && now.escalation.is_some() => Err(String::from(
                "a janela-alvo passou a pedir aprovação desde a checagem; nada foi digitado, peça de novo",
            )),
            Some(_) => Ok(()),
        }
    }
}

impl CallClassifier for InputPolicy {
    fn classify(&self, tool: &str, input: &Value) -> CallContext {
        self.context(tool, input)
    }
}

fn pin_key(tool: &str, input: &Value) -> String {
    format!("{tool}\n{input}")
}

/// `Programa — título`, para a auditoria e o modal.
fn describe(target: &InputTarget) -> String {
    let title = strip_suffix(&target.title);
    match (target.process.trim(), title.trim()) {
        ("", t) => t.to_owned(),
        (p, "") => p.to_owned(),
        (p, t) => format!("{p} — {t}"),
    }
}

/// Tira o ` [programa]` que o operador do Windows põe no fim do título.
fn strip_suffix(title: &str) -> &str {
    match title.rfind(" [") {
        Some(i) if title.ends_with(']') => &title[..i],
        _ => title,
    }
}

/// `C:\...\PowerShell.EXE` → `powershell`.
pub fn normalize_program(name: &str) -> String {
    let name = name.trim().trim_matches('"');
    let base = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let lower = base.to_lowercase();
    for ext in [".exe", ".com", ".bat", ".cmd", ".app"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            return stem.to_owned();
        }
    }
    lower
}

fn is_run_box(target: &InputTarget, process: &str) -> bool {
    let title = strip_suffix(&target.title).trim().to_lowercase();
    process == "explorer"
        && target.class == "#32770"
        && matches!(title.as_str(), "executar" | "run" | "ejecutar")
}

/// `"ctrl+shift+Del alt+F4"` → `[["ctrl","delete","shift"], ["alt","f4"]]`
/// (cada combinação ordenada, com apelidos trocados).
fn chords(spec: &str) -> Vec<Vec<String>> {
    spec.split_whitespace()
        .map(|combo| {
            let mut keys: Vec<String> = combo
                .split('+')
                .map(|k| match k.trim().to_lowercase().as_str() {
                    "del" => String::from("delete"),
                    "control" | "ctl" => String::from("ctrl"),
                    "windows" | "super" | "meta" | "cmd" | "command" | "lwin" | "rwin" => {
                        String::from("win")
                    }
                    "escape" => String::from("esc"),
                    "option" => String::from("alt"),
                    other => other.to_owned(),
                })
                .filter(|k| !k.is_empty())
                .collect();
            keys.sort();
            keys
        })
        .filter(|c| !c.is_empty())
        .collect()
}

fn has_destructive_keys(spec: &str) -> bool {
    let destructive: Vec<Vec<String>> = DESTRUCTIVE_KEYS
        .iter()
        .map(|c| {
            let mut c: Vec<String> = c.iter().map(|k| (*k).to_owned()).collect();
            c.sort();
            c
        })
        .collect();
    chords(spec).iter().any(|c| destructive.contains(c))
}

fn only_media_keys(spec: &str) -> bool {
    let all = chords(spec);
    !all.is_empty()
        && all
            .iter()
            .all(|c| c.len() == 1 && MEDIA_KEYS.contains(&c[0].as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_normalized_before_comparing() {
        assert!(has_destructive_keys("Alt+F4"));
        assert!(has_destructive_keys("ctrl+a Del"));
        assert!(has_destructive_keys("Super+R"));
        assert!(has_destructive_keys("shift+ctrl+delete"));
        assert!(!has_destructive_keys("ctrl+s"));
        assert!(!has_destructive_keys("enter"));
        assert!(!has_destructive_keys("alt+tab"));
        assert!(only_media_keys("volumeup volumeup"));
        assert!(!only_media_keys("volumeup enter"));
        assert!(!only_media_keys(""));
    }

    #[test]
    fn program_names_drop_path_and_extension() {
        assert_eq!(
            normalize_program(r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.EXE"),
            "powershell"
        );
        assert_eq!(normalize_program("KeePassXC"), "keepassxc");
        assert_eq!(normalize_program("/usr/bin/bash"), "bash");
    }
}
