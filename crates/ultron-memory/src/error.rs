use thiserror::Error;

#[derive(Debug, Error)]
pub enum MemoryError {
    #[error("erro de SQLite no índice de memória: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("erro de I/O no vault: {0}")]
    Io(#[from] std::io::Error),
    #[error("erro no store operacional: {0}")]
    Store(#[from] ultron_storage::StoreError),
    #[error("caminho inválido ou fora do vault: {0}")]
    InvalidPath(String),
    #[error("nota não encontrada: {0}")]
    NoteNotFound(String),
    #[error("seção '{heading}' não encontrada em '{path}'")]
    HeadingNotFound { path: String, heading: String },
    #[error("vault inacessível em '{0}'")]
    VaultUnavailable(String),
    #[error("escrita negada em pasta do usuário: '{0}' (Ultron só escreve em Ultron/ e Inbox/)")]
    UserFolderWriteDenied(String),
    #[error("arquivo graph.json vazio")]
    EmptyGraphFile,
    #[error("arquivo graph.json corrompido: {0}")]
    CorruptedGraphFile(String),
    #[error("versão desconhecida de graph.json: {0}")]
    UnsupportedGraphVersion(String),
}
