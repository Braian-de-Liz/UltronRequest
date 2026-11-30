//! `OsOperator` real, sem `unsafe`: usa as ferramentas do próprio sistema.
//!
//! - Processos: `ps` (Unix) ou `tasklist` (Windows).
//! - Abrir programa: `std::process::Command`, sem shell e sem esperar o fim.
//!   No Windows, se o executável não está no PATH, tenta programas
//!   registrados, atalhos e os apps do menu Iniciar (inclusive da Store).
//! - Janelas: `wmctrl` no Linux; no Windows, um helper PowerShell + C#
//!   (`helpers/win_operator.*`) sobre a user32: lista todas as janelas
//!   (diálogos inclusive), foca, digita em Unicode e clica.
//! - Digitar: `xdotool` (Linux/X11), `SendInput` (Windows), System Events (macOS).
//! - Clicar num elemento pelo nome: árvore de acessibilidade — AT-SPI no
//!   Linux (helper em Python com `pyatspi`), UI Automation no Windows e
//!   System Events no macOS. `"x,y"` clica na coordenada dentro da janela
//!   (Linux e Windows).
//!
//! Texto e nomes nunca passam por um shell: vão como argumento ou variável
//! de ambiente, então não há injeção de comandos.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::DesktopError;
use crate::os::{OsOperator, ProcessInfo, WindowInfo};

const ATSPI_CLICK: &str = include_str!("helpers/atspi_click.py");
const WIN_SCRIPT: &str = include_str!("helpers/win_operator.ps1");
const WIN_TYPE: &str = include_str!("helpers/win_operator.cs");

/// Tempo máximo de um comando auxiliar (PowerShell, xdotool...). Um
/// programa travado não pode prender o agente para sempre.
const HELPER_TIMEOUT: Duration = Duration::from_secs(60);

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
        find_window(self.list_windows()?, window_id)
            .ok_or_else(|| DesktopError::TargetNotFound(format!("janela {window_id}")))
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
    command.args(args);
    for (k, v) in env {
        command.env(k, v);
    }
    let (code, stdout, stderr) = run_with_timeout(command, HELPER_TIMEOUT)
        .map_err(|e| DesktopError::Unsupported(format!("{program} indisponível: {e}")))?;
    match code {
        Some(0) => Ok(stdout),
        None => Err(DesktopError::Failed(format!(
            "{program} não respondeu em {}s e foi encerrado",
            HELPER_TIMEOUT.as_secs()
        ))),
        Some(_) => Err(DesktopError::Unsupported(format!(
            "{program} falhou: {}",
            stderr.trim()
        ))),
    }
}

/// Roda o comando sem entrada, lê as saídas e mata o processo se passar do
/// prazo. Devolve (código de saída — `None` se estourou o prazo —, stdout, stderr).
fn run_with_timeout(
    mut command: Command,
    timeout: Duration,
) -> std::io::Result<(Option<i32>, String, String)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        // Sem piscar uma janela de console a cada chamada.
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn()?;
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + timeout;
    let code = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status.code().unwrap_or(-1));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    Ok((code, stdout, stderr))
}

/// Roda uma operação do helper do Windows (`helpers/win_operator.ps1`).
/// Script e parâmetros vão por `-EncodedCommand` e variáveis de ambiente:
/// nada é interpretado como linha de comando.
fn windows_op(op: &str, env: &[(&str, &str)]) -> Result<String, DesktopError> {
    let encoded = powershell_encoded(WIN_SCRIPT);
    let mut command = Command::new("powershell");
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .env("ULTRON_OP", op)
        .env("ULTRON_CS", WIN_TYPE);
    for (k, v) in env {
        command.env(k, v);
    }
    let (code, stdout, stderr) = run_with_timeout(command, HELPER_TIMEOUT)
        .map_err(|e| DesktopError::Unsupported(format!("PowerShell indisponível: {e}")))?;
    let message = || {
        let text = stderr.trim();
        if text.is_empty() {
            format!("operação '{op}' falhou")
        } else {
            text.to_owned()
        }
    };
    match code {
        Some(0) => Ok(stdout),
        Some(3) => Err(DesktopError::TargetNotFound(message())),
        Some(_) => Err(DesktopError::Failed(message())),
        None => Err(DesktopError::Failed(format!(
            "a operação '{op}' não terminou em {}s (o programa travou?)",
            HELPER_TIMEOUT.as_secs()
        ))),
    }
}

