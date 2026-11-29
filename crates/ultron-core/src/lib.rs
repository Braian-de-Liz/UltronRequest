//! Núcleo do Ultron. Não depende de Tauri, rede, provedores nem vault
//! (critérios 1 e 10 do MVP).

mod chat;
mod core;
mod error;
pub mod logging;
mod manager;
mod ports;
mod secret;
mod session;

pub use crate::chat::{ChatMessage, ChatService, Role, TurnOutcome};
pub use crate::core::{CoreConfig, UltronCore};
pub use error::CoreError;
pub use manager::SessionManager;
pub use ports::{Clock, Ids, Ports, SystemClock, UuidV7Ids};
pub use secret::Secret;
pub use session::{InvalidTransition, Session, SessionCommand, SessionState};
