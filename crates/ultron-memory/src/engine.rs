//! `MemoryEngine`: recuperação contextual unificada (SQLite operacional + Vault)
//! com degradação controlada quando o vault está inacessível (Cenário Crítico 2;
//! TDD.md, Fase 4 e Fatia Vertical #10).

use serde::{Deserialize, Serialize};
use ultron_storage::Store;
use uuid::Uuid;

use crate::error::MemoryError;
use crate::vault::VaultIndex;

/// Proveniência explícita de cada trecho recuperado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContextSource {
    Vault {
        path: String,
        heading: Option<String>,
    },
    Operational {
        session_id: Uuid,
        title: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextItem {
    pub source: ContextSource,
    pub title: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextResult {
    pub items: Vec<ContextItem>,
    pub vault_available: bool,
}

/// Motor de memória que combina o `Store` operacional (sempre disponível) e o
/// `VaultIndex` (opcional / tolerante a indisponibilidade).
#[derive(Debug)]
pub struct MemoryEngine {
    store: Store,
    vault: Option<VaultIndex>,
}

impl MemoryEngine {
    pub fn new(store: Store, vault: Option<VaultIndex>) -> Self {
        Self { store, vault }
    }

    pub fn vault(&self) -> Option<&VaultIndex> {
        self.vault.as_ref()
    }

    pub fn vault_mut(&mut self) -> Option<&mut VaultIndex> {
        self.vault.as_mut()
    }

    /// Recupera contexto relevante combinando o índice do vault (quando acessível)
    /// e as sessões/mensagens do SQLite operacional.
    ///
    /// Se o vault estiver ausente ou inacessível, degrada graciosamente: devolve
    /// os registros operacionais com `vault_available = false`.
    pub async fn retrieve_context(
        &self,
        query: &str,
        project: Option<&str>,
        limit: usize,
    ) -> Result<ContextResult, MemoryError> {
        let mut items = Vec::new();
        let mut vault_available = false;

        if let Some(vault) = &self.vault
            && vault.vault_root().is_dir()
        {
            vault_available = true;
            for hit in vault.vault_search(query, project, limit)? {
                items.push(ContextItem {
                    source: ContextSource::Vault {
                        path: hit.path,
                        heading: hit.heading,
                    },
                    title: hit.title,
                    excerpt: hit.snippet,
                });
            }
        }

        // Busca determinística nas sessões e mensagens do SQLite operacional.
        let needle = query.trim().to_lowercase();
        let sessions = self.store.list_sessions().await?;
        for session in sessions {
            if items.len() >= limit.saturating_mul(2).max(1) {
                break;
            }
            let title_matches =
                !needle.is_empty() && session.title.to_lowercase().contains(&needle);
            let messages = self.store.list_messages(session.id).await?;
            let matching_msg = messages
                .iter()
                .find(|m| !needle.is_empty() && m.content.to_lowercase().contains(&needle));

            if title_matches || matching_msg.is_some() {
                let excerpt = matching_msg
                    .map(|m| m.content.clone())
                    .unwrap_or_else(|| session.title.clone());
                items.push(ContextItem {
                    source: ContextSource::Operational {
                        session_id: session.id,
                        title: session.title.clone(),
                    },
                    title: session.title,
                    excerpt,
                });
            }
        }

        Ok(ContextResult {
            items,
            vault_available,
        })
    }
}