/// `-EncodedCommand`: base64 do script em UTF-16LE.
pub fn powershell_encoded(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64(&bytes)
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Junta argumentos numa linha de comando do Windows, com as aspas e barras
/// das regras do `CommandLineToArgvW` (cada item chega inteiro ao programa).
pub fn windows_command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '"']) {
                return arg.clone();
            }
            let mut quoted = String::from('"');
            let mut backslashes = 0usize;
            for c in arg.chars() {
                match c {
                    '\\' => backslashes += 1,
                    '"' => {
                        quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                        quoted.push('"');
                        backslashes = 0;
                    }
                    _ => {
                        quoted.push_str(&"\\".repeat(backslashes));
                        quoted.push(c);
                        backslashes = 0;
                    }
                }
            }
            quoted.push_str(&"\\".repeat(backslashes * 2));
            quoted.push('"');
            quoted
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Escolhe a janela: id exato, depois título igual, depois título que
/// contém o texto (sem diferenciar maiúsculas).
pub fn find_window(windows: Vec<WindowInfo>, query: &str) -> Option<WindowInfo> {
    let query = query.trim();
    let lower = query.to_lowercase();
    let mut by_title = None;
    let mut partial = None;
    for w in windows {
        if w.id.eq_ignore_ascii_case(query) {
            return Some(w);
        }
        let title = w.title.to_lowercase();
        if by_title.is_none() && title == lower {
            by_title = Some(w);
        } else if partial.is_none() && !lower.is_empty() && title.contains(&lower) {
            partial = Some(w);
        }
    }
    by_title.or(partial)
}

/// Saída do helper do Windows (`0xHWND\tpid\tprocesso\ttítulo`) → janelas.
/// O nome do processo entra no título (`Sem título - Bloco de Notas
/// [notepad]`), então dá para achar a janela também pelo programa.
pub fn parse_windows_list(output: &str) -> Vec<WindowInfo> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let id = parts.next()?.trim();
            let _pid = parts.next()?;
            let process = parts.next()?.trim();
            let title = parts.next()?.trim();
            if !id.starts_with("0x") || title.is_empty() {
                return None;
            }
            Some(WindowInfo {
                id: id.to_owned(),
                title: if process.is_empty() {
                    title.to_owned()
                } else {
                    format!("{title} [{process}]")
                },
                elements: Vec::new(),
            })
        })
        .collect()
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
            return Ok(parse_windows_list(&windows_op("list", &[])?));
        }
        if cfg!(target_os = "linux") {
            return Ok(parse_wmctrl(&run("wmctrl", &["-l"])?));
        }
        Err(DesktopError::Unsupported(String::from(
            "listar janelas neste sistema",
        )))
    }

    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let target = self.window(title_or_id)?;
        if cfg!(target_os = "windows") {
            windows_op("focus", &[("ULTRON_HWND", &target.id)])?;
            return Ok(target);
        }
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
            if let Some((x, y)) = parse_point(element) {
                let (x, y) = (x.to_string(), y.to_string());
                windows_op(
                    "click_point",
                    &[
                        ("ULTRON_HWND", &window.id),
                        ("ULTRON_X", &x),
                        ("ULTRON_Y", &y),
                    ],
                )?;
            } else {
                windows_op(
                    "click_element",
                    &[("ULTRON_HWND", &window.id), ("ULTRON_ELEMENT", element)],
                )?;
            }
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
            windows_op(
                "type",
                &[("ULTRON_HWND", &window.id), ("ULTRON_TEXT", text)],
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
        let spawned = Command::new(app)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(child) => Ok(child.id()),
            // No Windows muita coisa não é um .exe no PATH: programas
            // registrados (App Paths), atalhos .lnk e apps da Store.
            Err(_) if cfg!(target_os = "windows") => {
                let line = windows_command_line(args);
                let pid = windows_op("launch", &[("ULTRON_APP", app), ("ULTRON_ARGS", &line)])?;
                Ok(pid.trim().parse().unwrap_or(0))
            }
            Err(e) => Err(DesktopError::TargetNotFound(format!("{app}: {e}"))),
        }
    }
}

