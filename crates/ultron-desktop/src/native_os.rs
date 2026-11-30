//! `OsOperator` real, sem `unsafe`: usa as ferramentas do próprio sistema.
//!
//! - Processos: `ps` (Unix) ou `tasklist` (Windows).
//! - Abrir programa: `std::process::Command`, sem shell e sem esperar o fim.
//! - Janelas: `wmctrl` no Linux; PowerShell no Windows (só listar).
//! - Digitar: `xdotool` (Linux/X11), `SendKeys` (Windows), System Events (macOS).
//! - Clicar num elemento pelo nome: árvore de acessibilidade — AT-SPI no
//!   Linux (helper em Python com `pyatspi`), UI Automation no Windows e
//!   System Events no macOS. `"x,y"` clica na coordenada dentro da janela.
//!
//! Texto e nomes nunca passam por um shell: vão como argumento ou variável
//! de ambiente, então não há injeção de comandos.

use std::process::{Command, Stdio};

use crate::error::DesktopError;
use crate::os::{OsOperator, ProcessInfo, WindowInfo};

const ATSPI_CLICK: &str = include_str!("helpers/atspi_click.py");

#[derive(Debug, Clone)]
pub struct NativeOsOperator {
    /// Intérprete com `pyatspi` (Linux). Padrão: `ULTRON_ATSPI_PYTHON` ou `python3`.
    python: String,
}

impl Default for NativeOsOperator {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeOsOperator {
    pub fn new() -> Self {
        Self {
            python: std::env::var("ULTRON_ATSPI_PYTHON")
                .ok()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or_else(|| String::from("python3")),
        }
    }

    pub fn with_python(python: impl Into<String>) -> Self {
        Self {
            python: python.into(),
        }
    }

    /// O sistema tem como digitar e clicar?
    pub fn can_drive_input() -> bool {
        if cfg!(target_os = "linux") {
            which("xdotool")
        } else {
            cfg!(target_os = "windows") || cfg!(target_os = "macos")
        }
    }

    fn window(&self, window_id: &str) -> Result<WindowInfo, DesktopError> {
        self.list_windows()?
            .into_iter()
            .find(|w| w.id == window_id || w.title.contains(window_id))
            .ok_or_else(|| DesktopError::TargetNotFound(window_id.to_owned()))
    }

    /// O sistema tem como listar janelas?
    pub fn can_list_windows() -> bool {
        if cfg!(target_os = "windows") {
            true
        } else if cfg!(target_os = "linux") {
            which("wmctrl")
        } else {
            false
        }
    }
}

fn which(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| {
            let candidate = dir.join(program);
            candidate.is_file() || (cfg!(windows) && dir.join(format!("{program}.exe")).is_file())
        })
    })
}

fn run(program: &str, args: &[&str]) -> Result<String, DesktopError> {
    run_env(program, args, &[])
}

fn run_env(program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<String, DesktopError> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    for (k, v) in env {
        command.env(k, v);
    }
    let output = command
        .output()
        .map_err(|e| DesktopError::Unsupported(format!("{program} indisponível: {e}")))?;
    if !output.status.success() {
        return Err(DesktopError::Unsupported(format!(
            "{program} falhou: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `ps -eo pid=,comm=` → (pid, nome).
pub fn parse_ps(output: &str) -> Vec<ProcessInfo> {
    output
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let (pid, name) = line.split_once(char::is_whitespace)?;
            Some(ProcessInfo {
                pid: pid.trim().parse().ok()?,
                name: name.trim().to_owned(),
            })
        })
        .collect()
}

/// `tasklist /fo csv /nh` → (pid, nome).
pub fn parse_tasklist(output: &str) -> Vec<ProcessInfo> {
    output
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split("\",\"").collect();
            let name = fields.first()?.trim_start_matches('"');
            let pid = fields.get(1)?.trim_matches('"').parse().ok()?;
            Some(ProcessInfo {
                pid,
                name: name.to_owned(),
            })
        })
        .collect()
}

/// `wmctrl -l` → janelas (`0x03a00007  0 host Título`).
pub fn parse_wmctrl(output: &str) -> Vec<WindowInfo> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let id = parts.next()?.to_owned();
            let _desktop = parts.next()?;
            let _host = parts.next()?;
            let title = parts.collect::<Vec<_>>().join(" ");
            Some(WindowInfo {
                id,
                title,
                elements: Vec::new(),
            })
        })
        .collect()
}

