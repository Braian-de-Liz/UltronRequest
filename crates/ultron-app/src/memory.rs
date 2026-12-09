//! Memória ligada às conversas.
//!
//! - Motor Nativo: `VaultContext` injeta as notas relevantes no prompt de
//!   sistema de cada turno (`ContextProvider`).
//! - Claude Code: o servidor MCP do Ultron, em loopback com token, expõe
//!   `vault_search`, `vault_read` e o contexto do projeto. O app grava um
//!   `--mcp-config` com permissão restrita para o Claude Code se conectar.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::watch;
use ultron_core::ContextProvider;
use ultron_mcp::{
    LoopbackMcpServer, McpServer, ProjectScope, Tool, ToolError, ToolOutput, ToolSpec,
};
use ultron_memory::VaultIndex;
use ultron_storage::Store;
use uuid::Uuid;

pub type SharedVault = Arc<Mutex<VaultIndex>>;

/// Abre (ou cria) o índice do vault e o reconstrói a partir dos arquivos.
pub fn open_vault(vault_root: &Path, index_path: &Path) -> Result<(SharedVault, usize), String> {
    if !vault_root.is_dir() {
        return Err(format!("vault não encontrado: {}", vault_root.display()));
    }
    let mut index = VaultIndex::open(vault_root, index_path).map_err(|e| e.to_string())?;
    let stats = index.rebuild().map_err(|e| e.to_string())?;
    Ok((Arc::new(Mutex::new(index)), stats.notes_indexed))
}

fn lock(vault: &SharedVault) -> std::sync::MutexGuard<'_, VaultIndex> {
    vault.lock().unwrap_or_else(|e| e.into_inner())
}

/// Contexto de memória para o motor Nativo.
#[derive(Debug, Clone)]
pub struct VaultContext {
    vault: SharedVault,
    limit: usize,
}

impl VaultContext {
    pub fn new(vault: SharedVault) -> Self {
        Self { vault, limit: 4 }
    }
}

/// Palavras que não ajudam a achar notas.
const STOPWORDS: &[&str] = &[
    "a", "o", "as", "os", "um", "uma", "uns", "umas", "de", "do", "da", "dos", "das", "em", "no",
    "na", "nos", "nas", "por", "para", "pra", "com", "sem", "que", "qual", "quais", "quando",
    "onde", "como", "porque", "por que", "e", "ou", "mas", "se", "é", "foi", "ser", "está",
    "estão", "tem", "têm", "ao", "aos", "à", "às", "eu", "você", "voce", "me", "meu", "minha",
    "isso", "isto", "esse", "essa", "este", "esta", "aquele", "aquela", "sobre", "the", "is",
    "are", "what", "when", "how", "and", "or", "of", "to", "in", "on", "for",
];

/// Palavras-chave de uma pergunta em linguagem natural.
pub fn keywords(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in query.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let word = raw.trim_matches('-').to_lowercase();
        if word.chars().count() < 3 || STOPWORDS.contains(&word.as_str()) {
            continue;
        }
        if !out.contains(&word) {
            out.push(word);
        }
    }
    out.truncate(8);
    out
}

#[async_trait]
impl ContextProvider for VaultContext {
    async fn context_for(&self, _session_id: Uuid, query: &str) -> Option<String> {
        let words = keywords(query);
        if words.is_empty() {
            return None;
        }
        let vault = self.vault.clone();
        let limit = self.limit;
        // Busca cada palavra e prefere as notas que casam com mais delas.
        let hits = tokio::task::spawn_blocking(move || {
            let index = lock(&vault);
            let mut scored: Vec<(usize, usize, ultron_memory::SearchHit)> = Vec::new();
            for (order, word) in words.iter().enumerate() {
                for hit in index.vault_search(word, None, limit).unwrap_or_default() {
                    match scored
                        .iter_mut()
                        .find(|(_, _, h)| h.path == hit.path && h.heading == hit.heading)
                    {
                        Some(entry) => entry.0 += 1,
                        None => scored.push((1, order, hit)),
                    }
                }
            }
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            scored
                .into_iter()
                .take(limit)
                .map(|(_, _, hit)| hit)
                .collect::<Vec<_>>()
        })
        .await
        .ok()?;
        if hits.is_empty() {
            return None;
        }
        let mut out = String::from(
            "Notas do vault do usuário que podem ser relevantes (cite o caminho ao usar; \
             use vault_read para ler mais):",
        );
        for hit in hits {
            let heading = hit.heading.map(|h| format!(" › {h}")).unwrap_or_default();
            out.push_str(&format!(
                "\n- {}{heading} ({}): {}",
                hit.title, hit.path, hit.snippet
            ));
        }
        Some(out)
    }
}

/// `vault_search` exposto por MCP.
pub struct McpVaultSearch(pub SharedVault);
/// `vault_read` exposto por MCP.
pub struct McpVaultRead(pub SharedVault);

