//! Policy Engine do Ultron (Plano Diretor, seção 10; TDD.md, seção 5).
//!
//! Decide antes da execução, nega por padrão, vincula aprovação ao hash da
//! chamada e audita toda decisão. A entrada do agente é tratada como dado:
//! nenhum conteúdo de ferramenta altera política, perfil ou aprovação.

mod approval;
mod audit;
mod config;
mod engine;
mod path;
mod redact;
mod request;

pub use approval::{Approval, ApprovalGrant, ApprovalStore};
pub use audit::{AuditDecision, AuditEntry, AuditError, AuditSink, JsonlAudit};
pub use config::{AutonomyProfile, ConfigError, PolicyConfig, RiskLevel, ToolRule};
pub use engine::{PolicyDecision, PolicyEngine};
pub use path::{
    FileScope, PathError, ScopeHandle, is_within, normalize_in, normalize_under, strip_verbatim,
};
pub use redact::{redact_json, redact_text};
pub use request::{PolicyRequest, RequestError, ToolCall};