impl OsOperator for NativeOsOperator {
    fn list_windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        if cfg!(target_os = "windows") {
            let out = run(
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    "Get-Process | Where-Object { $_.MainWindowTitle } | ForEach-Object { \"$($_.Id)`t$($_.MainWindowTitle)\" }",
                ],
            )?;
            return Ok(out
                .lines()
                .filter_map(|l| {
                    let (id, title) = l.split_once('\t')?;
                    Some(WindowInfo {
                        id: id.trim().to_owned(),
                        title: title.trim().to_owned(),
                        elements: Vec::new(),
                    })
                })
                .collect());
        }
        if cfg!(target_os = "linux") {
            return Ok(parse_wmctrl(&run("wmctrl", &["-l"])?));
        }
        Err(DesktopError::Unsupported(String::from(
            "listar janelas neste sistema",
        )))
    }

    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let target = self
            .list_windows()?
            .into_iter()
            .find(|w| w.id == title_or_id || w.title.contains(title_or_id))
            .ok_or_else(|| DesktopError::TargetNotFound(title_or_id.to_owned()))?;
        if cfg!(target_os = "linux") {
            run("wmctrl", &["-i", "-a", &target.id])?;
            return Ok(target);
        }
        Err(DesktopError::Unsupported(String::from(
            "focar janelas neste sistema",
        )))
    }

    fn click_element(&self, window_id: &str, element_name: &str) -> Result<(), DesktopError> {
        let element = element_name.trim();
        if element.is_empty() {
            return Err(DesktopError::InvalidParams {
                tool: String::from("click_element"),
                reason: String::from("elemento vazio"),
            });
        }
        let window = self.window(window_id)?;
        if cfg!(target_os = "windows") {
            run_env(
                "powershell",
                &["-NoProfile", "-Command", WINDOWS_CLICK],
                &[("ULTRON_PID", &window.id), ("ULTRON_ELEMENT", element)],
            )?;
            return Ok(());
        }
        if cfg!(target_os = "macos") {
            run_env(
                "osascript",
                &["-e", MAC_CLICK],
                &[("ULTRON_PROCESS", &window.id), ("ULTRON_ELEMENT", element)],
            )?;
            return Ok(());
        }
        // Linux: coordenada direta ou elemento pela acessibilidade.
        if let Some((x, y)) = parse_point(element) {
            let (x, y) = (x.to_string(), y.to_string());
            run(
                "xdotool",
                &["mousemove", "--window", &window.id, &x, &y, "click", "1"],
            )?;
            return Ok(());
        }
        let output = Command::new(&self.python)
            .args(["-c", ATSPI_CLICK, &window.title, element])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| DesktopError::Unsupported(format!("{} indisponível: {e}", self.python)))?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        match output.status.code() {
            Some(0) => Ok(()),
            Some(3) => Err(DesktopError::TargetNotFound(format!(
                "{element} em {}: {stderr}",
                window.title
            ))),
            Some(4) => Err(DesktopError::Unsupported(format!(
                "acessibilidade (pyatspi) indisponível: {stderr}"
            ))),
            _ => Err(DesktopError::Unsupported(format!(
                "clique falhou: {stderr}"
            ))),
        }
    }

    fn type_text(&self, window_id: &str, text: &str) -> Result<(), DesktopError> {
        let window = self.window(window_id)?;
        if cfg!(target_os = "windows") {
            run_env(
                "powershell",
                &["-NoProfile", "-Command", WINDOWS_TYPE],
                &[("ULTRON_PID", &window.id), ("ULTRON_TEXT", text)],
            )?;
            return Ok(());
        }
        if cfg!(target_os = "macos") {
            run_env(
                "osascript",
                &["-e", MAC_TYPE],
                &[("ULTRON_PROCESS", &window.id), ("ULTRON_TEXT", text)],
            )?;
            return Ok(());
        }
        // Ativa a janela e digita pelo XTEST, como um teclado de verdade
        // (eventos sintéticos com `--window` são ignorados por GTK e outros).
        // `--` impede que o texto vire opção.
        if run("xdotool", &["windowactivate", "--sync", &window.id]).is_err() {
            run("xdotool", &["windowfocus", "--sync", &window.id])?;
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
        // Locale UTF-8: sem ele o xdotool recusa acentos ("olá").
        run_env(
            "xdotool",
            &["type", "--clearmodifiers", "--delay", "8", "--", text],
            &[("LC_ALL", "C.UTF-8")],
        )?;
        Ok(())
    }

    fn list_processes(&self) -> Result<Vec<ProcessInfo>, DesktopError> {
        if cfg!(target_os = "windows") {
            Ok(parse_tasklist(&run("tasklist", &["/fo", "csv", "/nh"])?))
        } else {
            Ok(parse_ps(&run("ps", &["-eo", "pid=,comm="])?))
        }
    }

    fn launch_app(&self, app: &str, args: &[String]) -> Result<u32, DesktopError> {
        if app.trim().is_empty() {
            return Err(DesktopError::InvalidParams {
                tool: String::from("launch_app"),
                reason: String::from("programa vazio"),
            });
        }
        // Sem shell: argumentos vão direto ao programa, sem interpretação.
        let child = Command::new(app)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| DesktopError::TargetNotFound(format!("{app}: {e}")))?;
        Ok(child.id())
    }
}

