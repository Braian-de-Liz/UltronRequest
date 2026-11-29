//! Persistência SQLite do Ultron (Plano Diretor, seções 6.1 e 19).
//!
//! Todas as operações passam por uma thread dedicada que possui a única
//! conexão de escrita. Isso elimina `SQLITE_BUSY` entre escritores do Core.

mod error;
pub mod migrations;
mod records;
mod store;

pub use error::StoreError;
pub use records::{AgentSessionRecord, MessageRecord, SessionRecord, StoredEvent};
pub use store::Store;
