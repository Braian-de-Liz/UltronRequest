//! Abstração do sistema operacional (`OsOperator`) e catálogo de tools de
//! sistema com níveis de risco L0–L3 e validação de parâmetros (TDD.md, Fase 7 — NFR-007).

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ultron_security::{RiskLevel, ToolRule};

use crate::error::DesktopError;
use crate::screen::{PixelLayout, Screenshot, encode};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: String,
    pub title: String,
    pub elements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
}

/// Janela onde uma entrada simulada (digitar, teclar, clicar) cairia, com o
/// dono dela. Base do classificador que decide se a entrada pede aprovação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputTarget {
    pub id: String,
    pub title: String,
    /// Executável sem extensão; vazio se não deu para saber.
    pub process: String,
    /// Classe da janela (Windows); vazio fora dele.
    pub class: String,
    /// Programa rodando como administrador, ou impossível de saber.
    pub elevated: bool,
}

/// Porta portátil de operação do sistema operacional (NFR-007).
pub trait OsOperator: Send + Sync + std::fmt::Debug {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, DesktopError>;
    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError>;
    fn click_element(&self, window_id: &str, element_name: &str) -> Result<(), DesktopError>;

    /// Foca a janela e a maximiza, minimiza, restaura ou move e
    /// redimensiona (pixels de tela). O alvo é sempre a janela indicada,
    /// nunca a que estiver em foco por acaso.
    fn move_window(
        &self,
        title_or_id: &str,
        placement: ultron_win::Placement,
    ) -> Result<WindowInfo, DesktopError> {
        let _ = (title_or_id, placement);
        Err(DesktopError::Unsupported(String::from(
            "mover janelas neste operador",
        )))
    }

    /// Pede a uma janela que feche, como o X da barra de título (o programa
    /// pode perguntar se salva). Não depende da janela estar em foco.
    fn close_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let _ = title_or_id;
        Err(DesktopError::Unsupported(String::from(
            "fechar janelas neste operador",
        )))
    }

    fn type_text(&self, window_id: &str, text: &str) -> Result<(), DesktopError>;

    /// Janela que receberia uma entrada simulada: a indicada (mesma busca
    /// de `type_text`) ou, com `None`, a que está em primeiro plano. Erro
    /// quando não dá para saber (quem chama deve falhar fechado).
    fn input_target(&self, window: Option<&str>) -> Result<InputTarget, DesktopError> {
        let _ = window;
        Err(DesktopError::Unsupported(String::from(
            "identificar a janela-alvo neste operador",
        )))
    }

    fn list_processes(&self) -> Result<Vec<ProcessInfo>, DesktopError>;
    fn launch_app(&self, app: &str, args: &[String]) -> Result<u32, DesktopError>;

    /// Pressiona atalhos de teclado (`"ctrl+s"`, `"alt+tab"`, `"enter"`,
    /// vários separados por espaço), na janela indicada ou na que estiver
    /// em foco.
    fn press_keys(&self, window_id: Option<&str>, keys: &str) -> Result<(), DesktopError> {
        let _ = (window_id, keys);
        Err(DesktopError::Unsupported(String::from(
            "atalhos de teclado neste operador",
        )))
    }

    /// Captura a tela inteira.
    fn capture_screen(&self) -> Result<Screenshot, DesktopError> {
        Err(DesktopError::Unsupported(String::from(
            "captura de tela neste operador",
        )))
    }

    /// Captura a área interna de uma janela. As coordenadas da imagem, vezes
    /// `Screenshot::scale`, são as que `click_element` aceita em `"x,y"`.
    fn capture_window(&self, window_id: &str) -> Result<(WindowInfo, Screenshot), DesktopError> {
        let _ = window_id;
        Err(DesktopError::Unsupported(String::from(
            "captura de janela neste operador",
        )))
    }
}

/// Implementação fake determinística de `OsOperator` para testes offline.
#[derive(Debug, Default)]
pub struct FakeOsOperator {
    state: Mutex<FakeOsState>,
}

#[derive(Debug, Default)]
struct FakeOsState {
    windows: Vec<WindowInfo>,
    processes: Vec<ProcessInfo>,
    focused_window: Option<String>,
    typed_by_window: HashMap<String, Vec<String>>,
    clicked: Vec<(String, String)>,
    keys: Vec<(Option<String>, String)>,
    /// Dono de cada janela: (programa, elevado).
    owners: HashMap<String, (String, bool)>,
    next_pid: u32,
}

impl FakeOsOperator {
    pub fn new() -> Self {
        let mut state = FakeOsState {
            next_pid: 1000,
            ..FakeOsState::default()
        };
        state.processes.push(ProcessInfo {
            pid: std::process::id(),
            name: "ultron-test".to_owned(),
        });
        Self {
            state: Mutex::new(state),
        }
    }

