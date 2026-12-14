//! `OsOperator` real, sem `unsafe` aqui: no Windows usa o `ultron-win`; nos outros, as ferramentas do sistema.
//!
//! - Windows: chamadas nativas pelo crate `ultron-win` (user32, UI
//!   Automation, Shell), sem processos auxiliares: todas as janelas
//!   (diálogos inclusive), foco, digitação Unicode, clique por nome ou
//!   coordenada, processos e abertura de programas registrados, atalhos e
//!   apps do menu Iniciar/Store.
//! - Processos: `ps` (Unix).
//! - Abrir programa: `std::process::Command`, sem shell e sem esperar o fim.
//! - Janelas: `wmctrl` no Linux.
//! - Digitar: `xdotool` (Linux/X11), System Events (macOS).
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
use crate::os::{InputTarget, OsOperator, ProcessInfo, WindowInfo};
use crate::screen::{PixelLayout, Screenshot, encode, from_png};

const ATSPI_CLICK: &str = include_str!("helpers/atspi_click.py");

/// Tempo máximo de um comando auxiliar (xdotool, wmctrl...). Um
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
    }

    /// Janela para entrada simulada (focar, clicar, digitar, teclar): as do
    /// próprio Ultron ficam fora da busca, para um título como "Ultron" não
    /// resolver para o chat dele.
    fn input_window(&self, window_id: &str) -> Result<WindowInfo, DesktopError> {
        if !cfg!(target_os = "windows") {
            return self.window(window_id);
        }
        let me = std::process::id();
        let (own, others): (Vec<_>, Vec<_>) = ultron_win::list_windows()
            .map_err(win_error)?
            .into_iter()
            .partition(|w| w.pid == me);
        let own: Vec<WindowInfo> = own.iter().map(window_info).collect();
        let self_refusal = || {
            DesktopError::Failed(format!(
                "'{}' é a janela do próprio Ultron; ele não clica, digita nem tecla nela",
                window_id.trim()
            ))
        };
        if own
            .iter()
            .any(|w| w.id.eq_ignore_ascii_case(window_id.trim()))
        {
            return Err(self_refusal());
        }
        match find_window(others.iter().map(window_info).collect(), window_id) {
            Err(DesktopError::TargetNotFound(_)) if find_window(own, window_id).is_ok() => {
                Err(self_refusal())
            }
            other => other,
        }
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

pub(crate) fn which(program: &str) -> bool {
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

pub(crate) fn run_env(
    program: &str,
    args: &[&str],
    env: &[(&str, &str)],
) -> Result<String, DesktopError> {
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
pub(crate) fn run_with_timeout(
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

/// Erro do `ultron-win` → erro do operador.
/// O próprio Ultron roda como root (Linux)?
fn running_as_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .and_then(|uids| uids.split_whitespace().nth(1).map(|u| u == "0"))
        })
        .unwrap_or(false)
}

fn win_error(e: ultron_win::WinError) -> DesktopError {
    match e.kind {
        ultron_win::ErrorKind::NotFound => DesktopError::TargetNotFound(e.message),
        ultron_win::ErrorKind::Unsupported => DesktopError::Unsupported(e.message),
        ultron_win::ErrorKind::Blocked | ultron_win::ErrorKind::Failed => {
            DesktopError::Failed(e.message)
        }
    }
}

fn win_hwnd(window: &WindowInfo) -> Result<isize, DesktopError> {
    ultron_win::parse_id(&window.id)
        .ok_or_else(|| DesktopError::TargetNotFound(format!("janela {}", window.id)))
}

/// Janela do Windows → `WindowInfo`. O nome do programa entra no título
/// (`Sem título - Bloco de Notas [notepad]`), então dá para achar a janela
/// também pelo programa.
pub fn window_info(window: &ultron_win::Window) -> WindowInfo {
    WindowInfo {
        id: window.id(),
        title: if window.process.is_empty() {
            window.title.clone()
        } else {
            format!("{} [{}]", window.title, window.process)
        },
        elements: Vec::new(),
    }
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

/// Escolhe a janela, sem chutar: id exato; senão título igual (com ou sem o
/// ` [programa]` do fim); senão título que contém o texto. Sem diferenciar
/// maiúsculas. Se mais de uma janela empata no melhor critério, devolve
/// [`DesktopError::AmbiguousTarget`] com as candidatas, para o agente
/// escolher pelo id.
pub fn find_window(windows: Vec<WindowInfo>, query: &str) -> Result<WindowInfo, DesktopError> {
    let query = query.trim();
    let lower = query.to_lowercase();
    if lower.is_empty() {
        return Err(DesktopError::TargetNotFound(String::from(
            "janela não informada",
        )));
    }
    let mut exact = Vec::new();
    let mut partial = Vec::new();
    for w in windows {
        if w.id.eq_ignore_ascii_case(query) {
            return Ok(w);
        }
        let title = w.title.to_lowercase();
        let bare = strip_process_suffix(&title);
        if title == lower || bare == lower {
            exact.push(w);
        } else if title.contains(&lower) {
            partial.push(w);
        }
    }
    let mut pick = if exact.is_empty() { partial } else { exact };
    let n = pick.len();
    if n <= 1 {
        return pick
            .pop()
            .ok_or_else(|| DesktopError::TargetNotFound(format!("janela {query}")));
    }
    const SHOWN: usize = 8;
    let mut list: Vec<String> = pick
        .iter()
        .take(SHOWN)
        .map(|w| format!("{} {}", w.id, w.title))
        .collect();
    if n > SHOWN {
        list.push(format!("... e mais {}", n - SHOWN));
    }
    Err(DesktopError::AmbiguousTarget(format!(
        "{n} janelas casam com '{query}'; repita usando o id de uma delas: {}",
        list.join("; ")
    )))
}

/// `"sem título - bloco de notas [notepad]"` → `"sem título - bloco de notas"`.
fn strip_process_suffix(title: &str) -> &str {
    match title.rfind(" [") {
        Some(i) if title.ends_with(']') => &title[..i],
        _ => title,
    }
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

/// Confere o atalho antes de mexer em qualquer janela.
pub fn validate_keys(spec: &str) -> Result<(), DesktopError> {
    ultron_win::parse_keys(spec)
        .map(|_| ())
        .map_err(|e| DesktopError::InvalidParams {
            tool: String::from("press_keys"),
            reason: e.message,
        })
}

/// Atalho no formato do Ultron (`ctrl+s alt+tab`) → argumentos do
/// `xdotool key` (`ctrl+s alt+Tab`). Valida antes com as mesmas regras do
/// Windows, para o agente receber o mesmo erro nos dois sistemas.
pub fn xdotool_keys(spec: &str) -> Result<Vec<String>, DesktopError> {
    validate_keys(spec)?;
    let name = |part: &str| -> String {
        let p = part.trim().to_lowercase();
        let mapped = match p.as_str() {
            "ctrl" | "control" | "ctl" => "ctrl",
            "shift" => "shift",
            "alt" | "option" => "alt",
            "win" | "windows" | "super" | "meta" | "cmd" => "super",
            "enter" | "return" => "Return",
            "tab" => "Tab",
            "esc" | "escape" => "Escape",
            "space" | "spacebar" => "space",
            "backspace" | "back" => "BackSpace",
            "delete" | "del" => "Delete",
            "insert" | "ins" => "Insert",
            "home" => "Home",
            "end" => "End",
            "pageup" | "pgup" => "Prior",
            "pagedown" | "pgdn" => "Next",
            "left" => "Left",
            "up" => "Up",
            "right" => "Right",
            "down" => "Down",
            "printscreen" | "prtsc" => "Print",
            "capslock" => "Caps_Lock",
            "menu" | "apps" | "contextmenu" => "Menu",
            "volumemute" | "mute" => "XF86AudioMute",
            "volumedown" => "XF86AudioLowerVolume",
            "volumeup" => "XF86AudioRaiseVolume",
            "nexttrack" => "XF86AudioNext",
            "prevtrack" | "previoustrack" => "XF86AudioPrev",
            "stop" | "mediastop" => "XF86AudioStop",
            "playpause" | "play" | "pause" => "XF86AudioPlay",
            _ => "",
        };
        if !mapped.is_empty() {
            mapped.to_owned()
        } else if p.starts_with('f') && p.len() > 1 {
            p.to_uppercase()
        } else {
            p
        }
    };
    Ok(spec
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|c| !c.is_empty())
        .map(|combo| combo.split('+').map(name).collect::<Vec<_>>().join("+"))
        .collect())
}

impl OsOperator for NativeOsOperator {
    fn press_keys(&self, window_id: Option<&str>, keys: &str) -> Result<(), DesktopError> {
        validate_keys(keys)?;
        let window = window_id
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(|w| self.input_window(w))
            .transpose()?;
        if cfg!(target_os = "windows") {
            let hwnd = window.as_ref().map(win_hwnd).transpose()?;
            ultron_win::press_keys(hwnd, keys).map_err(win_error)?;
            return Ok(());
        }
        if cfg!(target_os = "linux") {
            let combos = xdotool_keys(keys)?;
            if let Some(window) = &window
                && run("xdotool", &["windowactivate", "--sync", &window.id]).is_err()
            {
                run("xdotool", &["windowfocus", "--sync", &window.id])?;
            }
            let mut args = vec!["key", "--clearmodifiers", "--delay", "60"];
            args.extend(combos.iter().map(String::as_str));
            run("xdotool", &args)?;
            return Ok(());
        }
        Err(DesktopError::Unsupported(String::from(
            "atalhos de teclado neste sistema",
        )))
    }

    fn input_target(&self, window: Option<&str>) -> Result<InputTarget, DesktopError> {
        let window = window.map(str::trim).filter(|w| !w.is_empty());
        if cfg!(target_os = "windows") {
            let hwnd = window
                .map(|w| self.input_window(w).and_then(|found| win_hwnd(&found)))
                .transpose()?;
            let owner = ultron_win::window_owner(hwnd).map_err(win_error)?;
            if owner.pid == std::process::id() {
                return Err(DesktopError::Failed(String::from(
                    "a janela em foco é do próprio Ultron",
                )));
            }
            return Ok(InputTarget {
                id: ultron_win::format_id(owner.hwnd),
                title: owner.title,
                process: owner.process,
                class: owner.class,
                elevated: owner.elevated,
            });
        }
        if cfg!(target_os = "linux") {
            let (id, title) = match window {
                Some(w) => {
                    let found = self.window(w)?;
                    (found.id, found.title)
                }
                None => {
                    let raw = run("xdotool", &["getactivewindow"])?;
                    let n: u64 = raw.trim().parse().map_err(|_| {
                        DesktopError::Failed(String::from("janela em foco desconhecida"))
                    })?;
                    let id = format!("0x{n:08x}");
                    let title = run("xdotool", &["getwindowname", &n.to_string()])
                        .map(|t| t.trim().to_owned())
                        .unwrap_or_default();
                    (id, title)
                }
            };
            let decimal = u64::from_str_radix(id.trim_start_matches("0x"), 16)
                .map_err(|_| DesktopError::Failed(format!("id de janela inválido: {id}")))?;
            let pid: u32 = run("xdotool", &["getwindowpid", &decimal.to_string()])?
                .trim()
                .parse()
                .map_err(|_| {
                    DesktopError::Failed(String::from("programa da janela desconhecido"))
                })?;
            let process = std::fs::read_to_string(format!("/proc/{pid}/comm"))
                .map(|c| c.trim().to_owned())
                .unwrap_or_default();
            // Dono root (com o Ultron sem root) ou ilegível: conta como elevado.
            let elevated = match std::fs::read_to_string(format!("/proc/{pid}/status")) {
                Ok(status) => status
                    .lines()
                    .find_map(|l| l.strip_prefix("Uid:"))
                    .and_then(|uids| uids.split_whitespace().nth(1))
                    .is_none_or(|euid| euid == "0" && !running_as_root()),
                Err(_) => true,
            };
            return Ok(InputTarget {
                id,
                title,
                process,
                class: String::new(),
                elevated,
            });
        }
        Err(DesktopError::Unsupported(String::from(
            "identificar a janela-alvo neste sistema",
        )))
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>, DesktopError> {
        if cfg!(target_os = "windows") {
            let windows = ultron_win::list_windows().map_err(win_error)?;
            return Ok(windows.iter().map(window_info).collect());
        }
        if cfg!(target_os = "linux") {
            return Ok(parse_wmctrl(&run("wmctrl", &["-l"])?));
        }
        Err(DesktopError::Unsupported(String::from(
            "listar janelas neste sistema",
        )))
    }

    fn focus_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let target = self.input_window(title_or_id)?;
        if cfg!(target_os = "windows") {
            ultron_win::focus(win_hwnd(&target)?).map_err(win_error)?;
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

    fn move_window(
        &self,
        title_or_id: &str,
        placement: ultron_win::Placement,
    ) -> Result<WindowInfo, DesktopError> {
        let target = self.window(title_or_id)?;
        if cfg!(target_os = "windows") {
            ultron_win::place(win_hwnd(&target)?, placement).map_err(win_error)?;
            return Ok(target);
        }
        Err(DesktopError::Unsupported(String::from(
            "mover janelas neste sistema",
        )))
    }

    fn close_window(&self, title_or_id: &str) -> Result<WindowInfo, DesktopError> {
        let target = self.window(title_or_id)?;
        if cfg!(target_os = "windows") {
            ultron_win::close(win_hwnd(&target)?).map_err(win_error)?;
            return Ok(target);
        }
        if cfg!(target_os = "linux") {
            run("wmctrl", &["-i", "-c", &target.id])?;
            return Ok(target);
        }
        Err(DesktopError::Unsupported(String::from(
            "fechar janelas neste sistema",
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
        let window = self.input_window(window_id)?;
        if cfg!(target_os = "windows") {
            let hwnd = win_hwnd(&window)?;
            match parse_point(element) {
                Some((x, y)) => ultron_win::click_point(
                    hwnd,
                    i32::try_from(x).unwrap_or(i32::MAX),
                    i32::try_from(y).unwrap_or(i32::MAX),
                ),
                None => ultron_win::click_element(hwnd, element).map(|_| ()),
            }
            .map_err(win_error)?;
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
        let window = self.input_window(window_id)?;
        if cfg!(target_os = "windows") {
            ultron_win::type_text(win_hwnd(&window)?, text).map_err(win_error)?;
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
            Ok(ultron_win::list_processes()
                .map_err(win_error)?
                .into_iter()
                .map(|p| ProcessInfo {
                    pid: p.pid,
                    name: p.name,
                })
                .collect())
        } else {
            Ok(parse_ps(&run("ps", &["-eo", "pid=,comm="])?))
        }
    }

    fn capture_screen(&self) -> Result<Screenshot, DesktopError> {
        if cfg!(target_os = "windows") {
            let shot = ultron_win::capture_screen().map_err(win_error)?;
            return encode(shot.width, shot.height, &shot.bgra, PixelLayout::Bgra);
        }
        capture_with_tools(None)
    }

    fn capture_window(&self, window_id: &str) -> Result<(WindowInfo, Screenshot), DesktopError> {
        let window = self.window(window_id)?;
        let shot = if cfg!(target_os = "windows") {
            let shot = ultron_win::capture_window(win_hwnd(&window)?).map_err(win_error)?;
            encode(shot.width, shot.height, &shot.bgra, PixelLayout::Bgra)?
        } else {
            capture_with_tools(Some(&window.id))?
        };
        Ok((window, shot))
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
                // Primeiro o Shell (programas registrados, atalhos,
                // documentos); depois o nome no menu Iniciar.
                let pid = ultron_win::shell_open(app, &windows_command_line(args))
                    .or_else(|_| ultron_win::open_start_app(app))
                    .map_err(|e| match e.kind {
                        ultron_win::ErrorKind::NotFound => DesktopError::TargetNotFound(format!(
                            "{app}: não está no PATH, não é um programa registrado nem um app do \
                             menu Iniciar"
                        )),
                        _ => win_error(e),
                    })?;
                Ok(pid.unwrap_or(0))
            }
            Err(e) => Err(DesktopError::TargetNotFound(format!("{app}: {e}"))),
        }
    }
}

/// Programas que capturam a tela, em ordem de preferência, cada um gravando
/// PNG em `file`. `window` é o id do X11 (`0x…`) para capturar uma janela.
/// No Wayland só a tela inteira (o protocolo não deixa um programa capturar
/// a janela de outro).
pub fn capture_commands(
    window: Option<&str>,
    wayland: bool,
    file: &str,
) -> Vec<(&'static str, Vec<String>)> {
    let s = |v: &str| v.to_owned();
    if cfg!(target_os = "macos") {
        return match window {
            Some(_) => Vec::new(),
            None => vec![("screencapture", vec![s("-x"), s("-t"), s("png"), s(file)])],
        };
    }
    match (window, wayland) {
        (Some(_), true) => Vec::new(),
        (Some(id), false) => vec![
            ("import", vec![s("-window"), s(id), s(file)]),
            ("maim", vec![s("-i"), s(id), s(file)]),
        ],
        (None, true) => vec![
            ("grim", vec![s(file)]),
            ("gnome-screenshot", vec![s("-f"), s(file)]),
            (
                "spectacle",
                vec![s("-b"), s("-n"), s("-f"), s("-o"), s(file)],
            ),
        ],
        (None, false) => vec![
            ("import", vec![s("-window"), s("root"), s(file)]),
            ("maim", vec![s(file)]),
            ("scrot", vec![s("-o"), s(file)]),
            ("gnome-screenshot", vec![s("-f"), s(file)]),
        ],
    }
}

/// Captura por um programa do sistema (Linux e macOS), via arquivo temporário.
fn capture_with_tools(window: Option<&str>) -> Result<Screenshot, DesktopError> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    // Nome único por processo e por captura (capturas simultâneas não se
    // misturam).
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("ultron-captura-{}-{n}.png", std::process::id()));
    let path = file.to_string_lossy().into_owned();
    let commands = capture_commands(window, wayland, &path);
    if commands.is_empty() {
        return Err(DesktopError::Unsupported(String::from(
            if window.is_some() {
                "capturar uma janela só neste sistema não dá (Wayland/macOS); capture a tela inteira"
            } else {
                "captura de tela neste sistema"
            },
        )));
    }
    let mut tried = Vec::new();
    for (program, args) in &commands {
        if !which(program) {
            continue;
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let result =
            run(program, &args).and_then(|_| std::fs::read(&file).map_err(DesktopError::from));
        let _ = std::fs::remove_file(&file);
        match result {
            Ok(bytes) => return from_png(&bytes),
            Err(e) => tried.push(format!("{program}: {e}")),
        }
    }
    let names: Vec<&str> = commands.iter().map(|(p, _)| *p).collect();
    Err(DesktopError::Unsupported(if tried.is_empty() {
        format!(
            "nenhum programa de captura instalado (instale um destes: {})",
            names.join(", ")
        )
    } else {
        format!("a captura falhou: {}", tried.join("; "))
    }))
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
    fn parses_ps_and_wmctrl() {
        let ps = parse_ps("    1 systemd\n  420 cargo\nlixo\n");
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[1].pid, 420);
        assert_eq!(ps[1].name, "cargo");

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
    fn windows_titles_name_the_program() {
        let w = |process: &str| ultron_win::Window {
            hwnd: 0x1A2B,
            pid: 420,
            process: process.into(),
            title: "Salvar como".into(),
        };
        let info = window_info(&w("notepad"));
        assert_eq!(info.id, "0x1A2B");
        assert_eq!(info.title, "Salvar como [notepad]");
        assert_eq!(window_info(&w("")).title, "Salvar como");
        assert_eq!(win_hwnd(&info).ok(), Some(0x1A2B));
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
        let id = |q: &str| find_window(all.clone(), q).map(|w| w.id).ok();
        assert_eq!(id("0X3"), Some("0x3".into()));
        // Título igual vence o parcial, mesmo havendo vários parciais.
        assert_eq!(id("word"), Some("0x2".into()));
        // Título sem o " [programa]" do fim também é igual.
        assert_eq!(id("CALCULADORA"), Some("0x3".into()));
        // Parcial único.
        assert_eq!(id("winword"), Some("0x1".into()));
        assert!(matches!(
            find_window(all.clone(), "excel"),
            Err(DesktopError::TargetNotFound(_))
        ));
        assert!(matches!(
            find_window(all, "  "),
            Err(DesktopError::TargetNotFound(_))
        ));
    }

    #[test]
    fn ambiguous_window_titles_list_the_candidates() {
        let w = |id: &str, title: &str| WindowInfo {
            id: id.into(),
            title: title.into(),
            elements: Vec::new(),
        };
        let all = vec![
            w("0x1", "Sem título - Bloco de Notas [notepad]"),
            w("0x2", "notas.txt - Bloco de Notas [notepad]"),
            w("0x3", "Ultron [ultron-desktop]"),
        ];
        // Dois parciais: nada de pegar o primeiro.
        let err = find_window(all.clone(), "bloco de notas").unwrap_err();
        let DesktopError::AmbiguousTarget(message) = err else {
            panic!("esperava ambiguidade: {err:?}");
        };
        assert!(
            message.contains("0x1") && message.contains("0x2"),
            "{message}"
        );
        assert!(!message.contains("0x3"), "{message}");
        // Dois títulos iguais também são ambíguos.
        let twins = vec![w("0xA", "Calculadora"), w("0xB", "Calculadora")];
        assert!(matches!(
            find_window(twins.clone(), "calculadora"),
            Err(DesktopError::AmbiguousTarget(_))
        ));
        // O id resolve a ambiguidade.
        assert_eq!(find_window(twins, "0xb").unwrap().id, "0xB");
        assert_eq!(strip_process_suffix("a [b]"), "a");
        assert_eq!(strip_process_suffix("a [b] c"), "a [b] c");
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn capture_programs_match_the_display_server() {
        let names = |w: Option<&str>, wayland| {
            capture_commands(w, wayland, "/tmp/x.png")
                .into_iter()
                .map(|(p, _)| p)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(None, false)[0], "import");
        assert_eq!(names(None, true)[0], "grim");
        // Wayland não deixa capturar a janela de outro programa.
        assert!(names(Some("0x3a00007"), true).is_empty());
        let (program, args) = &capture_commands(Some("0x3a00007"), false, "/tmp/x.png")[0];
        assert_eq!(*program, "import");
        assert_eq!(args, &["-window", "0x3a00007", "/tmp/x.png"]);
    }

    #[test]
    fn key_specs_translate_to_xdotool() {
        assert_eq!(
            xdotool_keys("ctrl+s alt+tab, enter win+r f5").unwrap(),
            vec!["ctrl+s", "alt+Tab", "Return", "super+r", "F5"]
        );
        assert!(xdotool_keys("ctrl+banana").is_err());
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
