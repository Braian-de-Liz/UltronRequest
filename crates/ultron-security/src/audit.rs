use std::io::Write;
use std::path::Path;

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDecision {
    Allow,
    RequireApproval,
    Deny,
}

/// Registro de auditoria. Não contém a entrada da ferramenta: só identidade,
/// hash da chamada e decisão (invariante 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuditEntry {
    pub at: DateTime<Utc>,
    pub session_id: Uuid,
    pub provider_id: String,
    pub project: String,
    pub tool: String,
    pub call_hash: String,
    pub decision: AuditDecision,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_id: Option<Uuid>,
    /// Programa e título da janela de uma entrada simulada (digitar, teclar,
    /// clicar). Vem do sistema, não da entrada do agente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("falha ao gravar auditoria: {0}")]
pub struct AuditError(String);

impl AuditError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Destino da auditoria. A falha de `record` impede a execução (invariante 9).
pub trait AuditSink: Send {
    fn record(&mut self, entry: &AuditEntry) -> Result<(), AuditError>;
}

/// Uma linha JSON por decisão, com `flush` antes de devolver o controle.
pub struct JsonlAudit<W: Write> {
    writer: W,
}

impl<W: Write> JsonlAudit<W> {
    pub fn new(writer: W) -> Self {
        Self { writer }
    }
}

impl JsonlAudit<std::fs::File> {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        Ok(Self::new(file))
    }
}

impl<W: Write + Send> AuditSink for JsonlAudit<W> {
    fn record(&mut self, entry: &AuditEntry) -> Result<(), AuditError> {
        let line = serde_json::to_string(entry).map_err(|err| AuditError::new(err.to_string()))?;
        self.writer
            .write_all(line.as_bytes())
            .and_then(|()| self.writer.write_all(b"\n"))
            .and_then(|()| self.writer.flush())
            .map_err(|err| AuditError::new(err.to_string()))
    }
}
