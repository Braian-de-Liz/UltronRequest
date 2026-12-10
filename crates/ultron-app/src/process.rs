//! Processos auxiliares iguais no Linux, macOS e Windows.

use std::process::{Child, Command, Stdio};

/// Sem janela de console piscando no Windows.
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Encerra o processo e os filhos dele (o `powershell` que o script de voz
/// abriu, o GIMP que um CLI abriu...). No Unix, o filho precisa ter sido
/// criado com grupo próprio (`process_group(0)`) para os netos irem junto.
pub fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // `kill -KILL -- -<pgid>`: o grupo inteiro (o pgid é o pid do filho).
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{}", child.id())])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        // `Child::kill` no Windows só encerra o processo, não os filhos.
        let _ = quiet(
            Command::new("taskkill")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .status();
    }
    let _ = child.kill();
}

/// Grupo de processos próprio (Unix), para `kill_tree` pegar os netos.
pub fn own_group(command: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
}
