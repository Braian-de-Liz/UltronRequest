use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::RiskLevel;
use crate::path::{FileScope, PathError, normalize_in, strip_verbatim};
use crate::redact::{redact_json, redact_text};

/// Risco mínimo que um classificador determinístico do app impõe a esta
/// chamada (ex.: digitar num terminal). Só **eleva** a regra da ferramenta;
/// nunca a rebaixa. O motivo é estático, como os da política.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Escalation {
    pub risk: RiskLevel,
    pub reason: &'static str,
}

/// Chamada bruta, como chega do agente.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub session_id: Uuid,
    pub provider_id: String,
    pub project: String,
    pub tool: String,
    pub input: Value,
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RequestError {
    #[error("entrada da ferramenta não é um objeto")]
    NotAnObject,
    #[error("campo obrigatório vazio: {0}")]
    Empty(&'static str),
    #[error("raiz do projeto inválida")]
    InvalidRoot,
    #[error(transparent)]
    Path(#[from] PathError),
}

/// Chamada validada: raiz canônica e caminhos já resolvidos. Só existe depois
/// que a normalização foi aceita, então a decisão nunca vê um caminho bruto.
#[derive(Clone)]
pub struct PolicyRequest {
    call: ToolCall,
    root: PathBuf,
    resolved_paths: Vec<PathBuf>,
    /// Alvo da ação (programa e título da janela), para a auditoria.
    target: Option<String>,
    escalation: Option<Escalation>,
}

impl PolicyRequest {
    /// Caminhos só dentro de `call.root`.
    pub fn parse(call: ToolCall) -> Result<Self, RequestError> {
        Self::parse_in(call, &FileScope::default())
    }

    /// Caminhos em qualquer pasta do escopo (relativos partem de
    /// `call.root`); pastas protegidas são recusadas.
    pub fn parse_in(call: ToolCall, scope: &FileScope) -> Result<Self, RequestError> {
        if call.provider_id.trim().is_empty() {
            return Err(RequestError::Empty("provider_id"));
        }
        if call.project.trim().is_empty() {
            return Err(RequestError::Empty("project"));
        }
        if call.tool.trim().is_empty() {
            return Err(RequestError::Empty("tool"));
        }
        if !call.input.is_object() {
            return Err(RequestError::NotAnObject);
        }

        let root = std::fs::canonicalize(&call.root).map_err(|_| RequestError::InvalidRoot)?;
        let root = strip_verbatim(&root);

        let mut raw_paths = BTreeSet::new();
        collect_paths(&call.input, &mut raw_paths);
        let resolved_paths = raw_paths
            .iter()
            .map(|raw| normalize_in(&root, scope, raw))
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            call,
            root,
            resolved_paths,
            target: None,
            escalation: None,
        })
    }

    /// Junta o que o app sabe da chamada fora da entrada do agente: o alvo
    /// (vai para a auditoria, com segredos mascarados) e um risco mínimo.
    pub fn with_context(mut self, target: Option<String>, escalation: Option<Escalation>) -> Self {
        self.target = target.map(|t| redact_text(&t));
        self.escalation = escalation;
        self
    }

    pub fn target(&self) -> Option<&str> {
        self.target.as_deref()
    }

    pub fn escalation(&self) -> Option<Escalation> {
        self.escalation
    }

    pub fn session_id(&self) -> Uuid {
        self.call.session_id
    }

    pub fn provider_id(&self) -> &str {
        &self.call.provider_id
    }

    pub fn project(&self) -> &str {
        &self.call.project
    }

    pub fn tool(&self) -> &str {
        &self.call.tool
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn resolved_paths(&self) -> &[PathBuf] {
        &self.resolved_paths
    }

    /// Vincula a aprovação aos parâmetros exatos da chamada (invariante 3).
    /// O JSON de `Value` é estável porque os objetos usam `BTreeMap`.
    pub fn call_hash(&self) -> String {
        let material = serde_json::json!({
            "session_id": self.call.session_id,
            "provider_id": self.call.provider_id,
            "project": self.call.project,
            "tool": self.call.tool,
            "input": self.call.input,
        });
        let bytes = serde_json::to_vec(&material).unwrap_or_default();
        to_hex(&Sha256::digest(bytes))
    }
}

impl fmt::Debug for PolicyRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PolicyRequest")
            .field("session_id", &self.call.session_id)
            .field("provider_id", &self.call.provider_id)
            .field("project", &self.call.project)
            .field("tool", &self.call.tool)
            .field("input", &redact_json(&self.call.input))
            .field("root", &self.root)
            .field("resolved_paths", &self.resolved_paths)
            .field("target", &self.target)
            .field("escalation", &self.escalation)
            .finish()
    }
}

const PATH_KEYS: [&str; 9] = [
    "path",
    "file_path",
    "filePath",
    "notebook_path",
    "directory",
    "dir",
    "cwd",
    "paths",
    "files",
];

fn collect_paths(value: &Value, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if PATH_KEYS.contains(&key.as_str()) {
                    match value {
                        Value::String(text) => {
                            out.insert(text.clone());
                        }
                        Value::Array(items) => {
                            for item in items {
                                if let Value::String(text) = item {
                                    out.insert(text.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                } else {
                    collect_paths(value, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_paths(item, out);
            }
        }
        _ => {}
    }
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(DIGITS[usize::from(byte >> 4)]));
        out.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    out
}
