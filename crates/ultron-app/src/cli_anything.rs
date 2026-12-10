//! Ponte para os CLIs gerados pelo CLI-Anything (github.com/HKUDS/CLI-Anything).
//!
//! O CLI-Anything faz o Claude Code escrever uma linha de comando para um
//! programa que não tem integração (GIMP, Blender, Inkscape, LibreOffice...).
//! Cada CLI instalado vira um executável `cli-anything-<programa>` no PATH.
//! Aqui o Ultron só descobre esses executáveis e os roda **sem shell**, com
//! argumentos em lista, tempo limite e saída truncada. Quem decide se a
//! chamada acontece é o `PolicyEngine` (ver `tools.rs`).

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Prefixo dos executáveis que o CLI-Anything instala.
pub const PREFIX: &str = "cli-anything-";
/// Desliga a descoberta quando vale `0`, `off` ou `false`.
pub const ENV_SWITCH: &str = "ULTRON_CLI_ANYTHING";

const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const MAX_ARGS: usize = 64;
const MAX_ARG_LEN: usize = 4096;

/// Um CLI instalado: `name` é o programa (`gimp` em `cli-anything-gimp`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Harness {
    pub name: String,
    pub path: PathBuf,
}

/// A descoberta está ligada? Padrão: sim.
pub fn enabled_by_env(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off" | "false" | "no" | "nao" | "não")
    )
}

/// Procura `cli-anything-*` nas pastas do PATH. A primeira ocorrência de
/// cada nome vence, como no shell. Resultado em ordem alfabética.
pub fn discover(path_var: &OsStr) -> Vec<Harness> {
    let mut found: Vec<Harness> = Vec::new();
    for dir in std::env::split_paths(path_var) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut here: Vec<Harness> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let name = harness_name(path.file_name()?.to_str()?)?;
                is_executable(&path).then_some(Harness { name, path })
            })
            .collect();
        here.sort_by(|a, b| a.path.cmp(&b.path));
        for harness in here {
            if !found.iter().any(|h| h.name == harness.name) {
                found.push(harness);
            }
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// `cli-anything-gimp` (ou `.exe`/`.cmd`/`.bat` no Windows) → `gimp`.
fn harness_name(file: &str) -> Option<String> {
    let lower = file.to_ascii_lowercase();
    let stem = [".exe", ".cmd", ".bat"]
        .iter()
        .find_map(|ext| lower.strip_suffix(ext))
        .unwrap_or(&lower);
    let name = stem.strip_prefix(PREFIX)?;
    valid_name(name).then(|| name.to_owned())
}

/// Só letras minúsculas, dígitos, `-` e `_`: o nome entra na mensagem ao
/// modelo e na regra da política, então nada de espaços ou caminhos.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// No Windows só roda o que tem extensão de executável: o `pip`/`npm` deixam
/// ao lado scripts sem extensão (para Git Bash) que dariam erro 193.
#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    let runnable = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["exe", "cmd", "bat", "com"]
            .iter()
            .any(|x| x.eq_ignore_ascii_case(e))
    });
    runnable
        && std::fs::metadata(path)
            .map(|m| m.is_file())
            .unwrap_or(false)
}

/// Confere os argumentos vindos do modelo antes de rodar.
pub fn check_args(args: &[String]) -> Result<(), String> {
    if args.len() > MAX_ARGS {
        return Err(format!("argumentos demais (máximo {MAX_ARGS})"));
    }
    if let Some(arg) = args.iter().find(|a| a.len() > MAX_ARG_LEN) {
        return Err(format!(
            "argumento longo demais ({} bytes, máximo {MAX_ARG_LEN})",
            arg.len()
        ));
    }
    if args.iter().any(|a| a.contains('\0')) {
        return Err(String::from("argumento com byte nulo"));
    }
    Ok(())
}

