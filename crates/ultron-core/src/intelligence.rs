//! Inteligência avançada — Fase 10 (FR-018, FR-019, FR-020).
//!
//! - **Coordenação multiagente (FR-018):** delegação com escopo e permissões
//!   explícitas; o agente delegado *nunca* herda permissões do Ultron; o
//!   resultado é verificado antes de ser liberado para consolidação.
//! - **Generalização de procedimentos (FR-019):** extrai templates parametrizados
//!   a partir de execuções repetidas, sempre no estado `Proposed` (nunca ativado
//!   automaticamente).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ultron_providers::{AgentEvent, AgentMessage, AgentProvider, ProviderError, SessionConfig};
use ultron_security::{AutonomyProfile, ConfigError, PolicyConfig, ToolRule};
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum DelegationError {
    #[error("política delegada inválida: {0}")]
    InvalidPolicy(#[from] ConfigError),
    #[error("erro do provedor delegado: {0}")]
    Provider(#[from] ProviderError),
    #[error("delegação falhou no agente: {0}")]
    AgentFailed(String),
    #[error("delegação cancelada")]
    Cancelled,
    #[error("verificação do resultado falhou: {0}")]
    VerificationFailed(String),
}

/// Especificação explícita de uma tarefa delegada a outro agente (FR-018).
///
/// O agente delegado recebe *exclusivamente* `profile` e `allowed_tools`
/// declarados aqui — nunca herda as regras nem o perfil do Ultron.
#[derive(Debug, Clone)]
pub struct DelegationSpec {
    pub ultron_session_id: Uuid,
    pub project: String,
    pub working_dir: Option<PathBuf>,
    pub prompt: String,
    pub profile: AutonomyProfile,
    pub allowed_tools: Vec<ToolRule>,
}

impl DelegationSpec {
    /// Constrói a política isolada do agente delegado, sem herdar nada do Core.
    pub fn isolated_policy(&self) -> Result<PolicyConfig, DelegationError> {
        let cfg = PolicyConfig {
            profile: self.profile,
            rules: self.allowed_tools.clone(),
        };
        cfg.validate()?;
        Ok(cfg)
    }
}

/// Resultado bruto retornado pelo agente delegado, ainda não verificado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationOutcome {
    pub provider_id: String,
    pub agent_session_id: String,
    pub project: String,
    pub output_text: String,
    pub tools_observed: Vec<String>,
}

/// Resultado que passou pela verificação e está apto para consolidação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedDelegation {
    pub outcome: DelegationOutcome,
    pub verification_notes: String,
}

/// Coordenador multiagente: executa delegações isoladas e exige verificação
/// antes de liberar o resultado para consolidação em memória/Inbox.
#[derive(Debug, Default)]
pub struct MultiAgentCoordinator;

impl MultiAgentCoordinator {
    pub fn new() -> Self {
        Self
    }

    /// Executa a delegação em `provider` com escopo explícito e política isolada.
    pub async fn delegate(
        &self,
        provider: &Arc<dyn AgentProvider>,
        spec: &DelegationSpec,
    ) -> Result<(DelegationOutcome, PolicyConfig), DelegationError> {
        let isolated = spec.isolated_policy()?;
        provider.initialize().await?;

        let mut session = provider
            .create_session(SessionConfig {
                ultron_session_id: spec.ultron_session_id,
                working_dir: spec.working_dir.clone(),
            })
            .await?;

        provider
            .send_message(
                &session.session_id,
                AgentMessage {
                    text: spec.prompt.clone(),
                },
            )
            .await?;

        let mut output_text = String::new();
        let mut tools_observed = Vec::new();
        let mut completed = false;

        while let Some(event) = session.events.recv().await {
            match event {
                AgentEvent::TextDelta { text } => output_text.push_str(&text),
                AgentEvent::ToolStarted { name, .. } => tools_observed.push(name),
                AgentEvent::ToolCompleted { .. } => {}
                AgentEvent::TurnCompleted => {
                    completed = true;
                    break;
                }
                AgentEvent::Cancelled => return Err(DelegationError::Cancelled),
                AgentEvent::Failed { message } => {
                    return Err(DelegationError::AgentFailed(message));
                }
            }
        }

        if !completed {
            return Err(DelegationError::AgentFailed(
                "stream encerrado sem TurnCompleted".to_owned(),
            ));
        }

        Ok((
            DelegationOutcome {
                provider_id: provider.id().to_owned(),
                agent_session_id: session.session_id,
                project: spec.project.clone(),
                output_text,
                tools_observed,
            },
            isolated,
        ))
    }

