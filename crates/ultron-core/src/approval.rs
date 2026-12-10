//! Porta de aprovação humana para o Native Engine (achado A5).
//!
//! Quando o `PolicyEngine` responde `RequireApproval`, o engine pausa o turno
//! e pergunta a um `ApprovalGate`. Quem implementa a porta (a interface, um
//! teste) mostra a chamada exata ao humano e devolve a resposta. A aprovação
//! só vale para aquela chamada: o engine concede pelo `PolicyEngine`, que
//! confere o hash, e decide de novo antes de executar.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Pedido de aprovação mostrado ao humano.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub approval_id: Uuid,
    pub session_id: Uuid,
    pub provider_id: String,
    pub tool: String,
    /// Entrada da ferramenta, já com segredos mascarados.
    pub input: Value,
    pub call_hash: String,
    pub reason: String,
}

/// Resposta do humano (ou ausência dela).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalResponse {
    Approved,
    Denied,
    TimedOut,
}

impl ApprovalResponse {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Denied => "denied",
            Self::TimedOut => "timed_out",
        }
    }
}

#[async_trait]
pub trait ApprovalGate: Send + Sync + std::fmt::Debug {
    /// Aguarda a decisão do humano para esta chamada.
    async fn request(&self, request: ApprovalRequest) -> ApprovalResponse;

    /// O humano já aprovou esta ferramenta por um tempo (aprovação com
    /// prazo): a chamada passa sem perguntar de novo. Padrão: nunca.
    fn standing_approval(&self, _request: &ApprovalRequest) -> bool {
        false
    }

    /// Esta ferramenta aceita aprovação com prazo (a interface oferece
    /// "aprovar por um tempo"). Padrão: não.
    fn grantable(&self, _request: &ApprovalRequest) -> bool {
        false
    }
}

/// Porta padrão: sem ninguém para perguntar, nega (fail-closed).
#[derive(Debug, Default, Clone, Copy)]
pub struct DenyAllGate;

#[async_trait]
impl ApprovalGate for DenyAllGate {
    async fn request(&self, _request: ApprovalRequest) -> ApprovalResponse {
        ApprovalResponse::Denied
    }
}