/// `"x,y"` → coordenada.
pub fn parse_point(text: &str) -> Option<(u32, u32)> {
    let (x, y) = text.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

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
    fn base64_and_encoded_command_match_powershell() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        // [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes('dir'))
        assert_eq!(powershell_encoded("dir"), "ZABpAHIA");
    }

    #[test]
    fn windows_script_fits_the_command_line() {
        // Limite do Windows: 32767 caracteres na linha de comando inteira.
        assert!(powershell_encoded(WIN_SCRIPT).len() < 24_000);
        // Cada variável de ambiente também tem limite de 32767.
        assert!(WIN_TYPE.encode_utf16().count() < 32_000);
        for op in [
            "list",
            "focus",
            "click_point",
            "click_element",
            "type",
            "launch",
        ] {
            assert!(WIN_SCRIPT.contains(&format!("'{op}'")), "{op}");
        }
    }

    #[test]
    fn windows_arguments_survive_quoting() {
        let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(windows_command_line(&args(&["a", "b"])), "a b");
        assert_eq!(
            windows_command_line(&args(&["C:\\Meus Docs\\x.txt"])),
            "\"C:\\Meus Docs\\x.txt\""
        );
        assert_eq!(windows_command_line(&args(&[""])), "\"\"");
        assert_eq!(
            windows_command_line(&args(&["diz \"oi\""])),
            "\"diz \\\"oi\\\"\""
        );
        // Barras no fim antes da aspa de fechamento são dobradas.
        assert_eq!(
            windows_command_line(&args(&["C:\\a b\\"])),
            "\"C:\\a b\\\\\""
        );
    }

    #[test]
    fn windows_list_keeps_dialogs_and_names_the_program() {
        let list = parse_windows_list(
            "0x1A2B\t420\tnotepad\tSem título - Bloco de Notas\r\n\
             0x3C4D\t420\tnotepad\tSalvar como\n\
             lixo\n\
             0x5E6F\t77\t\tSem processo\n",
        );
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].id, "0x1A2B");
        assert_eq!(list[0].title, "Sem título - Bloco de Notas [notepad]");
        assert_eq!(list[1].title, "Salvar como [notepad]");
        assert_eq!(list[2].title, "Sem processo");
    }

    #[test]
    fn window_lookup_prefers_id_then_exact_title_then_partial() {
        let w = |id: &str, title: &str| WindowInfo {
            id: id.into(),
            title: title.into(),
            elements: Vec::new(),
        };
        let all = vec![
            w("0x1", "Documento - Word [winword]"),
            w("0x2", "Word"),
            w("0x3", "Calculadora [calculatorapp]"),
        ];
        assert_eq!(
            find_window(all.clone(), "0X3").map(|w| w.id),
            Some("0x3".into())
        );
        assert_eq!(
            find_window(all.clone(), "word").map(|w| w.id),
            Some("0x2".into())
        );
        assert_eq!(
            find_window(all.clone(), "CALCULADORA").map(|w| w.id),
            Some("0x3".into())
        );
        assert_eq!(
            find_window(all.clone(), "winword").map(|w| w.id),
            Some("0x1".into())
        );
        assert!(find_window(all, "excel").is_none());
    }

    #[cfg(unix)]
    #[test]
    fn helpers_that_hang_are_killed() {
        let mut command = Command::new("sleep");
        command.arg("5");
        let started = Instant::now();
        let (code, _, _) = run_with_timeout(command, Duration::from_millis(200)).unwrap();
        assert_eq!(code, None);
        assert!(started.elapsed() < Duration::from_secs(3));

        let mut command = Command::new("sh");
        command.args(["-c", "echo oi; echo erro >&2; exit 3"]);
        let (code, out, err) = run_with_timeout(command, HELPER_TIMEOUT).unwrap();
        assert_eq!((code, out.trim(), err.trim()), (Some(3), "oi", "erro"));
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
