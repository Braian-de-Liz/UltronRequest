//! Onde o Ultron pode mexer em arquivos.
//!
//! Toda a pasta pessoal do usuário mais as pastas extras que ele liberar
//! (outro disco, uma pasta de trabalho fora da pessoal). Dentro disso, as
//! pastas de segredos e os dados do próprio Ultron ficam sempre protegidos:
//! chaves SSH, credenciais de nuvem, perfis de navegador (senhas e cookies),
//! configurações de agentes que controlam permissões e a política/auditoria
//! do Ultron. Escrever continua pedindo aprovação em qualquer pasta.

use std::path::{Path, PathBuf};

use ultron_security::FileScope;

/// Arquivo com o escopo atual, relido pelo `ultron-hook` a cada chamada.
pub const SCOPE_FILE: &str = "file-scope.json";

/// Pastas e arquivos protegidos, relativos à pasta pessoal. A lista vale em
/// todos os sistemas (um caminho que não existe não atrapalha).
pub const PROTECTED_IN_HOME: &[&str] = &[
    // Chaves e credenciais
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".config/gcloud",
    ".config/gh",
    ".password-store",
    ".local/share/keyrings",
    ".netrc",
    ".git-credentials",
    ".npmrc",
    ".pypirc",
    ".cargo/credentials.toml",
    "AppData/Roaming/Microsoft/Credentials",
    "AppData/Local/Microsoft/Credentials",
    "AppData/Roaming/Microsoft/Protect",
    "AppData/Roaming/Microsoft/Crypto",
    "AppData/Roaming/Microsoft/SystemCertificates",
    "Library/Keychains",
    // Agentes: configuração que decide o que eles podem fazer
    ".claude",
    ".claude.json",
    ".gemini",
    ".kiro",
    ".codex",
    // Navegadores: senhas salvas, cookies e sessões
    "AppData/Local/Google/Chrome/User Data",
    "AppData/Local/Microsoft/Edge/User Data",
    "AppData/Local/BraveSoftware",
    "AppData/Roaming/Mozilla",
    "AppData/Roaming/Opera Software",
    "AppData/Local/Vivaldi",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    ".config/vivaldi",
    ".mozilla",
    "snap/firefox",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Microsoft Edge",
    "Library/Cookies",
    "Library/Safari",
];

/// Pasta pessoal do usuário.
pub fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
}

/// Escopo: pasta pessoal + pasta de trabalho (se estiver fora dela) +
/// extras que existem; protegidas as pastas de segredos e os dados do Ultron.
pub fn build_scope(
    home: Option<&Path>,
    work: &Path,
    extras: &[PathBuf],
    data_dir: &Path,
) -> FileScope {
    let mut roots: Vec<PathBuf> = home.map(Path::to_path_buf).into_iter().collect();
    roots.push(work.to_path_buf());
    roots.extend(extras.iter().filter(|p| p.is_dir()).cloned());
    let mut blocked: Vec<PathBuf> = home
        .map(|home| PROTECTED_IN_HOME.iter().map(|rel| home.join(rel)).collect())
        .unwrap_or_default();
    blocked.push(data_dir.to_path_buf());
    let mut scope = FileScope::new(roots, blocked);
    // Uma pasta dentro de outra já liberada não precisa aparecer de novo.
    let all = scope.roots.clone();
    scope.roots.retain(|root| {
        !all.iter()
            .any(|other| other != root && ultron_security::is_within(other, root))
    });
    scope
}

/// Confere uma pasta antes de liberar: precisa ser absoluta, existir e não
/// ser (nem ficar dentro de) uma pasta protegida.
pub fn validate_extra(path: &Path, scope: &FileScope) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(format!(
            "use o caminho completo da pasta (ex.: D:\\Projetos), não '{}'",
            path.display()
        ));
    }
    let real = std::fs::canonicalize(path)
        .map(|p| ultron_security::strip_verbatim(&p))
        .map_err(|e| format!("pasta '{}' não encontrada: {e}", path.display()))?;
    if !real.is_dir() {
        return Err(format!("'{}' não é uma pasta", real.display()));
    }
    if scope
        .blocked
        .iter()
        .any(|b| ultron_security::is_within(b, &real))
    {
        return Err(format!(
            "'{}' é uma pasta protegida (segredos ou dados do Ultron)",
            real.display()
        ));
    }
    Ok(real)
}

pub fn write_scope_file(path: &Path, scope: &FileScope) -> std::io::Result<()> {
    let text = serde_json::to_vec_pretty(scope).unwrap_or_default();
    // Escreve ao lado e troca de uma vez: o hook nunca lê um arquivo pela
    // metade.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pessoal_e_extras_liberados_segredos_e_dados_protegidos() {
        let dir = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(dir.path()).unwrap();
        let home = base.join("eu");
        let data = home.join("AppData/Roaming/ultron");
        let disco = base.join("D");
        for d in [&home.join(".ssh"), &data, &disco, &home.join("Projetos")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let sumiu = base.join("nao-existe");
        let scope = build_scope(
            Some(&home),
            &home.join("Projetos"),
            &[disco.clone(), sumiu],
            &data,
        );
        // A pasta de trabalho está dentro da pessoal: não se repete.
        assert_eq!(scope.roots, vec![home.clone(), disco.clone()]);
        assert!(scope.check(&home.join("Documentos/a.txt")).is_ok());
        assert!(scope.check(&disco.join("x")).is_ok());
        assert!(scope.check(&home.join(".ssh/id_rsa")).is_err());
        assert!(scope.check(&data.join("config.json")).is_err());
        assert!(scope.check(&home.join(".claude/settings.json")).is_err());
        assert!(scope.check(&base.join("outro")).is_err());

        assert!(validate_extra(Path::new("relativa"), &scope).is_err());
        assert!(validate_extra(&base.join("nao-existe"), &scope).is_err());
        assert!(validate_extra(&home.join(".ssh"), &scope).is_err());
        assert_eq!(validate_extra(&disco, &scope).unwrap(), disco);
    }

    #[test]
    fn arquivo_de_escopo_e_trocado_inteiro() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(SCOPE_FILE);
        let scope = FileScope::new([dir.path().to_path_buf()], []);
        write_scope_file(&file, &scope).unwrap();
        let back: FileScope =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(back, scope);
        assert!(!file.with_extension("json.tmp").exists());
    }
}