    pub fn add_window(&self, id: impl Into<String>, title: impl Into<String>, elements: &[&str]) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .windows
            .push(WindowInfo {
                id: id.into(),
                title: title.into(),
                elements: elements.iter().map(|s| (*s).to_owned()).collect(),
            });
    }

    /// Diz de qual programa é a janela (e se roda como administrador). Sem
    /// isso, a janela não tem programa conhecido.
    pub fn set_window_owner(&self, id: &str, process: &str, elevated: bool) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .owners
            .insert(id.to_owned(), (process.to_owned(), elevated));
    }

    /// Põe a janela em primeiro plano (sem registrar uma ação).
    pub fn set_foreground(&self, id: &str) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .focused_window = Some(id.to_owned());
    }

    pub fn focused_window(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .focused_window
            .clone()
    }

    pub fn clicked(&self) -> Vec<(String, String)> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clicked
            .clone()
    }

    /// Atalhos pressionados: (janela, teclas).
    pub fn pressed(&self) -> Vec<(Option<String>, String)> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys
            .clone()
    }

    pub fn typed_in(&self, window_id: &str) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .typed_by_window
            .get(window_id)
            .cloned()
            .unwrap_or_default()
    }
}

impl OsOperator for FakeOsOperator {
    fn press_keys(&self, window_id: Option<&str>, keys: &str) -> Result<(), DesktopError> {
        crate::native_os::validate_keys(keys)?;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(id) = window_id
            && !state.windows.iter().any(|w| w.id == id)
        {
            return Err(DesktopError::TargetNotFound(id.to_owned()));
        }
        state
            .keys
            .push((window_id.map(str::to_owned), keys.to_owned()));
        Ok(())
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .windows
            .clone())
    }

    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let found = state
            .windows
            .iter()
            .find(|w| w.id == title_or_id || w.title == title_or_id)
            .cloned()
            .ok_or_else(|| DesktopError::TargetNotFound(title_or_id.to_owned()))?;
        state.focused_window = Some(found.id.clone());
        Ok(found)
    }

    fn close_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let at = state
            .windows
            .iter()
            .position(|w| w.id == title_or_id || w.title == title_or_id)
            .ok_or_else(|| DesktopError::TargetNotFound(title_or_id.to_owned()))?;
        Ok(state.windows.remove(at))
    }

    fn click_element(&self, window_id: &str, element_name: &str) -> Result<(), DesktopError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let win = state
            .windows
            .iter()
            .find(|w| w.id == window_id)
            .ok_or_else(|| DesktopError::TargetNotFound(window_id.to_owned()))?;
        let is_point = crate::native_os::parse_point(element_name).is_some();
        if !is_point && !win.elements.iter().any(|e| e == element_name) {
            return Err(DesktopError::TargetNotFound(format!(
                "{window_id}::{element_name}"
            )));
        }
        state
            .clicked
            .push((window_id.to_owned(), element_name.to_owned()));
        Ok(())
    }

    fn type_text(&self, window_id: &str, text: &str) -> Result<(), DesktopError> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.windows.iter().any(|w| w.id == window_id) {
            return Err(DesktopError::TargetNotFound(window_id.to_owned()));
        }
        state
            .typed_by_window
            .entry(window_id.to_owned())
            .or_default()
            .push(text.to_owned());
        Ok(())
    }

    fn input_target(&self, window: Option<&str>) -> Result<InputTarget, DesktopError> {
        let found = match window {
            Some(query) => crate::native_os::find_window(self.list_windows()?, query)?,
            None => {
                let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                let id = state.focused_window.clone().ok_or_else(|| {
                    DesktopError::TargetNotFound(String::from("nenhuma janela em foco"))
                })?;
                state
                    .windows
                    .iter()
                    .find(|w| w.id == id)
                    .cloned()
                    .ok_or(DesktopError::TargetNotFound(id))?
            }
        };
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (process, elevated) = state.owners.get(&found.id).cloned().unwrap_or_default();
        Ok(InputTarget {
            id: found.id,
            title: found.title,
            process,
            class: String::new(),
            elevated,
        })
    }

    fn list_processes(&self) -> Result<Vec<ProcessInfo>, DesktopError> {
        Ok(self
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .processes
            .clone())
    }

    fn launch_app(&self, app: &str, _args: &[String]) -> Result<u32, DesktopError> {
        if app.trim().is_empty() {
            return Err(DesktopError::InvalidParams {
                tool: "app.launch".to_owned(),
                reason: "nome do aplicativo vazio".to_owned(),
            });
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.next_pid += 1;
        let pid = state.next_pid;
        state.processes.push(ProcessInfo {
            pid,
            name: app.to_owned(),
        });
        Ok(pid)
    }

    /// Tela cinza de 1920x1080.
    fn capture_screen(&self) -> Result<Screenshot, DesktopError> {
        encode(1920, 1080, &vec![90; 1920 * 1080 * 3], PixelLayout::Rgb)
    }

    /// Janela cinza de 3000x1500 (reduzida pela metade ou mais).
    fn capture_window(&self, window_id: &str) -> Result<(WindowInfo, Screenshot), DesktopError> {
        // Mesma busca do operador real: id, título exato ou parte dele.
        let window = crate::native_os::find_window(self.list_windows()?, window_id)?;
        let shot = encode(3000, 1500, &vec![200; 3000 * 1500 * 3], PixelLayout::Rgb)?;
        Ok((window, shot))
    }
}

