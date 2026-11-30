//! Gravação e replay determinístico de procedimentos (TDD.md, Fase 7).
//!
//! A gravação gera um artefato revisável em `Inbox/` (nunca ativado sozinho);
//! o replay reproduz exatamente as mesmas chamadas e aborta imediatamente se
//! qualquer passo divergir.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ultron_memory::{InboxProposal, VaultWriter};
use uuid::Uuid;

use crate::error::DesktopError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcedureStep {
    pub tool: String,
    pub input: Value,
    pub expected_output: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedProcedure {
    pub slug: String,
    pub title: String,
    pub project: Option<String>,
    pub origin: String,
    pub session_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub steps: Vec<ProcedureStep>,
}

impl RecordedProcedure {
    /// Salva o procedimento gravado como proposta em `Inbox/<slug>.md`.
    pub fn save_to_inbox(&self, writer: &VaultWriter) -> Result<PathBuf, DesktopError> {
        let steps_json =
            serde_json::to_string_pretty(&self.steps).unwrap_or_else(|_| "[]".to_owned());
        let body = format!(
            "Procedimento gravado ({} passos).\n\n```json\n{}\n```",
            self.steps.len(),
            steps_json
        );
        let path = writer.propose_to_inbox(&InboxProposal {
            slug: self.slug.clone(),
            title: self.title.clone(),
            project: self.project.clone(),
            origin: self.origin.clone(),
            session_id: self.session_id,
            created_at: self.created_at,
            body,
        })?;
        Ok(path)
    }
}

/// Gravador de passos observados durante uma execução bem-sucedida.
#[derive(Debug, Default)]
pub struct ProcedureRecorder {
    steps: Vec<ProcedureStep>,
}

impl ProcedureRecorder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record(&mut self, tool: impl Into<String>, input: Value, output: impl Into<String>) {
        self.steps.push(ProcedureStep {
            tool: tool.into(),
            input,
            expected_output: output.into(),
        });
    }

    pub fn finish(
        self,
        slug: impl Into<String>,
        title: impl Into<String>,
        project: Option<String>,
        origin: impl Into<String>,
        session_id: Uuid,
        created_at: DateTime<Utc>,
    ) -> RecordedProcedure {
        RecordedProcedure {
            slug: slug.into(),
            title: title.into(),
            project,
            origin: origin.into(),
            session_id,
            created_at,
            steps: self.steps,
        }
    }
}

/// Executa o replay determinístico de um procedimento gravado.
///
/// Aborta imediatamente com `DesktopError::ReplayDivergence` se a saída de
/// qualquer passo divergir da saída esperada.
pub fn replay_procedure<F>(
    procedure: &RecordedProcedure,
    mut executor: F,
) -> Result<Vec<(String, Value)>, DesktopError>
where
    F: FnMut(&str, &Value) -> Result<String, DesktopError>,
{
    let mut executed = Vec::with_capacity(procedure.steps.len());
    for (idx, step) in procedure.steps.iter().enumerate() {
        let actual = executor(&step.tool, &step.input)?;
        if actual != step.expected_output {
            return Err(DesktopError::ReplayDivergence {
                step_index: idx,
                expected: step.expected_output.clone(),
                actual,
            });
        }
        executed.push((step.tool.clone(), step.input.clone()));
    }
    Ok(executed)
}
