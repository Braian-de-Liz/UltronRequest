use thiserror::Error;

#[derive(Debug, Error)]
pub enum DesktopError {
    #[error("alvo não encontrado: {0}")]
    TargetNotFound(String),
    /// Mais de uma janela casa com o pedido; a mensagem lista as candidatas.
    #[error("{0}")]
    AmbiguousTarget(String),
    #[error("parâmetros inválidos para '{tool}': {reason}")]
    InvalidParams { tool: String, reason: String },
    #[error("não suportado neste sistema: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Failed(String),
    #[error("ação bloqueada pela política: {0}")]
    PolicyBlocked(String),
    #[error(
        "divergência no replay no passo {step_index}: esperado '{expected}', obtido '{actual}'"
    )]
    ReplayDivergence {
        step_index: usize,
        expected: String,
        actual: String,
    },
    #[error("erro de memória/vault: {0}")]
    Memory(#[from] ultron_memory::MemoryError),
    #[error("erro de I/O: {0}")]
    Io(#[from] std::io::Error),
}
