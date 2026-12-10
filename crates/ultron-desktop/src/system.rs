//! Controles do sistema: área de transferência, volume, brilho, bloqueio,
//! energia, abrir pasta e lixeira.
//!
//! - Windows: volume e bloqueio nativos (`ultron-win`); brilho pelo WMI do
//!   PowerShell; energia por `shutdown.exe`; lixeira pelo Shell (`trash`).
//! - Linux: `wpctl`/`pactl`, `brightnessctl`, `loginctl`, `systemctl`,
//!   `xdg-open`.
//! - macOS: `osascript`, `pmset`, `open`.
//!
//! Nada passa por shell com texto do modelo: números são validados e
//! caminhos vão como argumento.

use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use crate::error::DesktopError;
use crate::native_os::{run_env, which};

/// Ação de energia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Shutdown,
    Restart,
    Sleep,
}

impl PowerAction {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_lowercase().as_str() {
            "shutdown" | "desligar" | "poweroff" => Some(Self::Shutdown),
            "restart" | "reiniciar" | "reboot" => Some(Self::Restart),
            "sleep" | "suspender" | "dormir" | "suspend" => Some(Self::Sleep),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shutdown => "desligar",
            Self::Restart => "reiniciar",
            Self::Sleep => "suspender",
        }
    }
}

/// Controles do sistema usados pelas ferramentas do Ultron.
pub trait SystemControl: Send + Sync {
    fn clipboard_text(&self) -> Result<String, DesktopError>;
    fn set_clipboard_text(&self, text: &str) -> Result<(), DesktopError>;
    /// `level` de 0 a 100. Devolve uma descrição do estado final.
    fn set_volume(&self, level: Option<u8>, muted: Option<bool>) -> Result<String, DesktopError>;
    /// `level` de 0 a 100.
    fn set_brightness(&self, level: u8) -> Result<(), DesktopError>;
    fn lock_screen(&self) -> Result<(), DesktopError>;
    fn power(&self, action: PowerAction) -> Result<(), DesktopError>;
    /// Abre a pasta (ou mostra o arquivo) no gerenciador de arquivos.
    fn open_in_file_manager(&self, path: &Path) -> Result<(), DesktopError>;
    /// Manda para a Lixeira, de onde dá para restaurar.
    fn move_to_trash(&self, path: &Path) -> Result<(), DesktopError>;
}

/// Implementação real.
#[derive(Default)]
pub struct NativeSystemControl {
    /// No Linux o conteúdo copiado some quando o dono da área de
    /// transferência acaba: o Ultron mantém um aberto enquanto vive.
    clipboard: Mutex<Option<arboard::Clipboard>>,
}

impl std::fmt::Debug for NativeSystemControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeSystemControl")
            .finish_non_exhaustive()
    }
}

impl NativeSystemControl {
    pub fn new() -> Self {
        Self::default()
    }

    fn with_clipboard<T>(
        &self,
        work: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, DesktopError> {
        let mut guard = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(arboard::Clipboard::new().map_err(|e| {
                DesktopError::Unsupported(format!("área de transferência indisponível: {e}"))
            })?);
        }
        let Some(clipboard) = guard.as_mut() else {
            return Err(DesktopError::Unsupported(String::from(
                "área de transferência indisponível",
            )));
        };
        work(clipboard).map_err(|e| DesktopError::Failed(format!("área de transferência: {e}")))
    }
}

fn unsupported<T>(what: &str) -> Result<T, DesktopError> {
    Err(DesktopError::Unsupported(format!(
        "{what} não suportado neste sistema"
    )))
}

/// Dispara sem esperar (desligar, abrir o Explorer).
fn spawn(program: &str, args: &[&str]) -> Result<(), DesktopError> {
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| DesktopError::Failed(format!("{program}: {e}")))
}

/// Script do PowerShell, com o valor por variável de ambiente.
#[cfg(windows)]
fn powershell(script: &str, env: &[(&str, &str)]) -> Result<String, DesktopError> {
    run_env(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", script],
        env,
    )
}

impl SystemControl for NativeSystemControl {
    fn clipboard_text(&self) -> Result<String, DesktopError> {
        self.with_clipboard(|c| c.get_text())
    }

    fn set_clipboard_text(&self, text: &str) -> Result<(), DesktopError> {
        let text = text.to_owned();
        self.with_clipboard(move |c| c.set_text(text))
    }

