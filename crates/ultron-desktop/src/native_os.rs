//! `OsOperator` real, sem `unsafe`: usa as ferramentas do próprio sistema.
//!
//! - Processos: `ps` (Unix) ou `tasklist` (Windows).
//! - Abrir programa: `std::process::Command`, sem shell e sem esperar o fim.
//! - Janelas: `wmctrl` no Linux; PowerShell no Windows (só listar).
//! - Clicar e digitar exigem UI Automation/acessibilidade e ainda não existem:
//!   devolvem `Unsupported` em vez de fingir que funcionou.

use std::process::{Command, Stdio};

use crate::error::DesktopError;
use crate::os::{OsOperator, ProcessInfo, WindowInfo};

#[derive(Debug, Default, Clone, Copy)]
pub struct NativeOsOperator;

impl NativeOsOperator {
    pub fn new() -> Self {
        Self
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
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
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

    fn click_element(&self, _window_id: &str, _element_name: &str) -> Result<(), DesktopError> {
        Err(DesktopError::Unsupported(String::from(
            "clicar em elementos exige UI Automation, ainda não implementado",
        )))
    }

    fn type_text(&self, _window_id: &str, _text: &str) -> Result<(), DesktopError> {
        Err(DesktopError::Unsupported(String::from(
            "digitar em janelas exige UI Automation, ainda não implementado",
        )))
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
    fn clicking_is_honestly_unsupported() {
        let err = NativeOsOperator::new().click_element("x", "y").unwrap_err();
        assert!(matches!(err, DesktopError::Unsupported(_)));
    }
}
