//! Eventos tipados e Event Bus do Ultron (Plano Diretor, seção 12).
//!
//! Este crate não conhece a interface, o armazenamento nem os provedores.

mod bus;
mod event;
pub mod types;

pub use bus::{EventBus, RecvError, Subscriber};
pub use event::{Event, EventSource, UltronEvent};
