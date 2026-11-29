use ultron_providers::ProviderError;
use uuid::Uuid;

use crate::InvalidTransition;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error(transparent)]
    Store(#[from] ultron_storage::StoreError),

    #[error("sessão {0} não encontrada")]
    SessionNotFound(Uuid),

    #[error("sessão {0} está encerrada")]
    SessionClosed(Uuid),

    #[error(transparent)]
    InvalidTransition(#[from] InvalidTransition),

    #[error("provedor {0} não registrado")]
    ProviderNotFound(String),

    #[error("provedor {provider}: {source}")]
    Provider {
        provider: String,
        #[source]
        source: ProviderError,
    },

    #[error("o agente {provider} encerrou no meio do turno da sessão {session_id}")]
    AgentDied { session_id: Uuid, provider: String },

    #[error("o agente reportou falha no turno: {0}")]
    AgentTurnFailed(String),

    #[error("o turno da sessão {0} foi cancelado")]
    TurnCancelled(Uuid),

    #[error("dado inválido: {0}")]
    InvalidData(String),

    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}