    fn set_volume(&self, level: Option<u8>, muted: Option<bool>) -> Result<String, DesktopError> {
        if level.is_some_and(|l| l > 100) {
            return Err(DesktopError::Failed(String::from(
                "volume deve ficar entre 0 e 100",
            )));
        }
        if cfg!(windows) {
            let v = ultron_win::set_volume(level.map(|l| f32::from(l) / 100.0), muted)
                .map_err(|e| DesktopError::Failed(e.to_string()))?;
            return Ok(describe_volume((v.level * 100.0).round() as u8, v.muted));
        }
        if cfg!(target_os = "macos") {
            if let Some(level) = level {
                run_env(
                    "osascript",
                    &["-e", &format!("set volume output volume {level}")],
                    &[],
                )?;
            }
            if let Some(muted) = muted {
                run_env(
                    "osascript",
                    &["-e", &format!("set volume output muted {muted}")],
                    &[],
                )?;
            }
            return Ok(String::from("volume ajustado"));
        }
        if which("wpctl") {
            let sink = "@DEFAULT_AUDIO_SINK@";
            if let Some(level) = level {
                let value = format!("{level}%");
                run_env("wpctl", &["set-volume", sink, &value], &[])?;
            }
            if let Some(muted) = muted {
                run_env(
                    "wpctl",
                    &["set-mute", sink, if muted { "1" } else { "0" }],
                    &[],
                )?;
            }
            let state = run_env("wpctl", &["get-volume", sink], &[])?;
            return Ok(parse_wpctl(&state).map_or_else(
                || state.trim().to_owned(),
                |(level, muted)| describe_volume(level, muted),
            ));
        }
        if which("pactl") {
            let sink = "@DEFAULT_SINK@";
            if let Some(level) = level {
                let value = format!("{level}%");
                run_env("pactl", &["set-sink-volume", sink, &value], &[])?;
            }
            if let Some(muted) = muted {
                run_env(
                    "pactl",
                    &["set-sink-mute", sink, if muted { "1" } else { "0" }],
                    &[],
                )?;
            }
            return Ok(String::from("volume ajustado"));
        }
        unsupported("controle de volume (instale wpctl ou pactl)")
    }

    fn set_brightness(&self, level: u8) -> Result<(), DesktopError> {
        if level > 100 {
            return Err(DesktopError::Failed(String::from(
                "brilho deve ficar entre 0 e 100",
            )));
        }
        #[cfg(windows)]
        {
            let value = level.to_string();
            powershell(
                "$m = Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop; \
                 $m | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{ Timeout = 1; Brightness = [byte]$env:ULTRON_BRIGHTNESS } | Out-Null",
                &[("ULTRON_BRIGHTNESS", &value)],
            )
            .map_err(|_| {
                DesktopError::Unsupported(String::from(
                    "este monitor não aceita brilho pelo Windows (comum em monitores externos)",
                ))
            })?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            if which("brightnessctl") {
                run_env("brightnessctl", &["set", &format!("{level}%")], &[])?;
                return Ok(());
            }
            unsupported("controle de brilho (instale brightnessctl)")
        }
    }

    fn lock_screen(&self) -> Result<(), DesktopError> {
        if cfg!(windows) {
            return ultron_win::lock_workstation().map_err(|e| DesktopError::Failed(e.to_string()));
        }
        if cfg!(target_os = "macos") {
            run_env("pmset", &["displaysleepnow"], &[])?;
            return Ok(());
        }
        if which("loginctl") {
            run_env("loginctl", &["lock-session"], &[])?;
            return Ok(());
        }
        if which("xdg-screensaver") {
            run_env("xdg-screensaver", &["lock"], &[])?;
            return Ok(());
        }
        unsupported("bloqueio de tela")
    }

    fn power(&self, action: PowerAction) -> Result<(), DesktopError> {
        if cfg!(windows) {
            return match action {
                PowerAction::Shutdown => spawn("shutdown", &["/s", "/t", "0"]),
                PowerAction::Restart => spawn("shutdown", &["/r", "/t", "0"]),
                PowerAction::Sleep => {
                    // `rundll32 powrprof.dll,SetSuspendState` hiberna quando a
                    // hibernação está ligada; o Forms suspende de verdade.
                    spawn(
                        "powershell",
                        &[
                            "-NoProfile",
                            "-NonInteractive",
                            "-Command",
                            "Add-Type -AssemblyName System.Windows.Forms; \
                             [System.Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false) | Out-Null",
                        ],
                    )
                }
            };
        }
        if cfg!(target_os = "macos") {
            let verb = match action {
                PowerAction::Shutdown => "shut down",
                PowerAction::Restart => "restart",
                PowerAction::Sleep => "sleep",
            };
            return spawn(
                "osascript",
                &[
                    "-e",
                    &format!("tell application \"System Events\" to {verb}"),
                ],
            );
        }
        let verb = match action {
            PowerAction::Shutdown => "poweroff",
            PowerAction::Restart => "reboot",
            PowerAction::Sleep => "suspend",
        };
        spawn("systemctl", &[verb])
    }

