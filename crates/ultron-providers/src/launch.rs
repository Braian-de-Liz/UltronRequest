//! Como iniciar o executável de um agente.
//!
//! No Windows, o `npm install -g` cria três arquivos para cada CLI: um script
//! de shell sem extensão (para Git Bash), `.cmd` e `.ps1`. O sem extensão não
//! é um executável do Windows (erro 193), e o `.cmd` passa pelo `cmd.exe`,
//! que estraga argumentos com quebra de linha, aspas e `%`. Aqui o atalho do
//! npm é desfeito: roda direto o programa que ele chamaria (`node cli.js` ou
//! o `.exe` do pacote).

use std::path::{Path, PathBuf};

use tokio::process::Command;

/// Programa e argumentos iniciais para rodar `path`.
pub fn launch_target(path: &Path) -> (PathBuf, Vec<PathBuf>) {
    if is_batch(path)
        && let Ok(text) = std::fs::read_to_string(path)
        && let Some(target) = npm_shim_target(path, &text)
    {
        return target;
    }
    (path.to_path_buf(), Vec::new())
}

/// `Command` pronto para rodar `path` (argumentos do agente vêm depois).
pub fn command_for(path: &Path) -> Command {
    let (program, prefix) = launch_target(path);
    let mut command = Command::new(program);
    command.args(prefix);
    #[cfg(windows)]
    {
        // Sem janela de console piscando para cada turno.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn is_batch(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

/// Lê o alvo de um atalho `.cmd` do npm (`cmd-shim`): o último caminho entre
/// aspas que começa em `%dp0%` (a pasta do atalho) e não é o `node.exe`.
fn npm_shim_target(shim: &Path, text: &str) -> Option<(PathBuf, Vec<PathBuf>)> {
    let dir = shim.parent()?;
    let target = text
        .split('"')
        .skip(1)
        .step_by(2)
        .filter_map(|quoted| {
            let rest = quoted
                .strip_prefix("%dp0%")
                .or_else(|| quoted.strip_prefix("%~dp0"))?;
            let rest = rest.trim_start_matches(['\\', '/']);
            (!rest.is_empty()).then_some(rest)
        })
        .filter(|rest| !rest.eq_ignore_ascii_case("node.exe"))
        .last()?;
    let target = target
        .split(['\\', '/'])
        .filter(|part| !part.is_empty())
        .fold(dir.to_path_buf(), |acc, part| acc.join(part));
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("js" | "mjs" | "cjs") => {
            let local_node = dir.join("node.exe");
            let node = if local_node.is_file() {
                local_node
            } else {
                PathBuf::from("node")
            };
            Some((node, vec![target]))
        }
        Some("exe") => Some((target, Vec::new())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NPM_JS_SHIM: &str = r#"@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0

IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\node_modules\@anthropic-ai\claude-code\cli.js" %*
"#;

    #[test]
    fn atalho_npm_de_script_vira_node_com_o_script() {
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("claude.cmd");
        std::fs::write(&shim, NPM_JS_SHIM).unwrap();
        let (program, args) = launch_target(&shim);
        assert_eq!(program, PathBuf::from("node"));
        assert_eq!(
            args,
            [dir.path()
                .join("node_modules")
                .join("@anthropic-ai")
                .join("claude-code")
                .join("cli.js")]
        );

        // Com um node.exe ao lado, usa ele.
        std::fs::write(dir.path().join("node.exe"), "").unwrap();
        assert_eq!(launch_target(&shim).0, dir.path().join("node.exe"));
    }

    #[test]
    fn atalho_npm_de_binario_nativo_roda_o_exe() {
        let dir = tempfile::tempdir().unwrap();
        let shim = dir.path().join("claude.cmd");
        std::fs::write(
            &shim,
            "@ECHO off\r\n\"%~dp0\\node_modules\\@anthropic-ai\\claude-code\\bin\\claude.exe\"   %*\r\n",
        )
        .unwrap();
        let (program, args) = launch_target(&shim);
        assert!(program.ends_with(Path::new("bin").join("claude.exe")));
        assert!(args.is_empty());
    }

    #[test]
    fn outros_executaveis_e_cmd_desconhecido_ficam_como_estao() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("agy.exe");
        assert_eq!(launch_target(&exe), (exe.clone(), Vec::new()));
        let cmd = dir.path().join("outro.cmd");
        std::fs::write(&cmd, "@echo off\r\necho oi\r\n").unwrap();
        assert_eq!(launch_target(&cmd), (cmd.clone(), Vec::new()));
    }
}
