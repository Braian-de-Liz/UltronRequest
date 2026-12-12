//! Índice FTS5 e grafo de links do vault Markdown (Plano Diretor 6.2; TDD.md, Fase 4).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::MemoryError;
use crate::markdown::{ParsedHeading, normalize_lookup_key, parse_markdown};

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    path TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    project_id TEXT,
    note_type TEXT,
    content_hash TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS note_headings (
    note_id INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    level INTEGER NOT NULL,
    text TEXT NOT NULL,
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL,
    PRIMARY KEY (note_id, seq),
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS note_tags (
    note_id INTEGER NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY (note_id, tag),
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS note_aliases (
    note_id INTEGER NOT NULL,
    alias TEXT NOT NULL,
    norm_alias TEXT NOT NULL,
    PRIMARY KEY (note_id, alias),
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS note_links (
    from_note_id INTEGER NOT NULL,
    raw_target TEXT NOT NULL,
    to_note_id INTEGER,
    provenance TEXT NOT NULL,
    FOREIGN KEY (from_note_id) REFERENCES notes(id) ON DELETE CASCADE,
    FOREIGN KEY (to_note_id) REFERENCES notes(id) ON DELETE SET NULL
);

CREATE INDEX IF NOT EXISTS idx_note_links_from ON note_links(from_note_id);
CREATE INDEX IF NOT EXISTS idx_note_links_to ON note_links(to_note_id);
CREATE INDEX IF NOT EXISTS idx_note_aliases_norm ON note_aliases(norm_alias);

CREATE TABLE IF NOT EXISTS graph_nodes (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    ref TEXT NOT NULL,
    source TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS graph_edges (
    from_node TEXT NOT NULL,
    to_node TEXT NOT NULL,
    relation TEXT NOT NULL,
    provenance TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_graph_edges_from ON graph_edges(from_node);
CREATE INDEX IF NOT EXISTS idx_graph_edges_to ON graph_edges(to_node);

CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
    note_id UNINDEXED,
    title,
    aliases,
    headings,
    body,
    tokenize = 'unicode61 remove_diacritics 2'
);
"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexStats {
    pub notes_indexed: usize,
    pub links_resolved: usize,
    pub links_broken: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub path: String,
    pub title: String,
    pub project: Option<String>,
    pub snippet: String,
    pub heading: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultOutline {
    pub path: String,
    pub title: String,
    pub headings: Vec<ParsedHeading>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultExcerpt {
    pub path: String,
    pub heading: Option<String>,
    pub content: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteLinks {
    pub path: String,
    pub outgoing: Vec<String>,
    pub broken: Vec<String>,
    pub backlinks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSummary {
    pub path: String,
    pub title: String,
    pub project: Option<String>,
    pub note_type: Option<String>,
}

/// Estado canônico do índice para verificar equivalência entre indexação
/// incremental e reconstrução completa (TDD.md, Fase 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexSnapshot {
    pub notes: BTreeMap<String, (String, Option<String>, String)>,
    pub aliases: BTreeMap<String, BTreeSet<String>>,
    pub resolved_links: BTreeSet<(String, String)>,
    pub broken_links: BTreeSet<(String, String)>,
}

pub struct VaultIndex {
    vault_root: PathBuf,
    conn: Connection,
}

impl std::fmt::Debug for VaultIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultIndex")
            .field("vault_root", &self.vault_root)
            .finish_non_exhaustive()
    }
}

impl VaultIndex {
    /// Abre o índice em memória (padrão para testes determinísticos).
    pub fn open_in_memory(vault_root: impl Into<PathBuf>) -> Result<Self, MemoryError> {
        let conn = Connection::open_in_memory()?;
        Self::init(vault_root.into(), conn)
    }

    /// Abre o índice em um arquivo SQLite (WAL).
    pub fn open(
        vault_root: impl Into<PathBuf>,
        db_path: impl AsRef<Path>,
    ) -> Result<Self, MemoryError> {
        if let Some(parent) = db_path.as_ref().parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(vault_root.into(), conn)
    }

    fn init(vault_root: PathBuf, conn: Connection) -> Result<Self, MemoryError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(SCHEMA_SQL)?;
        Ok(Self { vault_root, conn })
    }

    pub fn vault_root(&self) -> &Path {
        &self.vault_root
    }

    /// Reconstrói todo o índice a partir dos arquivos `.md` do vault.
    pub fn rebuild(&mut self) -> Result<IndexStats, MemoryError> {
        if !self.vault_root.is_dir() {
            return Err(MemoryError::VaultUnavailable(
                self.vault_root.to_string_lossy().into_owned(),
            ));
        }

        let mut files = Vec::new();
        collect_markdown_files(&self.vault_root, &self.vault_root, &mut files)?;
        files.sort();

        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM notes_fts", [])?;
        tx.execute("DELETE FROM note_links", [])?;
        tx.execute("DELETE FROM note_aliases", [])?;
        tx.execute("DELETE FROM note_tags", [])?;
        tx.execute("DELETE FROM note_headings", [])?;
        tx.execute("DELETE FROM notes", [])?;

        let mut notes_indexed = 0usize;
        for rel in &files {
            let full = self.vault_root.join(rel);
            let Ok(raw) = fs::read_to_string(&full) else {
                continue;
            };
            upsert_note_in_tx(&tx, rel, &raw)?;
            notes_indexed += 1;
        }

        let (links_resolved, links_broken) = resolve_all_links(&tx)?;
        tx.commit()?;

        Ok(IndexStats {
            notes_indexed,
            links_resolved,
            links_broken,
        })
    }

    /// Indexa ou atualiza incrementalmente um único arquivo `.md`.
    /// Se o arquivo foi removido do disco, remove do índice.
    /// Retorna `true` se o índice foi alterado.
    pub fn sync_file(&mut self, rel_path: &str) -> Result<bool, MemoryError> {
        let rel = normalize_rel_path(rel_path)?;
        let full = self.vault_root.join(&rel);
        if !full.is_file() {
            self.remove_file(&rel)?;
            return Ok(true);
        }

        let raw = fs::read_to_string(&full)?;
        let fallback = file_stem(&rel);
        let parsed = parse_markdown(&raw, &fallback);

        let existing_hash: Option<String> = self
            .conn
            .query_row(
                "SELECT content_hash FROM notes WHERE path = ?1",
                params![&rel],
                |row| row.get(0),
            )
            .optional()?;

        if existing_hash.as_deref() == Some(parsed.content_hash.as_str()) {
            return Ok(false);
        }

        let tx = self.conn.transaction()?;
        upsert_note_in_tx(&tx, &rel, &raw)?;
        resolve_all_links(&tx)?;
        tx.commit()?;
        Ok(true)
    }

    /// Remove uma nota do índice e recalcula links que apontavam para ela.
    pub fn remove_file(&mut self, rel_path: &str) -> Result<(), MemoryError> {
        let rel = normalize_rel_path(rel_path)?;
        let tx = self.conn.transaction()?;
        if let Some(note_id) = tx
            .query_row(
                "SELECT id FROM notes WHERE path = ?1",
                params![&rel],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
        {
            tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", params![note_id])?;
            tx.execute("DELETE FROM notes WHERE id = ?1", params![note_id])?;
            resolve_all_links(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Reflete a movimentação/renomeação de uma nota no índice.
    pub fn rename_file(&mut self, old_rel: &str, new_rel: &str) -> Result<(), MemoryError> {
        self.remove_file(old_rel)?;
        self.sync_file(new_rel)?;
        Ok(())
    }

    /// Busca textual FTS5 com remoção de diacríticos (PT-BR), escape seguro de
    /// caracteres especiais e ordenação estável (`bm25 ASC, path ASC`).
    pub fn vault_search(
        &self,
        query: &str,
        project: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchHit>, MemoryError> {
        let Some(fts_query) = escape_fts5_query(query) else {
            return Ok(Vec::new());
        };
        let hits = self.search_fts(&fts_query, project, limit)?;
        if !hits.is_empty() {
            return Ok(hits);
        }
        // Pergunta em linguagem natural ("meus projetos de portfólio"): com
        // todas as palavras exigidas nada casa. Sem resultado, vale qualquer
        // uma delas, as notas que casam mais palavras vêm primeiro (bm25).
        match escape_fts5_query_any(query) {
            Some(any) if any != fts_query => self.search_fts(&any, project, limit),
            _ => Ok(hits),
        }
    }

    fn search_fts(
        &self,
        fts_query: &str,
        project: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchHit>, MemoryError> {
        let limit = limit.max(1) as i64;

        let mut stmt = self.conn.prepare(
            "SELECT n.id, n.path, n.title, n.project_id,
                    snippet(notes_fts, 4, '[', ']', '...', 12) AS snip
             FROM notes_fts
             JOIN notes n ON n.id = notes_fts.note_id
             WHERE notes_fts MATCH ?1
               AND (?2 IS NULL OR n.project_id = ?2)
             ORDER BY bm25(notes_fts) ASC, n.path ASC
             LIMIT ?3",
        )?;

        let rows = stmt.query_map(params![fts_query, project, limit], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;

        let mut hits = Vec::new();
        for row in rows {
            let (note_id, path, title, project, snippet) = row?;
            let heading: Option<String> = self
                .conn
                .query_row(
                    "SELECT text FROM note_headings WHERE note_id = ?1 ORDER BY seq ASC LIMIT 1",
                    params![note_id],
                    |r| r.get(0),
                )
                .optional()?;
            hits.push(SearchHit {
                path,
                title,
                project,
                snippet,
                heading,
            });
        }
        Ok(hits)
    }

    /// Caminho da nota a partir do que o agente escreveu: caminho sem `.md`,
    /// título, alias ou nome do arquivo, sem diferenciar maiúsculas.
    fn resolve_note(&self, name: &str) -> Option<String> {
        let wanted = name.replace('\\', "/").to_lowercase();
        let wanted = wanted.strip_suffix(".md").unwrap_or(&wanted).to_owned();
        let mut stmt = self.conn.prepare("SELECT path, title FROM notes").ok()?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .ok()?
            .filter_map(Result::ok)
            .collect();
        let stem = |path: &str| {
            let lower = path.to_lowercase();
            lower.strip_suffix(".md").unwrap_or(&lower).to_owned()
        };
        rows.iter()
            .find(|(path, _)| stem(path) == wanted)
            .or_else(|| {
                rows.iter()
                    .find(|(_, title)| title.to_lowercase() == wanted)
            })
            .or_else(|| {
                rows.iter()
                    .find(|(path, _)| stem(path).rsplit('/').next() == Some(wanted.as_str()))
            })
            .map(|(path, _)| path.clone())
    }

    /// Retorna a árvore de headings de uma nota, respeitando `max_chars`.
    pub fn vault_outline(
        &self,
        rel_path: &str,
        max_chars: usize,
    ) -> Result<VaultOutline, MemoryError> {
        let rel = normalize_rel_path(rel_path)?;
        let (note_id, title): (i64, String) = self
            .conn
            .query_row(
                "SELECT id, title FROM notes WHERE path = ?1",
                params![&rel],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| MemoryError::NoteNotFound(rel.clone()))?;

        let mut stmt = self.conn.prepare(
            "SELECT level, text, start_line, end_line
             FROM note_headings
             WHERE note_id = ?1
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![note_id], |r| {
            Ok(ParsedHeading {
                level: r.get::<_, i64>(0)? as u8,
                text: r.get(1)?,
                start_line: r.get::<_, i64>(2)? as usize,
                end_line: r.get::<_, i64>(3)? as usize,
            })
        })?;

        let mut headings = Vec::new();
        let mut used_chars = 0usize;
        let mut truncated = false;
        for row in rows {
            let h = row?;
            let cost = h.text.chars().count() + 8;
            if max_chars > 0 && used_chars + cost > max_chars {
                truncated = true;
                break;
            }
            used_chars += cost;
            headings.push(h);
        }

        Ok(VaultOutline {
            path: rel,
            title,
            headings,
            truncated,
        })
    }

    /// Lê uma nota inteira ou apenas a seção de um heading, limitada a `max_chars`.
    pub fn vault_read(
        &self,
        rel_path: &str,
        heading: Option<&str>,
        max_chars: usize,
    ) -> Result<VaultExcerpt, MemoryError> {
        let mut rel = normalize_rel_path(rel_path)?;
        if !self.vault_root.join(&rel).is_file() {
            // O agente costuma citar a nota pelo título ("AMOTIF") ou sem a
            // extensão, em vez do caminho exato.
            rel = self
                .resolve_note(rel_path.trim())
                .ok_or(MemoryError::NoteNotFound(rel))?;
        }
        let full = self.vault_root.join(&rel);

        let raw = fs::read_to_string(&full)?.replace("\r\n", "\n");
        let lines: Vec<&str> = raw.lines().collect();

        let content = if let Some(target_heading) = heading {
            let note_id: i64 = self
                .conn
                .query_row("SELECT id FROM notes WHERE path = ?1", params![&rel], |r| {
                    r.get(0)
                })
                .optional()?
                .ok_or_else(|| MemoryError::NoteNotFound(rel.clone()))?;

            let mut stmt = self.conn.prepare(
                "SELECT text, start_line, end_line FROM note_headings
                 WHERE note_id = ?1 ORDER BY seq ASC",
            )?;
            let target_norm = target_heading.trim().to_lowercase();
            let found = stmt
                .query_map(params![note_id], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)? as usize,
                        r.get::<_, i64>(2)? as usize,
                    ))
                })?
                .filter_map(Result::ok)
                .find(|(text, _, _)| text.trim().to_lowercase() == target_norm);

            let Some((_, start_line, end_line)) = found else {
                return Err(MemoryError::HeadingNotFound {
                    path: rel,
                    heading: target_heading.to_owned(),
                });
            };
            let start = start_line.saturating_sub(1).min(lines.len());
            let end = end_line.min(lines.len());
            lines[start..end].join("\n")
        } else {
            raw
        };

        let (clipped, truncated) = truncate_chars(&content, max_chars);
        Ok(VaultExcerpt {
            path: rel,
            heading: heading.map(str::to_owned),
            content: clipped,
            truncated,
        })
    }

    /// Retorna links de saída resolvidos, links quebrados e backlinks de uma nota.
    pub fn vault_links(&self, rel_path: &str) -> Result<NoteLinks, MemoryError> {
        let rel = normalize_rel_path(rel_path)?;
        let note_id: i64 = self
            .conn
            .query_row("SELECT id FROM notes WHERE path = ?1", params![&rel], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| MemoryError::NoteNotFound(rel.clone()))?;

        let mut out_stmt = self.conn.prepare(
            "SELECT DISTINCT target.path
             FROM note_links l
             JOIN notes target ON target.id = l.to_note_id
             WHERE l.from_note_id = ?1
             ORDER BY target.path ASC",
        )?;
        let outgoing = out_stmt
            .query_map(params![note_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;

        let mut broken_stmt = self.conn.prepare(
            "SELECT DISTINCT raw_target
             FROM note_links
             WHERE from_note_id = ?1 AND to_note_id IS NULL
             ORDER BY raw_target ASC",
        )?;
        let broken = broken_stmt
            .query_map(params![note_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;

        let mut back_stmt = self.conn.prepare(
            "SELECT DISTINCT src.path
             FROM note_links l
             JOIN notes src ON src.id = l.from_note_id
             WHERE l.to_note_id = ?1
             ORDER BY src.path ASC",
        )?;
        let backlinks = back_stmt
            .query_map(params![note_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;

        Ok(NoteLinks {
            path: rel,
            outgoing,
            broken,
            backlinks,
        })
    }

    /// Lista notas indexadas (opcionalmente filtradas por prefixo de pasta).
    pub fn vault_list(&self, dir_prefix: Option<&str>) -> Result<Vec<NoteSummary>, MemoryError> {
        let prefix = dir_prefix
            .map(|d| d.trim().replace('\\', "/").trim_matches('/').to_owned())
            .filter(|d| !d.is_empty());

        let mut stmt = self
            .conn
            .prepare("SELECT path, title, project_id, note_type FROM notes ORDER BY path ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(NoteSummary {
                path: r.get(0)?,
                title: r.get(1)?,
                project: r.get(2)?,
                note_type: r.get(3)?,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            let item = row?;
            if let Some(pref) = &prefix {
                let starts = item.path.starts_with(&format!("{pref}/")) || item.path == *pref;
                if !starts {
                    continue;
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    /// Snapshot canônico do estado indexado (usado em testes de equivalência).
    pub fn snapshot_state(&self) -> Result<IndexSnapshot, MemoryError> {
        let mut notes = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, title, project_id, content_hash FROM notes")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            for row in rows {
                let (path, title, project, hash) = row?;
                notes.insert(path, (title, project, hash));
            }
        }

        let mut aliases: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT n.path, a.alias FROM note_aliases a JOIN notes n ON n.id = a.note_id",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (path, alias) = row?;
                aliases.entry(path).or_default().insert(alias);
            }
        }

        let mut resolved_links = BTreeSet::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT src.path, dst.path
                 FROM note_links l
                 JOIN notes src ON src.id = l.from_note_id
                 JOIN notes dst ON dst.id = l.to_note_id",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                resolved_links.insert(row?);
            }
        }

        let mut broken_links = BTreeSet::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT src.path, l.raw_target
                 FROM note_links l
                 JOIN notes src ON src.id = l.from_note_id
                 WHERE l.to_note_id IS NULL",
            )?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                broken_links.insert(row?);
            }
        }

        Ok(IndexSnapshot {
            notes,
            aliases,
            resolved_links,
            broken_links,
        })
    }

    /// Importa um `graph.json` do Graphify a partir de texto JSON.
    pub fn import_graphify_str(
        &mut self,
        raw_json: &str,
    ) -> Result<crate::graphify::GraphifyImportStats, MemoryError> {
        crate::graphify::import_graphify_json(&mut self.conn, raw_json)
    }

    /// Importa um `graph.json` do Graphify a partir de um arquivo em disco.
    pub fn import_graphify_file(
        &mut self,
        path: impl AsRef<Path>,
    ) -> Result<crate::graphify::GraphifyImportStats, MemoryError> {
        let raw = fs::read_to_string(path)?;
        self.import_graphify_str(&raw)
    }

    /// Consulta os vizinhos de um nó importado no grafo de conhecimento.
    pub fn graph_neighbors(
        &self,
        node_id: &str,
    ) -> Result<Vec<crate::graphify::GraphNeighbor>, MemoryError> {
        crate::graphify::query_graph_neighbors(&self.conn, node_id)
    }
}

fn upsert_note_in_tx(
    tx: &rusqlite::Transaction<'_>,
    rel_path: &str,
    raw: &str,
) -> Result<i64, MemoryError> {
    let fallback = file_stem(rel_path);
    let parsed = parse_markdown(raw, &fallback);
    let now = Utc::now().to_rfc3339();

    let existing: Option<i64> = tx
        .query_row(
            "SELECT id FROM notes WHERE path = ?1",
            params![rel_path],
            |r| r.get(0),
        )
        .optional()?;

    let note_id = if let Some(id) = existing {
        tx.execute(
            "UPDATE notes SET title = ?1, project_id = ?2, note_type = ?3,
                              content_hash = ?4, updated_at = ?5
             WHERE id = ?6",
            params![
                &parsed.title,
                &parsed.project,
                &parsed.note_type,
                &parsed.content_hash,
                &now,
                id
            ],
        )?;
        tx.execute("DELETE FROM note_headings WHERE note_id = ?1", params![id])?;
        tx.execute("DELETE FROM note_tags WHERE note_id = ?1", params![id])?;
        tx.execute("DELETE FROM note_aliases WHERE note_id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM note_links WHERE from_note_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM notes_fts WHERE note_id = ?1", params![id])?;
        id
    } else {
        tx.execute(
            "INSERT INTO notes (path, title, project_id, note_type, content_hash, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                rel_path,
                &parsed.title,
                &parsed.project,
                &parsed.note_type,
                &parsed.content_hash,
                &now
            ],
        )?;
        tx.last_insert_rowid()
    };

    for (seq, h) in parsed.headings.iter().enumerate() {
        tx.execute(
            "INSERT INTO note_headings (note_id, seq, level, text, start_line, end_line)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                note_id,
                seq as i64,
                i64::from(h.level),
                &h.text,
                h.start_line as i64,
                h.end_line as i64
            ],
        )?;
    }

    for tag in &parsed.tags {
        tx.execute(
            "INSERT OR IGNORE INTO note_tags (note_id, tag) VALUES (?1, ?2)",
            params![note_id, tag],
        )?;
    }

    for alias in &parsed.aliases {
        tx.execute(
            "INSERT OR IGNORE INTO note_aliases (note_id, alias, norm_alias) VALUES (?1, ?2, ?3)",
            params![note_id, alias, normalize_lookup_key(alias)],
        )?;
    }

    for target in &parsed.wikilinks {
        tx.execute(
            "INSERT INTO note_links (from_note_id, raw_target, to_note_id, provenance)
             VALUES (?1, ?2, NULL, 'explicit')",
            params![note_id, target],
        )?;
    }

    let aliases_text = parsed.aliases.join(" ");
    let headings_text = parsed
        .headings
        .iter()
        .map(|h| h.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    tx.execute(
        "INSERT INTO notes_fts (note_id, title, aliases, headings, body)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            note_id,
            &parsed.title,
            aliases_text,
            headings_text,
            &parsed.body
        ],
    )?;

    Ok(note_id)
}

fn resolve_all_links(tx: &rusqlite::Transaction<'_>) -> Result<(usize, usize), MemoryError> {
    let mut by_path: HashMap<String, i64> = HashMap::new();
    let mut by_stem: HashMap<String, i64> = HashMap::new();
    let mut by_title: HashMap<String, i64> = HashMap::new();
    let mut by_alias: HashMap<String, i64> = HashMap::new();

    {
        let mut stmt = tx.prepare("SELECT id, path, title FROM notes ORDER BY path ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (id, path, title) = row?;
            by_path.insert(normalize_lookup_key(&path), id);
            by_stem
                .entry(normalize_lookup_key(&file_stem(&path)))
                .or_insert(id);
            by_title.entry(normalize_lookup_key(&title)).or_insert(id);
        }
    }

    {
        let mut stmt = tx.prepare(
            "SELECT a.note_id, a.norm_alias
             FROM note_aliases a
             JOIN notes n ON n.id = a.note_id
             ORDER BY n.path ASC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, norm_alias) = row?;
            by_alias.entry(norm_alias).or_insert(id);
        }
    }

    let links: Vec<(i64, String)> = {
        let mut stmt = tx.prepare("SELECT rowid, raw_target FROM note_links")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    let mut resolved = 0usize;
    let mut broken = 0usize;
    for (rowid, raw_target) in links {
        let key = normalize_lookup_key(&raw_target);
        let target_id = by_path
            .get(&key)
            .or_else(|| by_stem.get(&key))
            .or_else(|| by_title.get(&key))
            .or_else(|| by_alias.get(&key))
            .copied();

        tx.execute(
            "UPDATE note_links SET to_note_id = ?1 WHERE rowid = ?2",
            params![target_id, rowid],
        )?;
        if target_id.is_some() {
            resolved += 1;
        } else {
            broken += 1;
        }
    }

    Ok((resolved, broken))
}

/// Escapa uma consulta livre para o parser FTS5, tratando operadores e
/// caracteres especiais como termos literais.
/// Como [`escape_fts5_query`], mas casando qualquer uma das palavras.
pub fn escape_fts5_query_any(raw: &str) -> Option<String> {
    escape_fts5_query(raw).map(|q| q.replace("\" \"", "\" OR \""))
}

pub fn escape_fts5_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
        .split_whitespace()
        .map(|tok| tok.trim_matches(|c: char| !c.is_alphanumeric() && c != '_'))
        .filter(|tok| !tok.is_empty())
        .map(|tok| format!("\"{}\"", tok.replace('"', "\"\"")))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn collect_markdown_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
) -> Result<(), MemoryError> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            collect_markdown_files(root, &path, out)?;
        } else if file_type.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            let rel = path
                .strip_prefix(root)
                .map_err(|_| MemoryError::InvalidPath(path.to_string_lossy().into_owned()))?;
            let normalized = normalize_rel_path(&rel.to_string_lossy())?;
            out.push(normalized);
        }
    }
    Ok(())
}

fn normalize_rel_path(raw: &str) -> Result<String, MemoryError> {
    let replaced = raw.replace('\\', "/");
    let path = Path::new(&replaced);
    let mut parts = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(MemoryError::InvalidPath(raw.to_owned()));
            }
        }
    }
    if parts.is_empty() {
        return Err(MemoryError::InvalidPath(raw.to_owned()));
    }
    Ok(parts.join("/"))
}

fn file_stem(rel_path: &str) -> String {
    Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel_path)
        .to_owned()
}

fn truncate_chars(text: &str, max_chars: usize) -> (String, bool) {
    if max_chars == 0 {
        return (text.to_owned(), false);
    }
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    let truncated = chars.next().is_some();
    (taken, truncated)
}
