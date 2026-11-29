#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("migração {version} foi alterada depois de aplicada (checksum diferente)")]
    MigrationChecksumMismatch { version: u32 },

    #[error("o banco tem a migração {version}, desconhecida por esta versão do Ultron")]
    UnknownMigration { version: u32 },

    #[error("lista de migrações inválida: {0}")]
    InvalidMigrationList(String),

    #[error("dado inválido no banco: {0}")]
    InvalidData(String),

    #[error("serialização: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("a thread de escrita do Store foi encerrada")]
    WriterGone,

    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}
