use std::collections::HashSet;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::approval::{ApprovalGrant, ApprovalStore};
use crate::audit::{AuditDecision, AuditEntry, AuditSink};
use crate::config::{AutonomyProfile, ConfigError, PolicyConfig, RiskLevel};
use crate::request::PolicyRequest;

/// Resultado de uma decisão. Os motivos são estáticos de propósito: nada da
/// entrada do agente entra na resposta ou na auditoria.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allow {
        reason: &'static str,
    },
    RequireApproval {
        call_hash: String,
        reason: &'static str,
    },
    Deny {
        reason: &'static str,
    },
}

impl PolicyDecision {
    pub fn allow(reason: &'static str) -> Self {
        Self::Allow { reason }
    }

    pub fn deny(reason: &'static str) -> Self {
        Self::Deny { reason }
    }

    pub fn is_allowed(&self) -> bool {
        matches!(self, Self::Allow { .. })
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Self::Allow { reason }
            | Self::RequireApproval { reason, .. }
            | Self::Deny { reason } => reason,
        }
    }

    pub fn kind(&self) -> AuditDecision {
        match self {
            Self::Allow { .. } => AuditDecision::Allow,
            Self::RequireApproval { .. } => AuditDecision::RequireApproval,
            Self::Deny { .. } => AuditDecision::Deny,
        }
    }
}

/// Motor determinístico: mesma política, mesma chamada, mesma decisão.
pub struct PolicyEngine<A: AuditSink> {
    config: PolicyConfig,
    audit: A,
    approvals: ApprovalStore,
    /// Chamadas que receberam `RequireApproval` e ainda aguardam o humano,
    /// por (sessão, hash da chamada).
    pending: HashSet<(Uuid, String)>,
}

impl<A: AuditSink> PolicyEngine<A> {
    pub fn new(config: PolicyConfig, audit: A) -> Self {
        Self {
            config,
            audit,
            approvals: ApprovalStore::default(),
            pending: HashSet::new(),
        }
    }

    pub fn try_new(config: PolicyConfig, audit: A) -> Result<Self, ConfigError> {
        config.validate()?;
        Ok(Self::new(config, audit))
    }

    pub fn config(&self) -> &PolicyConfig {
        &self.config
    }

    pub fn approvals(&self) -> &ApprovalStore {
        &self.approvals
    }

    /// Aprova exatamente a chamada exibida ao usuário. O `id` vem do Core,
    /// para que o teste não dependa do relógio.
    pub fn grant_approval(
        &mut self,
        request: &PolicyRequest,
        id: Uuid,
        now: DateTime<Utc>,
        ttl: chrono::Duration,
    ) -> ApprovalGrant {
        self.approvals.grant(request, id, now, ttl)
    }

    /// Esta chamada exata recebeu `RequireApproval` e ainda aguarda aprovação?
    pub fn has_pending_approval(&self, request: &PolicyRequest) -> bool {
        self.pending
            .contains(&(request.session_id(), request.call_hash()))
    }

    /// Aprova uma chamada somente se ela estiver aguardando aprovação, ou
    /// seja, se a última decisão para ela foi `RequireApproval`. Usado por
    /// canais de confirmação que não exibem a chamada (ex.: voz): nada que
    /// não tenha sido pedido ao humano pode ser aprovado por eles.
    pub fn grant_pending_approval(
        &mut self,
        request: &PolicyRequest,
        id: Uuid,
        now: DateTime<Utc>,
        ttl: chrono::Duration,
    ) -> Option<ApprovalGrant> {
        if !self.has_pending_approval(request) {
            return None;
        }
        Some(self.approvals.grant(request, id, now, ttl))
    }

    pub fn decide(&mut self, request: &PolicyRequest, now: DateTime<Utc>) -> PolicyDecision {
        self.decide_with_deadline(request, now, None)
    }

    /// Decide e audita. Prazo esgotado, erro interno e falha de auditoria
    /// resultam em negação (invariantes 1, 2 e 9).
    ///
    /// A regra é sempre avaliada primeiro. Uma aprovação só é consumida quando
    /// a regra pede aprovação humana: ela nunca transforma `Deny` (L3, sem
    /// regra, perfil Observer) em `Allow`.
    pub fn decide_with_deadline(
        &mut self,
        request: &PolicyRequest,
        now: DateTime<Utc>,
        deadline: Option<DateTime<Utc>>,
    ) -> PolicyDecision {
        let (decision, approval_id) = if deadline.is_some_and(|deadline| now >= deadline) {
            (PolicyDecision::deny("prazo esgotado"), None)
        } else {
            match self.evaluate(request) {
                needs_approval @ PolicyDecision::RequireApproval { .. } => {
                    let key = (request.session_id(), request.call_hash());
                    match self.approvals.consume(request, now) {
                        Some(id) => {
                            self.pending.remove(&key);
                            (
                                PolicyDecision::allow("aprovado para esta chamada"),
                                Some(id),
                            )
                        }
                        None => {
                            self.pending.insert(key);
                            (needs_approval, None)
                        }
                    }
                }
                other => (other, None),
            }
        };

        let entry = AuditEntry {
            at: now,
            session_id: request.session_id(),
            provider_id: request.provider_id().to_owned(),
            project: request.project().to_owned(),
            tool: request.tool().to_owned(),
            call_hash: request.call_hash(),
            decision: decision.kind(),
            reason: decision.reason().to_owned(),
            approval_id,
            target: request.target().map(str::to_owned),
        };
        match self.audit.record(&entry) {
            Ok(()) => decision,
            Err(_) => PolicyDecision::deny("auditoria indisponível"),
        }
    }

    fn evaluate(&self, request: &PolicyRequest) -> PolicyDecision {
        let Some(rule) = self.config.rule(request.tool()) else {
            return PolicyDecision::deny("sem regra aplicável");
        };
        if rule.risk == RiskLevel::L3 {
            return PolicyDecision::deny("ação proibida pela política");
        }

        // Efeito externo nunca fica abaixo de L2, em nenhum perfil.
        let risk = if rule.external_effect {
            rule.risk.max(RiskLevel::L2)
        } else {
            rule.risk
        };
        // O classificador do app só eleva o risco, nunca o rebaixa.
        let escalated = request.escalation().filter(|e| e.risk > risk);
        let risk = escalated.map_or(risk, |e| e.risk);
        let approval_reason = escalated.map_or("requer aprovação humana", |e| e.reason);

        match (self.config.profile, risk) {
            (_, RiskLevel::L3) => PolicyDecision::deny("ação proibida pela política"),
            (AutonomyProfile::Observer, RiskLevel::L0) => {
                PolicyDecision::allow("consulta permitida")
            }
            (AutonomyProfile::Observer, _) => {
                PolicyDecision::deny("perfil Observer não executa ações")
            }
            (_, RiskLevel::L0 | RiskLevel::L1) => PolicyDecision::allow("operação permitida"),
            (AutonomyProfile::AutonomousSandbox, RiskLevel::L2)
                if !rule.external_effect && escalated.is_none() =>
            {
                PolicyDecision::allow("operação dentro do sandbox autônomo")
            }
            (_, RiskLevel::L2) => PolicyDecision::RequireApproval {
                call_hash: request.call_hash(),
                reason: approval_reason,
            },
        }
    }
}