/// `"x,y"` → coordenada.
pub fn parse_point(text: &str) -> Option<(u32, u32)> {
    let (x, y) = text.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// UI Automation: acha o elemento pelo nome dentro da janela do processo e
/// aciona (Invoke, Toggle ou SelectionItem).
const WINDOWS_CLICK: &str = r#"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$pid_ = [int]$env:ULTRON_PID
$cond = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ProcessIdProperty, $pid_)
$win = $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
if (-not $win) { Write-Error 'janela não encontrada'; exit 3 }
$byName = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $env:ULTRON_ELEMENT)
$el = $win.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $byName)
if (-not $el) { Write-Error 'elemento não encontrado'; exit 3 }
$p = $null
if ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)) { $p.Invoke(); exit 0 }
if ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) { $p.Toggle(); exit 0 }
if ($el.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$p)) { $p.Select(); exit 0 }
Write-Error 'elemento não clicável'; exit 3
"#;

/// Foca a janela do processo e digita com SendKeys (caracteres especiais escapados).
const WINDOWS_TYPE: &str = r#"
$shell = New-Object -ComObject WScript.Shell
if (-not $shell.AppActivate([int]$env:ULTRON_PID)) { Write-Error 'não foi possível focar a janela'; exit 3 }
Start-Sleep -Milliseconds 150
$t = $env:ULTRON_TEXT -replace '([+^%~(){}\[\]])', '{$1}'
$shell.SendKeys($t)
"#;

const MAC_CLICK: &str = r#"
set procName to system attribute "ULTRON_PROCESS"
set elName to system attribute "ULTRON_ELEMENT"
tell application "System Events" to tell process procName
  set frontmost to true
  click (first UI element of entire contents of window 1 whose name is elName)
end tell
"#;

const MAC_TYPE: &str = r#"
set procName to system attribute "ULTRON_PROCESS"
set t to system attribute "ULTRON_TEXT"
tell application "System Events"
  tell process procName to set frontmost to true
  keystroke t
end tell
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ps_tasklist_and_wmctrl() {
        let ps = parse_ps("    1 systemd\n  420 cargo\nlixo\n");
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[1].pid, 420);
        assert_eq!(ps[1].name, "cargo");

        let tl = parse_tasklist("\"chrome.exe\",\"4242\",\"Console\",\"1\",\"100.000 K\"\n");
        assert_eq!(tl[0].pid, 4242);
        assert_eq!(tl[0].name, "chrome.exe");

        let w = parse_wmctrl("0x03a00007  0 host Ultron — Editor\n");
        assert_eq!(w[0].id, "0x03a00007");
        assert_eq!(w[0].title, "Ultron — Editor");
    }

    #[test]
    fn real_process_list_contains_this_process() {
        let procs = NativeOsOperator::new().list_processes().unwrap_or_default();
        if cfg!(unix) {
            assert!(procs.iter().any(|p| p.pid == std::process::id()));
        }
    }

    #[test]
    fn points_parse_and_empty_elements_are_rejected() {
        assert_eq!(parse_point("10, 20"), Some((10, 20)));
        assert_eq!(parse_point("Salvar"), None);
        let err = NativeOsOperator::new()
            .click_element("x", "  ")
            .unwrap_err();
        assert!(matches!(err, DesktopError::InvalidParams { .. }));
    }
}
