//! Helpers para localizar/compilar o binário `fake-acp` em testes (TDD.md, Fase 9).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Localiza o binário `fake-acp` compilado, compilando-o se não existe ou se
/// o código-fonte é mais novo (um binário velho seria usado em silêncio).
pub fn fake_acp_path() -> PathBuf {
    test_binary("fake-acp")
}

/// Localiza o `fake-mcp` (servidor MCP por stdio para testes).
pub fn fake_mcp_path() -> PathBuf {
    test_binary("fake-mcp")
}

fn test_binary(bin: &str) -> PathBuf {
    let exe_name = format!("{bin}{}", std::env::consts::EXE_SUFFIX);
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source = manifest_dir
        .join("src")
        .join("bin")
        .join(format!("{bin}.rs"));
    let fresh = |bin: &Path| match (modified(bin), modified(&source)) {
        (Some(bin), Some(src)) => bin >= src,
        (Some(_), None) => true,
        _ => false,
    };

    if let Ok(current) = std::env::current_exe()
        && let Some(dir) = current.parent()
    {
        let direct = dir.join(&exe_name);
        if fresh(&direct) {
            return direct;
        }
        if let Some(parent) = dir.parent() {
            let sibling = parent.join(&exe_name);
            if fresh(&sibling) {
                return sibling;
            }
        }
    }

    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .map(PathBuf::from)
        .unwrap_or(manifest_dir);
    let candidate = workspace_root.join("target").join("debug").join(&exe_name);
    if !fresh(&candidate) {
        let _ = Command::new("cargo")
            .args(["build", "-p", "ultron-testkit", "--bin", bin])
            .current_dir(&workspace_root)
            .status();
    }
    candidate
}
