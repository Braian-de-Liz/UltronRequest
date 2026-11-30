//! Memory Engine do Ultron (Plano Diretor 6; TDD.md, Fase 4).
//!
//! Combina índice reconstruível do vault Markdown (FTS5 + grafo de links) com
//! o armazenamento operacional em SQLite.

mod engine;
mod error;
mod graphify;
mod knowledge;
mod markdown;
mod vault;

pub use engine::{ContextItem, ContextResult, ContextSource, MemoryEngine};
pub use error::MemoryError;
pub use graphify::{GraphNeighbor, GraphifyImportStats};
pub use knowledge::{ConsolidationRecord, InboxProposal, VaultWriter};
pub use markdown::{ParsedHeading, ParsedNote, content_hash, normalize_lookup_key, parse_markdown};
pub use vault::{
    IndexSnapshot, IndexStats, NoteLinks, NoteSummary, SearchHit, VaultExcerpt, VaultIndex,
    VaultOutline, escape_fts5_query,
};
