use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::request::PolicyRequest;

/// Aprovação concedida para uma chamada exata (TDD.md, invariantes 3 e 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    pub id: Uuid,
    pub session_id: Uuid,
    pub call_hash: String,
    pub granted_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalGrant {
    pub id: Uuid,
    pub call_hash: String,
    pub expires_at: DateTime<Utc>,
}

/// Aprovações em memória. O Core é o dono desta coleção; nenhuma ferramenta
/// tem acesso a ela.
#[derive(Debug, Default)]
pub struct ApprovalStore {
    approvals: Vec<Approval>,
}

impl ApprovalStore {
    pub fn grant(
        &mut self,
        request: &PolicyRequest,
        id: Uuid,
        now: DateTime<Utc>,
        ttl: chrono::Duration,
    ) -> ApprovalGrant {
        let call_hash = request.call_hash();
        let expires_at = now + ttl;
        self.approvals.push(Approval {
            id,
            session_id: request.session_id(),
            call_hash: call_hash.clone(),
            granted_at: now,
            expires_at,
            used: false,
        });
        ApprovalGrant {
            id,
            call_hash,
            expires_at,
        }
    }

    /// Consome a aprovação se, e somente se, ela for da mesma sessão, da mesma
    /// chamada, ainda não tiver sido usada e não tiver expirado.
    pub fn consume(&mut self, request: &PolicyRequest, now: DateTime<Utc>) -> Option<Uuid> {
        let call_hash = request.call_hash();
        let approval = self.approvals.iter_mut().find(|approval| {
            !approval.used
                && approval.session_id == request.session_id()
                && approval.call_hash == call_hash
                && approval.expires_at > now
        })?;
        approval.used = true;
        Some(approval.id)
    }

    pub fn len(&self) -> usize {
        self.approvals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.approvals.is_empty()
    }
}
