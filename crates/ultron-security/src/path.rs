//! Normalização de caminhos antes da decisão (TDD.md, invariante 7).
//!
//! A decisão sempre vale para o caminho resolvido. Caminhos que não podem ser
//! resolvidos dentro da raiz permitida são rejeitados, não "corrigidos".

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("caminho vazio")]
    Empty,
    #[error("caminho contém NUL")]
    Nul,
    #[error("caminho UNC não é suportado")]
    Unc,
    #[error("caminho relativo a volume não é suportado")]
    DriveRelative,
    #[error("caminho escapa da raiz permitida")]
    OutsideRoot,
    #[error("pasta protegida (segredos ou dados do Ultron)")]
    Blocked,
    #[error("nome reservado do Windows: {0}")]
    Reserved(String),
    #[error("caminho não pôde ser resolvido")]
    Unresolvable,
}

/// Onde as ferramentas podem mexer em arquivos: dentro de alguma das
/// `roots` e fora de todas as `blocked` (segredos, dados do próprio Ultron).
/// Vazio = só a pasta de trabalho de cada chamada (comportamento antigo).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileScope {
    pub roots: Vec<PathBuf>,
    pub blocked: Vec<PathBuf>,
}

impl FileScope {
    /// Canoniza as pastas (as que existem), para comparar com caminhos reais.
    pub fn new(
        roots: impl IntoIterator<Item = PathBuf>,
        blocked: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        let canonical = |p: PathBuf| match std::fs::canonicalize(&p) {
            Ok(real) => strip_verbatim(&real),
            Err(_) => p,
        };
        let mut roots: Vec<PathBuf> = roots.into_iter().map(canonical).collect();
        roots.dedup();
        Self {
            roots,
            blocked: blocked.into_iter().map(canonical).collect(),
        }
    }

    /// `Ok` se o caminho (absoluto, normalizado) está liberado.
    pub fn check(&self, path: &Path) -> Result<(), PathError> {
        if !self.roots.iter().any(|root| is_within(root, path)) {
            return Err(PathError::OutsideRoot);
        }
        if self.blocked.iter().any(|blocked| is_within(blocked, path)) {
            return Err(PathError::Blocked);
        }
        Ok(())
    }
}

/// Escopo compartilhado e trocável em tempo de execução (adicionar uma pasta
/// nas Configurações vale na hora para todos que usam o mesmo handle).
#[derive(Debug, Clone, Default)]
pub struct ScopeHandle(Arc<RwLock<FileScope>>);

impl ScopeHandle {
    pub fn new(scope: FileScope) -> Self {
        Self(Arc::new(RwLock::new(scope)))
    }

    pub fn get(&self) -> FileScope {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, scope: FileScope) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = scope;
    }
}

/// Resolve `raw` contra `root` e garante que o resultado fica dentro dela.
///
/// `root` deve ser absoluta e canônica. A função é lexical, exceto quando o
/// caminho já existe: aí `canonicalize` resolve links simbólicos e a contenção
/// é verificada de novo sobre o caminho real.
pub fn normalize_under(root: &Path, raw: &str) -> Result<PathBuf, PathError> {
    normalize_with(root, raw, |path| {
        if is_within(root, path) {
            Ok(())
        } else {
            Err(PathError::OutsideRoot)
        }
    })
}

/// Como [`normalize_under`], mas o caminho pode estar em qualquer pasta do
/// escopo (e nunca numa protegida). Relativos partem de `work`. Escopo vazio
/// vale como "só `work`".
pub fn normalize_in(work: &Path, scope: &FileScope, raw: &str) -> Result<PathBuf, PathError> {
    if scope.roots.is_empty() {
        return normalize_under(work, raw);
    }
    normalize_with(work, raw, |path| scope.check(path))
}

fn normalize_with(
    root: &Path,
    raw: &str,
    allowed: impl Fn(&Path) -> Result<(), PathError>,
) -> Result<PathBuf, PathError> {
    if raw.is_empty() {
        return Err(PathError::Empty);
    }
    if raw.contains('\0') {
        return Err(PathError::Nul);
    }

    let unified = raw.replace('\\', "/");
    let stripped = unified
        .strip_prefix("//?/")
        .or_else(|| unified.strip_prefix("//./"))
        .unwrap_or(&unified);
    if stripped.starts_with("//") {
        return Err(PathError::Unc);
    }

    let candidate = if is_absolute_like(stripped)? {
        PathBuf::from(stripped)
    } else {
        root.join(stripped)
    };
    let normalized = lexical(&candidate)?;
    allowed(&normalized)?;

    match std::fs::canonicalize(&normalized) {
        Ok(real) => {
            // Link simbólico: a regra vale para onde ele aponta de verdade.
            let real = strip_verbatim(&real);
            allowed(&real)?;
            Ok(real)
        }
        Err(_) if normalized.exists() => Err(PathError::Unresolvable),
        Err(_) => Ok(normalized),
    }
}

/// Remove o prefixo `\\?\` que `canonicalize` acrescenta no Windows.
pub fn strip_verbatim(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_owned(),
    }
}

fn is_absolute_like(path: &str) -> Result<bool, PathError> {
    if path.starts_with('/') {
        return Ok(true);
    }
    if cfg!(windows) {
        let bytes = path.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            if bytes.len() == 2 || bytes[2] != b'/' {
                return Err(PathError::DriveRelative);
            }
            return Ok(true);
        }
    }
    Ok(false)
}

fn lexical(path: &Path) -> Result<PathBuf, PathError> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return Err(PathError::OutsideRoot);
                }
            }
            Component::Normal(part) => {
                let text = part.to_string_lossy();
                if is_reserved(&text) {
                    return Err(PathError::Reserved(text.into_owned()));
                }
                out.push(part);
            }
        }
    }
    Ok(out)
}

/// `path` está contida em `root`? No Windows a comparação ignora maiúsculas,
/// porque o sistema de arquivos também ignora.
pub fn is_within(root: &Path, path: &Path) -> bool {
    let mut root_components = root.components();
    for component in path.components() {
        match root_components.next() {
            Some(expected) if component_eq(expected, component) => {}
            Some(_) => return false,
            None => return true,
        }
    }
    root_components.next().is_none()
}

fn component_eq(a: Component<'_>, b: Component<'_>) -> bool {
    if cfg!(windows) {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    } else {
        a == b
    }
}

/// Nomes de dispositivo do Windows, com ou sem extensão (`CON`, `con.txt`).
fn is_reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches(' ')
        .to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    let bytes = stem.as_bytes();
    bytes.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && bytes[3].is_ascii_digit()
        && bytes[3] != b'0'
}
