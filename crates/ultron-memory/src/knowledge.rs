//! Integração de conhecimento no vault: propriedade por pasta (`Ultron/` e
//! `Inbox/`), propostas com proveniência e consolidação (Plano Diretor 6.3 e 7.5;
//! TDD.md, Fase 6 e Fatia Vertical #11).

use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ultron_security::{is_within, normalize_under};
use uuid::Uuid;

use crate::error::MemoryError;

/// Pastas sob propriedade do Ultron no vault. Qualquer escrita fora delas é
/// negada por padrão.
const ULTRON_OWNED_DIRS: [&str; 2] = ["ultron", "inbox"];

/// Proposta de conhecimento enviada pelo Ultron para revisão humana em `Inbox/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxProposal {
    pub slug: String,
    pub title: String,
    pub project: Option<String>,
    pub origin: String,
    pub session_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub body: String,
}

/// Registro consolidado em `Ultron/` com proveniência obrigatória (origem, data e sessão).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsolidationRecord {
    pub subdir: String,
    pub slug: String,
    pub title: String,
    pub note_type: String,
    pub project: Option<String>,
    pub origin: String,
    pub session_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub body: String,
}

/// Escritor seguro do vault que impõe propriedade por pasta e proteção contra
/// travessia de caminho (incluindo `..`, links simbólicos, caminhos absolutos e
/// nomes reservados do Windows).
#[derive(Debug, Clone)]
pub struct VaultWriter {
    vault_root: PathBuf,
}

impl VaultWriter {
    pub fn new(vault_root: impl Into<PathBuf>) -> Self {
        Self {
            vault_root: vault_root.into(),
        }
    }

    pub fn vault_root(&self) -> &Path {
        &self.vault_root
    }

    /// Resolve e valida um caminho relativo para escrita pelo Ultron.
    ///
    /// Falha se:
    /// - o caminho escapar do vault (`..`, caminho absoluto, symlink para fora, nome reservado);
    /// - o primeiro segmento não for `Ultron` nem `Inbox`.
    pub fn resolve_owned_write_path(&self, rel_path: &str) -> Result<PathBuf, MemoryError> {
        let normalized = normalize_under(&self.vault_root, rel_path)
            .map_err(|_| MemoryError::InvalidPath(rel_path.to_owned()))?;

        if !is_within(&self.vault_root, &normalized) {
            return Err(MemoryError::InvalidPath(rel_path.to_owned()));
        }

        let relative = normalized
            .strip_prefix(&self.vault_root)
            .map_err(|_| MemoryError::InvalidPath(rel_path.to_owned()))?;

        let mut comps = relative.components();
        let Some(Component::Normal(first)) = comps.next() else {
            return Err(MemoryError::UserFolderWriteDenied(rel_path.to_owned()));
        };
        let first_lower = first.to_string_lossy().to_ascii_lowercase();
        if !ULTRON_OWNED_DIRS.contains(&first_lower.as_str()) {
            return Err(MemoryError::UserFolderWriteDenied(rel_path.to_owned()));
        }
        // Exige pelo menos um arquivo dentro da pasta (não sobrescrever a pasta em si).
        if comps.next().is_none() {
            return Err(MemoryError::InvalidPath(rel_path.to_owned()));
        }

        // Verifica se algum ancestral existente é um symlink apontando para fora do vault.
        if let Ok(canon_root) = fs::canonicalize(&self.vault_root) {
            let mut probe = normalized.as_path();
            while let Some(parent) = probe.parent() {
                if parent.exists() {
                    if let Ok(canon_parent) = fs::canonicalize(parent)
                        && !canon_parent.starts_with(&canon_root)
                    {
                        return Err(MemoryError::InvalidPath(rel_path.to_owned()));
                    }
                    break;
                }
                probe = parent;
            }
        }

        Ok(normalized)
    }

    /// Escreve uma nota somente em pastas sob propriedade do Ultron (`Ultron/` ou `Inbox/`).
    pub fn write_note(&self, rel_path: &str, content: &str) -> Result<PathBuf, MemoryError> {
        let target = self.resolve_owned_write_path(rel_path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&target, content)?;
        Ok(target)
    }

    /// Move uma nota dentro do vault, aplicando a mesma regra de propriedade:
    /// o Ultron **nunca** move propostas da `Inbox/` para pastas do usuário.
    pub fn move_note(&self, from_rel: &str, to_rel: &str) -> Result<PathBuf, MemoryError> {
        let src = self.resolve_owned_write_path(from_rel)?;
        let dst = self.resolve_owned_write_path(to_rel)?;
        if !src.is_file() {
            return Err(MemoryError::NoteNotFound(from_rel.to_owned()));
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::rename(&src, &dst)?;
        Ok(dst)
    }

    /// Cria uma proposta em `Inbox/<slug>.md` com proveniência completa.
    pub fn propose_to_inbox(&self, proposal: &InboxProposal) -> Result<PathBuf, MemoryError> {
        let slug = sanitize_slug(&proposal.slug)?;
        let rel = format!("Inbox/{slug}.md");
        let project_line = proposal
            .project
            .as_deref()
            .map(|p| format!("project: {}\n", yaml_quote(p)))
            .unwrap_or_default();

        let content = format!(
            "---\n\
             title: {}\n\
             type: proposal\n\
             status: pending_review\n\
             {project_line}\
             origin: {}\n\
             session_id: {}\n\
             created_at: {}\n\
             ---\n\n\
             # {}\n\n\
             {}\n",
            yaml_quote(&proposal.title),
            yaml_quote(&proposal.origin),
            proposal.session_id,
            proposal.created_at.to_rfc3339(),
            proposal.title,
            proposal.body.trim_end(),
        );
        self.write_note(&rel, &content)
    }

    /// Consolida conhecimento em `Ultron/<subdir>/<slug>.md` registrando origem,
    /// data e sessão no frontmatter.
    pub fn consolidate_to_ultron(
        &self,
        record: &ConsolidationRecord,
    ) -> Result<PathBuf, MemoryError> {
        let subdir = sanitize_slug(&record.subdir)?;
        let slug = sanitize_slug(&record.slug)?;
        let rel = format!("Ultron/{subdir}/{slug}.md");
        let project_line = record
            .project
            .as_deref()
            .map(|p| format!("project: {}\n", yaml_quote(p)))
            .unwrap_or_default();

        let content = format!(
            "---\n\
             title: {}\n\
             type: {}\n\
             {project_line}\
             origin: {}\n\
             session_id: {}\n\
             created_at: {}\n\
             ---\n\n\
             # {}\n\n\
             {}\n",
            yaml_quote(&record.title),
            yaml_quote(&record.note_type),
            yaml_quote(&record.origin),
            record.session_id,
            record.created_at.to_rfc3339(),
            record.title,
            record.body.trim_end(),
        );
        self.write_note(&rel, &content)
    }
}

fn sanitize_slug(raw: &str) -> Result<String, MemoryError> {
    let trimmed = raw.trim().trim_end_matches(".md");
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return Err(MemoryError::InvalidPath(raw.to_owned()));
    }
    Ok(trimmed.to_owned())
}

fn yaml_quote(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}