    fn open_in_file_manager(&self, path: &Path) -> Result<(), DesktopError> {
        let text = path.to_string_lossy();
        if cfg!(windows) {
            // Arquivo: abre a pasta com ele selecionado.
            if path.is_file() {
                return spawn("explorer.exe", &[&format!("/select,{text}")]);
            }
            return spawn("explorer.exe", &[&text]);
        }
        let target = if path.is_file() {
            path.parent().unwrap_or(path).to_string_lossy().into_owned()
        } else {
            text.into_owned()
        };
        if cfg!(target_os = "macos") {
            return spawn("open", &[&target]);
        }
        spawn("xdg-open", &[&target])
    }

    fn move_to_trash(&self, path: &Path) -> Result<(), DesktopError> {
        trash::delete(path).map_err(|e| DesktopError::Failed(format!("lixeira: {e}")))
    }
}

fn describe_volume(level: u8, muted: bool) -> String {
    if muted {
        format!("volume em {level}% (mudo)")
    } else {
        format!("volume em {level}%")
    }
}

/// `Volume: 0.40 [MUTED]` → (40, true).
pub fn parse_wpctl(text: &str) -> Option<(u8, bool)> {
    let value = text.split_whitespace().nth(1)?.parse::<f32>().ok()?;
    let level = (value * 100.0).round().clamp(0.0, 150.0) as u8;
    Some((level, text.contains("MUTED")))
}

/// Para testes: guarda o que foi pedido.
#[derive(Debug, Default)]
pub struct FakeSystemControl {
    clipboard: Mutex<String>,
    calls: Mutex<Vec<String>>,
}

impl FakeSystemControl {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn record(&self, call: String) {
        self.calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(call);
    }
}

impl SystemControl for FakeSystemControl {
    fn clipboard_text(&self) -> Result<String, DesktopError> {
        Ok(self
            .clipboard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone())
    }

    fn set_clipboard_text(&self, text: &str) -> Result<(), DesktopError> {
        *self.clipboard.lock().unwrap_or_else(|e| e.into_inner()) = text.to_owned();
        self.record(format!("clipboard:{text}"));
        Ok(())
    }

    fn set_volume(&self, level: Option<u8>, muted: Option<bool>) -> Result<String, DesktopError> {
        self.record(format!("volume:{level:?}:{muted:?}"));
        Ok(describe_volume(level.unwrap_or(50), muted.unwrap_or(false)))
    }

    fn set_brightness(&self, level: u8) -> Result<(), DesktopError> {
        self.record(format!("brightness:{level}"));
        Ok(())
    }

    fn lock_screen(&self) -> Result<(), DesktopError> {
        self.record(String::from("lock"));
        Ok(())
    }

    fn power(&self, action: PowerAction) -> Result<(), DesktopError> {
        self.record(format!("power:{}", action.label()));
        Ok(())
    }

    fn open_in_file_manager(&self, path: &Path) -> Result<(), DesktopError> {
        self.record(format!("open:{}", path.display()));
        Ok(())
    }

    fn move_to_trash(&self, path: &Path) -> Result<(), DesktopError> {
        // Simula a lixeira apagando de fato, para os testes verem o efeito.
        if path.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
        self.record(format!("trash:{}", path.display()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_o_volume_do_wpctl() {
        assert_eq!(parse_wpctl("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(parse_wpctl("Volume: 0.75 [MUTED]\n"), Some((75, true)));
        assert_eq!(parse_wpctl("lixo"), None);
    }

    #[test]
    fn acoes_de_energia_em_portugues_e_ingles() {
        assert_eq!(PowerAction::parse("Desligar"), Some(PowerAction::Shutdown));
        assert_eq!(PowerAction::parse("reboot"), Some(PowerAction::Restart));
        assert_eq!(PowerAction::parse("dormir"), Some(PowerAction::Sleep));
        assert_eq!(PowerAction::parse("formatar"), None);
    }
}
