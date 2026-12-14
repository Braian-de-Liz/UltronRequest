//! `ApprovalGate` ligada à interface: o turno espera aqui até o humano
//! clicar em aprovar ou negar no modal.
//!
//! **Aprovação com prazo**: o humano pode aprovar uma ferramenta por um
//! tempo (`GRANT_MINUTES`) naquela conversa; as chamadas seguintes passam
//! sem perguntar até o prazo acabar ou ele revogar. Só vale para
//! ferramentas marcadas como concedíveis (`set_grantable`): nunca para as de
//! efeito externo (enviar, clicar em outra janela, desligar, MCPs externos)
//! nem para o terminal. Uma chamada pode restringir o prazo a uma chave
//! (`grant_key`: a mesma janela, o mesmo programa) ou recusá-lo
//! (`grant_blocked`: digitar em terminal, app sensível), conforme o
//! classificador de entradas (`input_policy`).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use chrono::{DateTime, Duration as ChronoDuration, Utc};

use async_trait::async_trait;
use tokio::sync::oneshot;
use ultron_core::{ApprovalGate, ApprovalRequest, ApprovalResponse};
use uuid::Uuid;

/// Quanto dura uma aprovação com prazo.
pub const GRANT_MINUTES: i64 = 15;
/// Limite de prazo pedido pela interface.
const MAX_GRANT_MINUTES: i64 = 60;

/// Aprovação com prazo em vigor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub session_id: Uuid,
    pub provider_id: String,
    pub tool: String,
    /// Só cobre chamadas com esta mesma chave (janela, programa).
    pub key: Option<String>,
    pub until: DateTime<Utc>,
}

#[derive(Debug, Default)]
pub struct UiApprovalGate {
    pending: Mutex<HashMap<Uuid, (ApprovalRequest, oneshot::Sender<ApprovalResponse>)>>,
    grantable: Mutex<HashSet<String>>,
    grants: Mutex<Vec<Grant>>,
}

impl UiApprovalGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pedidos aguardando decisão, do mais antigo ao mais novo.
    pub fn pending(&self) -> Vec<ApprovalRequest> {
        let mut out: Vec<ApprovalRequest> = self
            .lock()
            .values()
            .map(|(request, _)| request.clone())
            .collect();
        out.sort_by_key(|r| r.approval_id);
        out
    }

    /// Ferramentas que aceitam aprovação com prazo (substitui a lista).
    pub fn set_grantable(&self, tools: impl IntoIterator<Item = String>) {
        *self.grantable.lock().unwrap_or_else(|e| e.into_inner()) = tools.into_iter().collect();
    }

    pub fn is_grantable(&self, tool: &str) -> bool {
        self.grantable
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(tool)
    }

    fn lock_grants(&self) -> std::sync::MutexGuard<'_, Vec<Grant>> {
        let mut grants = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        let now = Utc::now();
        grants.retain(|g| g.until > now);
        grants
    }

    /// Aprovações com prazo em vigor.
    pub fn grants(&self) -> Vec<Grant> {
        self.lock_grants().clone()
    }

    /// Revoga todas as aprovações com prazo.
    pub fn revoke_grants(&self) {
        self.lock_grants().clear();
    }

    /// Nega todos os pedidos pendentes (parada de emergência). Devolve quantos
    /// estavam esperando.
    pub fn deny_all(&self) -> usize {
        let drained: Vec<_> = self.lock().drain().collect();
        let count = drained.len();
        for (_, (_, tx)) in drained {
            let _ = tx.send(ApprovalResponse::Denied);
        }
        count
    }

    /// Resolve um pedido. Devolve `false` se ele não existe (já resolvido,
    /// expirado ou id errado): nada é aprovado por engano.
    pub fn resolve(&self, approval_id: Uuid, approved: bool) -> bool {
        self.resolve_for(approval_id, approved, None)
    }

    /// Como `resolve`; aprovado com `minutes`, a ferramenta fica aprovada
    /// nesta conversa por esse tempo, se ela aceitar prazo.
    pub fn resolve_for(&self, approval_id: Uuid, approved: bool, minutes: Option<i64>) -> bool {
        let Some((request, tx)) = self.lock().remove(&approval_id) else {
            return false;
        };
        if approved
            && let Some(minutes) = minutes
            && minutes > 0
            && self.grantable(&request)
        {
            let until = Utc::now() + ChronoDuration::minutes(minutes.min(MAX_GRANT_MINUTES));
            let mut grants = self.lock_grants();
            grants.retain(|g| {
                !(g.session_id == request.session_id
                    && g.tool == request.tool
                    && g.key == request.grant_key)
            });
            grants.push(Grant {
                session_id: request.session_id,
                provider_id: request.provider_id.clone(),
                tool: request.tool.clone(),
                key: request.grant_key.clone(),
                until,
            });
        }
        let response = if approved {
            ApprovalResponse::Approved
        } else {
            ApprovalResponse::Denied
        };
        tx.send(response).is_ok()
    }

    fn lock(
        &self,
    ) -> std::sync::MutexGuard<
        '_,
        HashMap<Uuid, (ApprovalRequest, oneshot::Sender<ApprovalResponse>)>,
    > {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Remove o pedido quando o turno desiste (prazo, cancelamento).
struct Cleanup<'a> {
    gate: &'a UiApprovalGate,
    id: Uuid,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        self.gate.lock().remove(&self.id);
    }
}