#[async_trait]
impl Tool for McpVaultSearch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: crate::tools::VAULT_SEARCH,
            description: "Busca nas notas do vault do usuário (memória de longo prazo do Ultron).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 25 },
                },
                "required": ["query"],
                "additionalProperties": false,
            }),
            output_schema: json!({ "type": "object" }),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .filter(|q| !q.trim().is_empty())
            .ok_or_else(|| ToolError::InvalidArguments("query é obrigatório".into()))?
            .to_owned();
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(8)
            .clamp(1, 25) as usize;
        let vault = self.0.clone();
        let hits =
            tokio::task::spawn_blocking(move || lock(&vault).vault_search(&query, None, limit))
                .await
                .map_err(|e| ToolError::Failed(e.to_string()))?
                .map_err(|e| ToolError::Failed(e.to_string()))?;
        Ok(ToolOutput::new(json!({ "hits": hits })))
    }
}

#[async_trait]
impl Tool for McpVaultRead {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: crate::tools::VAULT_READ,
            description: "Lê uma nota do vault (caminho relativo), opcionalmente só uma seção.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "note": { "type": "string" },
                    "heading": { "type": "string" },
                },
                "required": ["note"],
                "additionalProperties": false,
            }),
            output_schema: json!({ "type": "object" }),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let note = args
            .get("note")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::InvalidArguments("note é obrigatório".into()))?
            .to_owned();
        let heading = args
            .get("heading")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let vault = self.0.clone();
        let excerpt = tokio::task::spawn_blocking(move || {
            lock(&vault).vault_read(&note, heading.as_deref(), 64 * 1024)
        })
        .await
        .map_err(|e| ToolError::Failed(e.to_string()))?
        .map_err(|e| ToolError::NotFound(e.to_string()))?;
        Ok(ToolOutput::new(json!({
            "path": excerpt.path,
            "heading": excerpt.heading,
            "content": excerpt.content,
            "truncated": excerpt.truncated,
        })))
    }
}

/// Servidor MCP em execução.
#[derive(Debug)]
pub struct McpHandle {
    pub addr: SocketAddr,
    pub config_path: PathBuf,
    pub tools: Vec<String>,
    shutdown: watch::Sender<bool>,
}

impl Drop for McpHandle {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

#[cfg(test)]
mod tests {
    use super::keywords;

    #[test]
    fn keywords_drop_filler_words() {
        assert_eq!(keywords("Quando é o deploy?"), vec!["deploy"]);
        assert_eq!(
            keywords("como funciona o PolicyEngine do Ultron"),
            vec!["funciona", "policyengine", "ultron"]
        );
        assert!(keywords("é o que?").is_empty());
    }
}

#[derive(Serialize)]
struct ClaudeMcpConfig {
    #[serde(rename = "mcpServers")]
    mcp_servers: Value,
}

/// Sobe o servidor MCP do Ultron em 127.0.0.1 (porta livre) e grava o
/// `mcp-config.json` que o Claude Code recebe com `--mcp-config`.
pub async fn start_mcp(
    store: Store,
    project: &str,
    vault: Option<SharedVault>,
    desktop: Option<&crate::tools::AppTools>,
    data_dir: &Path,
) -> Result<McpHandle, String> {
    let mut allowed = vec![
        ultron_mcp::PROJECT_CONTEXT.to_owned(),
        ultron_mcp::AGENT_SESSION_STATUS.to_owned(),
    ];
    if vault.is_some() {
        allowed.push(crate::tools::VAULT_SEARCH.to_owned());
        allowed.push(crate::tools::VAULT_READ.to_owned());
    }
    let desktop_tools = desktop
        .map(crate::desktop_mcp::desktop_mcp_tools)
        .unwrap_or_default();
    allowed.extend(desktop_tools.iter().map(|t| t.spec().name.to_owned()));
    let mut server = McpServer::new(store, ProjectScope::new(project, allowed.clone()));
    if let Some(vault) = vault {
        server.register(Arc::new(McpVaultSearch(vault.clone())));
        server.register(Arc::new(McpVaultRead(vault)));
    }
    for tool in desktop_tools {
        server.register(tool);
    }

    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let loopback = LoopbackMcpServer::bind(
        SocketAddr::from(([127, 0, 0, 1], 0)),
        token.clone(),
        Arc::new(server),
    )
    .await
    .map_err(|e| e.to_string())?;
    let addr = loopback.local_addr();

    let config = ClaudeMcpConfig {
        mcp_servers: json!({
            "ultron": {
                "type": "http",
                "url": format!("http://{addr}/mcp"),
                "headers": { "Authorization": format!("Bearer {token}") },
            }
        }),
    };
    let config_path = data_dir.join("claude-mcp.json");
    write_private(
        &config_path,
        &serde_json::to_vec_pretty(&config).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("não foi possível gravar {}: {e}", config_path.display()))?;

    let (shutdown, rx) = watch::channel(false);
    tokio::spawn(async move {
        if let Err(err) = loopback.serve(rx).await {
            tracing::warn!(%err, "servidor MCP encerrou com erro");
        }
    });
    Ok(McpHandle {
        addr,
        config_path,
        tools: allowed,
        shutdown,
    })
}

/// Grava um arquivo legível só pelo dono (contém o token do MCP).
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        // `mode` só vale na criação: um arquivo antigo também fica restrito.
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(bytes)
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}
