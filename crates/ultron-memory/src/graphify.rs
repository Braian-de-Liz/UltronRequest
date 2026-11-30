//! Importador do `graph.json` gerado pelo Graphify (Plano Diretor 6.2.4;
//! TDD.md, Fase 6).
//!
//! Importa nós e arestas em `graph_nodes` e `graph_edges` com `source = 'graphify'`
//! dentro de uma transação única. Rejeita arquivo vazio, corrompido ou de versão
//! desconhecida sem alterar dados existentes.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::MemoryError;

const SUPPORTED_VERSIONS: [&str; 3] = ["1", "1.0", "2"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphifyImportStats {
    pub nodes_imported: usize,
    pub edges_imported: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphNeighbor {
    pub node_id: String,
    pub kind: String,
    pub relation: String,
    pub provenance: String,
}

/// Importa o conteúdo JSON de um `graph.json` do Graphify para `graph_nodes` e
/// `graph_edges` com `source = 'graphify'`.
pub(crate) fn import_graphify_json(
    conn: &mut Connection,
    raw_json: &str,
) -> Result<GraphifyImportStats, MemoryError> {
    if raw_json.trim().is_empty() {
        return Err(MemoryError::EmptyGraphFile);
    }

    let root: Value = serde_json::from_str(raw_json)
        .map_err(|e| MemoryError::CorruptedGraphFile(e.to_string()))?;

    let Some(obj) = root.as_object() else {
        return Err(MemoryError::CorruptedGraphFile(
            "raiz deve ser um objeto JSON".to_owned(),
        ));
    };

    if obj.is_empty() {
        return Err(MemoryError::EmptyGraphFile);
    }

    // Valida versão quando declarada (`schema_version` ou `version`).
    if let Some(ver_val) = obj.get("schema_version").or_else(|| obj.get("version")) {
        let ver_str = match ver_val {
            Value::String(s) => s.trim().to_owned(),
            Value::Number(n) => n.to_string(),
            other => {
                return Err(MemoryError::UnsupportedGraphVersion(other.to_string()));
            }
        };
        if !SUPPORTED_VERSIONS.contains(&ver_str.as_str()) {
            return Err(MemoryError::UnsupportedGraphVersion(ver_str));
        }
    }

    let Some(nodes_arr) = obj.get("nodes").and_then(Value::as_array) else {
        return Err(MemoryError::CorruptedGraphFile(
            "campo obrigatório 'nodes' ausente ou inválido".to_owned(),
        ));
    };

    // Graphify usa `links` (formato NetworkX node-link) ou `edges`.
    let edges_arr = obj
        .get("links")
        .or_else(|| obj.get("edges"))
        .and_then(Value::as_array)
        .ok_or_else(|| {
            MemoryError::CorruptedGraphFile(
                "campo obrigatório 'links'/'edges' ausente ou inválido".to_owned(),
            )
        })?;

    // Valida todos os registros antes de abrir/comitar mutações.
    let mut parsed_nodes: Vec<(String, String, String)> = Vec::with_capacity(nodes_arr.len());
    for node in nodes_arr {
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| MemoryError::CorruptedGraphFile("nó sem campo 'id'".to_owned()))?
            .to_owned();
        let kind = node
            .get("file_type")
            .or_else(|| node.get("kind"))
            .or_else(|| node.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("symbol")
            .to_owned();
        let reference = node
            .get("source_file")
            .or_else(|| node.get("ref"))
            .or_else(|| node.get("label"))
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        parsed_nodes.push((id, kind, reference));
    }

    let mut parsed_edges: Vec<(String, String, String, String)> =
        Vec::with_capacity(edges_arr.len());
    for edge in edges_arr {
        let from = edge
            .get("source")
            .or_else(|| edge.get("from"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                MemoryError::CorruptedGraphFile("aresta sem campo 'source'/'from'".to_owned())
            })?
            .to_owned();
        let to = edge
            .get("target")
            .or_else(|| edge.get("to"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                MemoryError::CorruptedGraphFile("aresta sem campo 'target'/'to'".to_owned())
            })?
            .to_owned();
        let relation = edge
            .get("relation")
            .or_else(|| edge.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("related")
            .to_owned();
        let provenance = edge
            .get("confidence")
            .or_else(|| edge.get("provenance"))
            .and_then(Value::as_str)
            .unwrap_or("graphify")
            .to_lowercase();
        parsed_edges.push((from, to, relation, provenance));
    }

    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM graph_edges WHERE from_node IN (SELECT id FROM graph_nodes WHERE source = 'graphify')",
        [],
    )?;
    tx.execute("DELETE FROM graph_nodes WHERE source = 'graphify'", [])?;

    for (id, kind, reference) in &parsed_nodes {
        tx.execute(
            "INSERT OR REPLACE INTO graph_nodes (id, kind, ref, source)
             VALUES (?1, ?2, ?3, 'graphify')",
            params![id, kind, reference],
        )?;
    }

    for (from, to, relation, provenance) in &parsed_edges {
        tx.execute(
            "INSERT INTO graph_edges (from_node, to_node, relation, provenance)
             VALUES (?1, ?2, ?3, ?4)",
            params![from, to, relation, provenance],
        )?;
    }

    tx.commit()?;

    Ok(GraphifyImportStats {
        nodes_imported: parsed_nodes.len(),
        edges_imported: parsed_edges.len(),
    })
}

pub(crate) fn query_graph_neighbors(
    conn: &Connection,
    node_id: &str,
) -> Result<Vec<GraphNeighbor>, MemoryError> {
    let mut stmt = conn.prepare(
        "SELECT e.to_node, COALESCE(n.kind, 'unknown'), e.relation, e.provenance
         FROM graph_edges e
         LEFT JOIN graph_nodes n ON n.id = e.to_node
         WHERE e.from_node = ?1
         ORDER BY e.to_node ASC, e.relation ASC",
    )?;
    let rows = stmt.query_map(params![node_id], |r| {
        Ok(GraphNeighbor {
            node_id: r.get(0)?,
            kind: r.get(1)?,
            relation: r.get(2)?,
            provenance: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}