/// Implementação concreta do sistema operacional (Windows/portátil sem `unsafe`).
/// Mantém o registro da janela de teste do repositório e consulta o processo
/// atual do SO, permitindo rodar a mesma suíte de contrato que o `FakeOsOperator`.
#[derive(Debug, Default)]
pub struct SystemOsOperator {
    inner: FakeOsOperator,
}

impl SystemOsOperator {
    pub fn new() -> Self {
        Self {
            inner: FakeOsOperator::new(),
        }
    }

    /// Registra uma janela de teste do próprio repositório para validação de
    /// UI Automation / computer use sem depender de sessão gráfica externa.
    pub fn register_test_window(
        &self,
        id: impl Into<String>,
        title: impl Into<String>,
        elements: &[&str],
    ) {
        self.inner.add_window(id, title, elements);
    }
}

impl OsOperator for SystemOsOperator {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        self.inner.list_windows()
    }

    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        self.inner.focus_window(title_or_id)
    }

    fn click_element(&self, window_id: &str, element_name: &str) -> Result<(), DesktopError> {
        self.inner.click_element(window_id, element_name)
    }

    fn type_text(&self, window_id: &str, text: &str) -> Result<(), DesktopError> {
        self.inner.type_text(window_id, text)
    }

    fn list_processes(&self) -> Result<Vec<ProcessInfo>, DesktopError> {
        let mut procs = self.inner.list_processes()?;
        let self_pid = std::process::id();
        if !procs.iter().any(|p| p.pid == self_pid) {
            procs.push(ProcessInfo {
                pid: self_pid,
                name: std::env::current_exe()
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "ultron".to_owned()),
            });
        }
        Ok(procs)
    }

    fn launch_app(&self, app: &str, args: &[String]) -> Result<u32, DesktopError> {
        self.inner.launch_app(app, args)
    }
}

/// Catálogo canônico de tools de sistema (arquivos, processos, janelas, apps)
/// com seus níveis de risco L0–L3.
pub fn system_tool_rules() -> Vec<ToolRule> {
    vec![
        ToolRule {
            tool: "fs.read".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        },
        ToolRule {
            tool: "fs.write".to_owned(),
            risk: RiskLevel::L2,
            external_effect: false,
        },
        ToolRule {
            tool: "fs.delete".to_owned(),
            risk: RiskLevel::L2,
            external_effect: true,
        },
        ToolRule {
            tool: "proc.list".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        },
        ToolRule {
            tool: "proc.kill".to_owned(),
            risk: RiskLevel::L3,
            external_effect: true,
        },
        ToolRule {
            tool: "win.list".to_owned(),
            risk: RiskLevel::L0,
            external_effect: false,
        },
        ToolRule {
            tool: "win.focus".to_owned(),
            risk: RiskLevel::L1,
            external_effect: false,
        },
        ToolRule {
            tool: "app.launch".to_owned(),
            risk: RiskLevel::L2,
            external_effect: false,
        },
    ]
}

/// Valida os parâmetros obrigatórios de cada tool de sistema antes de executar.
pub fn validate_system_tool_call(tool: &str, input: &Value) -> Result<(), DesktopError> {
    let Some(obj) = input.as_object() else {
        return Err(DesktopError::InvalidParams {
            tool: tool.to_owned(),
            reason: "entrada deve ser um objeto JSON".to_owned(),
        });
    };

    let require_non_empty_str = |field: &str| -> Result<(), DesktopError> {
        match obj.get(field).and_then(Value::as_str) {
            Some(s) if !s.trim().is_empty() => Ok(()),
            _ => Err(DesktopError::InvalidParams {
                tool: tool.to_owned(),
                reason: format!("campo obrigatório '{field}' ausente ou vazio"),
            }),
        }
    };

    match tool {
        "fs.read" | "fs.delete" => require_non_empty_str("file_path"),
        "fs.write" => {
            require_non_empty_str("file_path")?;
            if obj.get("content").and_then(Value::as_str).is_none() {
                return Err(DesktopError::InvalidParams {
                    tool: tool.to_owned(),
                    reason: "campo obrigatório 'content' ausente".to_owned(),
                });
            }
            Ok(())
        }
        "proc.list" | "win.list" => Ok(()),
        "proc.kill" => match obj.get("pid").and_then(Value::as_u64) {
            Some(pid) if pid > 0 => Ok(()),
            _ => Err(DesktopError::InvalidParams {
                tool: tool.to_owned(),
                reason: "campo obrigatório 'pid' deve ser inteiro > 0".to_owned(),
            }),
        },
        "win.focus" => require_non_empty_str("target"),
        "app.launch" => require_non_empty_str("app"),
        _ => Err(DesktopError::InvalidParams {
            tool: tool.to_owned(),
            reason: "ferramenta de sistema desconhecida".to_owned(),
        }),
    }
}