/// Roda o executável sem shell, na pasta `cwd`, e devolve stdout (mais
/// stderr, se houver). Mata o processo se passar de `timeout`.
pub fn run(
    program: &Path,
    args: &[String],
    cwd: &Path,
    timeout: Duration,
) -> Result<String, String> {
    check_args(args)?;
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Grupo de processos próprio: no tempo limite, o programa que o CLI
    // abriu (GIMP, Blender...) morre junto, em vez de ficar órfão.
    crate::process::own_group(crate::process::quiet(&mut command));
    let mut child = command
        .spawn()
        .map_err(|e| format!("não foi possível iniciar {}: {e}", program.display()))?;

    // Ler em threads evita travar quando a saída enche o pipe.
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let (out_tx, out_rx) = std::sync::mpsc::channel();
    let (err_tx, err_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || out_tx.send(drain(stdout.as_mut())));
    std::thread::spawn(move || err_tx.send(drain(stderr.as_mut())));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() >= deadline => {
                kill_tree(&mut child);
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("falha esperando o processo: {e}")),
        }
    };
    // Se algum neto ainda segura o pipe, não espera por ele para sempre.
    let grace = Duration::from_secs(2);
    let stdout = out_rx.recv_timeout(grace).unwrap_or_default();
    let stderr = err_rx.recv_timeout(grace).unwrap_or_default();

    let mut text = truncate(&String::from_utf8_lossy(&stdout));
    let stderr = String::from_utf8_lossy(&stderr);
    if !stderr.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("[stderr]\n");
        text.push_str(&truncate(&stderr));
    }
    match status {
        None => Err(format!(
            "tempo limite de {}s esgotado; processo encerrado\n{text}",
            timeout.as_secs()
        )),
        Some(status) if status.success() => Ok(if text.is_empty() {
            String::from("(sem saída)")
        } else {
            text
        }),
        Some(status) => Err(format!(
            "saiu com código {}\n{text}",
            status
                .code()
                .map_or_else(|| String::from("?"), |c| c.to_string())
        )),
    }
}

fn kill_tree(child: &mut std::process::Child) {
    crate::process::kill_tree(child);
    let _ = child.wait();
}

fn drain<R: Read>(reader: Option<&mut R>) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Some(r) = reader {
        // Lê tudo (para o processo não travar), mas guarda só o começo.
        let mut chunk = [0u8; 8192];
        while let Ok(n) = r.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if buf.len() < MAX_OUTPUT_BYTES + 4 {
                buf.extend_from_slice(&chunk[..n]);
            }
        }
    }
    buf
}

fn truncate(text: &str) -> String {
    if text.len() <= MAX_OUTPUT_BYTES {
        return text.trim_end().to_owned();
    }
    let mut end = MAX_OUTPUT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n… [saída truncada em {end} bytes]", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_validos_e_extensoes_do_windows() {
        assert_eq!(harness_name("cli-anything-gimp").as_deref(), Some("gimp"));
        assert_eq!(
            harness_name("cli-anything-draw_io.EXE").as_deref(),
            Some("draw_io")
        );
        assert_eq!(harness_name("cli-anything-obs.cmd").as_deref(), Some("obs"));
        assert_eq!(harness_name("cli-anything-"), None);
        assert_eq!(harness_name("gimp"), None);
        assert_eq!(harness_name("cli-anything-a b"), None);
        assert_eq!(harness_name("cli-anything-../x"), None);
    }

    #[test]
    fn interruptor_por_variavel_de_ambiente() {
        assert!(enabled_by_env(None));
        assert!(enabled_by_env(Some("1")));
        assert!(!enabled_by_env(Some("off")));
        assert!(!enabled_by_env(Some(" 0 ")));
        assert!(!enabled_by_env(Some("FALSE")));
    }

    #[test]
    fn argumentos_conferidos() {
        assert!(check_args(&[String::from("layer"), String::from("add")]).is_ok());
        assert!(check_args(&vec![String::from("x"); MAX_ARGS + 1]).is_err());
        assert!(check_args(&[String::from("a\0b")]).is_err());
        assert!(check_args(&["x".repeat(MAX_ARG_LEN + 1)]).is_err());
    }

    #[test]
    fn saida_longa_truncada_em_fronteira_de_caractere() {
        let long = "é".repeat(MAX_OUTPUT_BYTES);
        let cut = truncate(&long);
        assert!(cut.contains("saída truncada"));
        assert!(cut.len() < long.len());
    }
}
