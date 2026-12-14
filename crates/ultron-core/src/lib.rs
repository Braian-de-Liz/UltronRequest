//! Núcleo do Ultron. Não depende de Tauri, rede, provedores nem vault
//! (critérios 1 e 10 do MVP).

mod approval;
mod chat;
mod context;
mod core;
mod ecosystem;
mod error;
mod intelligence;
pub mod logging;
mod manager;
mod native;
mod ports;
mod secret;
mod session;
mod tools;

pub use crate::approval::{
    ApprovalGate, ApprovalRequest, ApprovalResponse, CallClassifier, CallContext, DenyAllGate,
};
pub use crate::chat::{
    ChatMessage, ChatService, INTERRUPTED_MARKER, Role, TurnOutcome, interrupted_reply,
};
pub use crate::context::ContextProvider;
pub use crate::core::{CoreConfig, UltronCore};
pub use ecosystem::{HookEvent, HookIngestor, ProcessObserver};
pub use error::CoreError;
pub use intelligence::{
    DelegationError, DelegationOutcome, DelegationSpec, GeneralizedProcedure, GeneralizedStep,
    MultiAgentCoordinator, ProcedureActivationState, RecordedStep, VerifiedDelegation,
    generalize_procedures, render_procedure_proposal,
};
pub use manager::SessionManager;
pub use native::{NativeConfig, NativeEngine, NativeError, NativeOutcome};
pub use ports::{Clock, Ids, Ports, SystemClock, UuidV7Ids};
pub use secret::Secret;
pub use session::{InvalidTransition, Session, SessionCommand, SessionState};
pub use tools::{Sleeper, TokioSleeper, ToolExecution, ToolOutput, ToolRuntime};
