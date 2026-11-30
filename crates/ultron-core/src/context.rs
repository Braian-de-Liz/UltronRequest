//! Porta de contexto do Native Engine: memória relevante para o turno.
//!
//! O texto devolvido entra no prompt de sistema só daquele pedido ao modelo.
//! Não é gravado como mensagem, então não se acumula no histórico.

use async_trait::async_trait;
use uuid::Uuid;

#[async_trait]
pub trait ContextProvider: Send + Sync + std::fmt::Debug {
    /// Contexto para a pergunta do usuário, ou `None` quando não há nada útil.
    async fn context_for(&self, session_id: Uuid, query: &str) -> Option<String>;
}