    /// Verifica o resultado delegado antes de permitir consolidação (FR-018).
    ///
    /// Rejeita saídas vazias, ferramentas observadas fora do escopo delegado e
    /// falhas do predicado de verificação específico da tarefa.
    pub fn verify_before_consolidation<F>(
        &self,
        outcome: DelegationOutcome,
        isolated_policy: &PolicyConfig,
        verifier: F,
    ) -> Result<VerifiedDelegation, DelegationError>
    where
        F: FnOnce(&DelegationOutcome) -> Result<String, String>,
    {
        if outcome.output_text.trim().is_empty() {
            return Err(DelegationError::VerificationFailed(
                "saída do agente delegado está vazia".to_owned(),
            ));
        }

        for tool in &outcome.tools_observed {
            if isolated_policy.rule(tool).is_none() {
                return Err(DelegationError::VerificationFailed(format!(
                    "agente utilizou ferramenta fora do escopo delegado: {tool}"
                )));
            }
        }

        let notes = verifier(&outcome).map_err(DelegationError::VerificationFailed)?;
        Ok(VerifiedDelegation {
            outcome,
            verification_notes: notes,
        })
    }
}

/// Estado de ativação de um procedimento generalizado (FR-019).
///
/// Um procedimento gerado pelo Ultron nasce sempre em `Proposed` e nunca é
/// ativado sozinho sem aprovação/movimentação explícita do usuário.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcedureActivationState {
    Proposed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedStep {
    pub tool: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralizedStep {
    pub tool: String,
    pub input_template: Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralizedProcedure {
    pub name: String,
    pub state: ProcedureActivationState,
    pub parameters: Vec<String>,
    pub steps: Vec<GeneralizedStep>,
}

/// Generaliza um procedimento a partir de duas ou mais execuções gravadas
/// com a mesma sequência de ferramentas (FR-019).
///
/// Campos de entrada que variam entre execuções viram placeholders `{{param_N}}`.
/// O procedimento retornado nasce sempre com `state = Proposed` (nunca ativo).
pub fn generalize_procedures(
    name: impl Into<String>,
    runs: &[Vec<RecordedStep>],
) -> Option<GeneralizedProcedure> {
    if runs.len() < 2 {
        return None;
    }
    let first = &runs[0];
    if first.is_empty() {
        return None;
    }
    // Todas as execuções devem ter o mesmo tamanho e a mesma sequência de tools.
    if !runs.iter().all(|r| {
        r.len() == first.len() && r.iter().zip(first.iter()).all(|(a, b)| a.tool == b.tool)
    }) {
        return None;
    }

    let mut parameters = Vec::new();
    let mut param_counter = 1usize;
    let mut steps = Vec::with_capacity(first.len());

    for (step_idx, base_step) in first.iter().enumerate() {
        let template = match &base_step.input {
            Value::Object(base_obj) => {
                let mut out_map = Map::new();
                for (key, base_val) in base_obj {
                    let all_equal = runs.iter().skip(1).all(|run| {
                        run[step_idx].input.as_object().and_then(|o| o.get(key)) == Some(base_val)
                    });
                    if all_equal {
                        out_map.insert(key.clone(), base_val.clone());
                    } else {
                        let param_name = format!("{key}_{param_counter}");
                        param_counter += 1;
                        parameters.push(param_name.clone());
                        out_map.insert(key.clone(), Value::String(format!("{{{{{param_name}}}}}")));
                    }
                }
                Value::Object(out_map)
            }
            other => {
                let all_equal = runs.iter().skip(1).all(|run| &run[step_idx].input == other);
                if all_equal {
                    other.clone()
                } else {
                    let param_name = format!("arg_{param_counter}");
                    param_counter += 1;
                    parameters.push(param_name.clone());
                    Value::String(format!("{{{{{param_name}}}}}"))
                }
            }
        };

        steps.push(GeneralizedStep {
            tool: base_step.tool.clone(),
            input_template: template,
        });
    }

    Some(GeneralizedProcedure {
        name: name.into(),
        state: ProcedureActivationState::Proposed,
        parameters,
        steps,
    })
}

/// Formata um procedimento generalizado em Markdown pronto para proposta em `Inbox/`.
pub fn render_procedure_proposal(proc_def: &GeneralizedProcedure) -> String {
    let mut meta = BTreeMap::new();
    meta.insert("state", "proposed");
    let steps_json =
        serde_json::to_string_pretty(&proc_def.steps).unwrap_or_else(|_| "[]".to_owned());
    format!(
        "# Proposta de Procedimento: {}\n\n- Estado: `{}` (requer revisão humana antes de ativar)\n- Parâmetros: `{}`\n\n```json\n{}\n```\n",
        proc_def.name,
        meta.get("state").copied().unwrap_or("proposed"),
        proc_def.parameters.join(", "),
        steps_json
    )
}
