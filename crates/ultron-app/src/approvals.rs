//! `ApprovalGate` ligada à interface: o turno espera aqui até o humano
//! clicar em aprovar ou negar no modal.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio::sync::oneshot;
use ultron_core::{ApprovalGate, ApprovalRequest, ApprovalResponse};
use uuid::Uuid;

#[derive(Debug, Default)]
pub struct UiApprovalGate {
    pending: Mutex<HashMap<Uuid, (ApprovalRequest, oneshot::Sender<ApprovalResponse>)>>,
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

    /// Resolve um pedido. Devolve `false` se ele não existe (já resolvido,
    /// expirado ou id errado): nada é aprovado por engano.
    pub fn resolve(&self, approval_id: Uuid, approved: bool) -> bool {
        let Some((_, tx)) = self.lock().remove(&approval_id) else {
            return false;
        };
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
        }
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
