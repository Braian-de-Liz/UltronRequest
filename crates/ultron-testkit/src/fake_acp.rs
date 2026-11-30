//! Helpers para localizar/compilar o binário `fake-acp` em testes (TDD.md, Fase 9).

use std::path::PathBuf;
use std::process::Command;

/// Localiza o binário `fake-acp` compilado (compilando-o sob demanda se necessário).
pub fn fake_acp_path() -> PathBuf {
    let exe_name = format!("fake-acp{}", std::env::consts::EXE_SUFFIX);
    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        let direct = dir.join(&exe_name);
        if direct.exists() {
            return direct;
        }
        if let Some(parent) = dir.parent() {
            let sibling = parent.join(&exe_name);
            if sibling.exists() {
                return sibling;
            }
        }
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .unwrap_or(manifest_dir);
    let candidate = workspace_root.join("target").join("debug").join(&exe_name);
    if !candidate.exists() {
        let _ = Command::new("cargo")
            .args(["build", "-p", "ultron-testkit", "--bin", "fake-acp"])
            .current_dir(&workspace_root)
            .status();
    }
    candidate
}