#[async_trait]
impl ApprovalGate for UiApprovalGate {
    async fn request(&self, request: ApprovalRequest) -> ApprovalResponse {
        let id = request.approval_id;
        let (tx, rx) = oneshot::channel();
        self.lock().insert(id, (request, tx));
        let _cleanup = Cleanup { gate: self, id };
        rx.await.unwrap_or(ApprovalResponse::Denied)
    }

    fn standing_approval(&self, request: &ApprovalRequest) -> bool {
        // Confere de novo se a chamada aceita prazo: a lista pode ter
        // mudado depois da concessão, e o classificador pode tê-la recusado.
        self.grantable(request)
            && self.lock_grants().iter().any(|g| {
                g.session_id == request.session_id
                    && g.tool == request.tool
                    && g.key == request.grant_key
            })
    }

    fn grantable(&self, request: &ApprovalRequest) -> bool {
        self.is_grantable(&request.tool) && !request.grant_blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn req(n: u128) -> ApprovalRequest {
        ApprovalRequest {
            approval_id: Uuid::from_u128(n),
            session_id: Uuid::from_u128(99),
            provider_id: "p".into(),
            tool: "write_file".into(),
            input: json!({}),
            call_hash: "h".into(),
            reason: "r".into(),
            target: None,
            grant_key: None,
            grant_blocked: false,
        }
    }

    #[tokio::test]
    async fn deny_all_denies_every_pending_request_and_forgets_them() {
        let gate = Arc::new(UiApprovalGate::new());
        let (g1, g2) = (gate.clone(), gate.clone());
        let t1 = tokio::spawn(async move { g1.request(req(1)).await });
        let t2 = tokio::spawn(async move { g2.request(req(2)).await });
        while gate.pending().len() < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(gate.deny_all(), 2);
        assert_eq!(t1.await.unwrap(), ApprovalResponse::Denied);
        assert_eq!(t2.await.unwrap(), ApprovalResponse::Denied);
        assert!(gate.pending().is_empty());
        assert_eq!(gate.deny_all(), 0, "sem pendentes não há o que negar");
    }

    #[tokio::test]
    async fn waits_for_the_click_and_forgets_after() {
        let gate = Arc::new(UiApprovalGate::new());
        let g = gate.clone();
        let task = tokio::spawn(async move { g.request(req(1)).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(
            !gate.resolve(Uuid::from_u128(2), true),
            "id errado não aprova"
        );
        assert!(gate.resolve(Uuid::from_u128(1), true));
        assert_eq!(task.await.unwrap(), ApprovalResponse::Approved);
        assert!(gate.pending().is_empty());
        assert!(
            !gate.resolve(Uuid::from_u128(1), true),
            "não resolve duas vezes"
        );
    }

    #[tokio::test]
    async fn timed_grant_covers_the_same_tool_in_the_same_conversation_only() {
        let gate = Arc::new(UiApprovalGate::new());
        gate.set_grantable([String::from("write_file")]);
        let g = gate.clone();
        let task = tokio::spawn(async move { g.request(req(1)).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(gate.resolve_for(Uuid::from_u128(1), true, Some(GRANT_MINUTES)));
        assert_eq!(task.await.unwrap(), ApprovalResponse::Approved);
        assert!(gate.standing_approval(&req(2)));
        let mut other_session = req(3);
        other_session.session_id = Uuid::from_u128(7);
        assert!(!gate.standing_approval(&other_session));
        let mut other_tool = req(4);
        other_tool.tool = "type_text".into();
        assert!(!gate.standing_approval(&other_tool));
        gate.revoke_grants();
        assert!(!gate.standing_approval(&req(5)));
    }

    #[tokio::test]
    async fn tools_without_grant_never_get_one() {
        let gate = Arc::new(UiApprovalGate::new());
        let g = gate.clone();
        let task = tokio::spawn(async move { g.request(req(1)).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(gate.resolve_for(Uuid::from_u128(1), true, Some(GRANT_MINUTES)));
        assert_eq!(task.await.unwrap(), ApprovalResponse::Approved);
        assert!(gate.grants().is_empty());
        assert!(!gate.standing_approval(&req(2)));
    }

    #[tokio::test]
    async fn keyed_grant_covers_only_the_same_key_and_blocked_calls_never_get_one() {
        let gate = Arc::new(UiApprovalGate::new());
        gate.set_grantable([String::from("press_keys")]);
        let keyed = |n: u128, key: Option<&str>| {
            let mut r = req(n);
            r.tool = "press_keys".into();
            r.grant_key = key.map(str::to_owned);
            r
        };

        // Aprovada por prazo na janela 0x1.
        let g = gate.clone();
        let first = keyed(1, Some("window:0x1"));
        let task = tokio::spawn(async move { g.request(first).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        assert!(gate.resolve_for(Uuid::from_u128(1), true, Some(GRANT_MINUTES)));
        task.await.unwrap();
        assert_eq!(gate.grants()[0].key.as_deref(), Some("window:0x1"));
        assert!(gate.standing_approval(&keyed(2, Some("window:0x1"))));
        assert!(!gate.standing_approval(&keyed(3, Some("window:0x2"))));
        assert!(!gate.standing_approval(&keyed(4, None)));

        // Terminal: nem oferece prazo, nem aproveita um existente.
        let mut blocked = keyed(5, Some("window:0x1"));
        blocked.grant_blocked = true;
        assert!(!gate.grantable(&blocked));
        assert!(!gate.standing_approval(&blocked));
        let g = gate.clone();
        let pending = blocked.clone();
        let task = tokio::spawn(async move { g.request(pending).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        gate.revoke_grants();
        assert!(gate.resolve_for(Uuid::from_u128(5), true, Some(GRANT_MINUTES)));
        task.await.unwrap();
        assert!(gate.grants().is_empty(), "chamada bloqueada não vira prazo");
    }

    #[tokio::test]
    async fn abandoned_request_is_removed() {
        let gate = Arc::new(UiApprovalGate::new());
        let g = gate.clone();
        let task = tokio::spawn(async move { g.request(req(3)).await });
        while gate.pending().is_empty() {
            tokio::task::yield_now().await;
        }
        task.abort();
        let _ = task.await;
        assert!(gate.pending().is_empty());
    }
}
