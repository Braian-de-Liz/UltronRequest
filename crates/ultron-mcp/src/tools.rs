use async_trait::async_trait;
use chrono::SecondsFormat;
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ultron_storage::{SessionRecord, Store};
use uuid::Uuid;

pub const PROJECT_CONTEXT: &str = "project_context";
pub const AGENT_SESSION_STATUS: &str = "agent_session_status";

/// Descrição de uma ferramenta MCP. O esquema de entrada é gerado a partir do
/// tipo de argumentos; o de saída, do tipo de resultado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    pub output_schema: Value,
}

impl ToolSpec {
    /// Forma exigida por `tools/list`.
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.input_schema,
            "outputSchema": self.output_schema,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// Os argumentos não correspondem ao esquema: erro de protocolo.
    #[error("argumentos inválidos: {0}")]
    InvalidArguments(String),
    /// O recurso pedido não existe (a sessão, por exemplo).
    #[error("não encontrado: {0}")]
    NotFound(String),
    /// Falha de execução: vira resultado com `isError`, não erro de protocolo.
    #[error("falha ao executar a ferramenta: {0}")]
    Failed(String),
}

/// Resultado estruturado de uma ferramenta. O servidor também o entrega como
/// texto JSON, para clientes que só leem `content`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub structured: Value,
    /// Imagens anexadas ao resultado: (tipo MIME, base64).
    pub images: Vec<(String, String)>,
}

impl ToolOutput {
    pub fn new(structured: Value) -> Self {
        Self {
            structured,
            images: Vec::new(),
        }
    }

    /// Anexa uma imagem (o cliente a mostra ao modelo como `image`).
    pub fn with_image(mut self, mime_type: impl Into<String>, base64: impl Into<String>) -> Self {
        self.images.push((mime_type.into(), base64.into()));
        self
    }

    pub fn to_json(&self) -> Value {
        let mut content = vec![json!({
            "type": "text",
            "text": serde_json::to_string_pretty(&self.structured).unwrap_or_default(),
        })];
        content.extend(
            self.images
                .iter()
                .map(|(mime, data)| json!({ "type": "image", "data": data, "mimeType": mime })),
        );
        json!({
            "content": content,
            "structuredContent": self.structured,
            "isError": false,
        })
    }
}

/// Uma ferramenta executável pelo MCP Server.
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError>;
}

fn parse_args<T>(args: &Value) -> Result<T, ToolError>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_value(args.clone()).map_err(|err| ToolError::InvalidArguments(err.to_string()))
}

fn default_limit() -> u32 {
    10
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectContextArgs {
    /// Quantidade máxima de sessões recentes (1 a 50).
    #[serde(default = "default_limit")]
    pub limit: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SessionSummary {
    pub id: Uuid,
    pub title: String,
    pub state: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<&SessionRecord> for SessionSummary {
    fn from(record: &SessionRecord) -> Self {
        Self {
            id: record.id,
            title: record.title.clone(),
            state: record.state.clone(),
            created_at: record.created_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            updated_at: record.updated_at.to_rfc3339_opts(SecondsFormat::Secs, true),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProjectContextOutput {
    pub project: String,
    pub session_count: u64,
    pub sessions: Vec<SessionSummary>,
}

/// Contexto do projeto: quais sessões existem e em que estado estão. Serve
/// para o agente se situar sem acesso direto ao banco.
#[derive(Debug, Clone)]
pub struct ProjectContextTool {
    store: Store,
    project: String,
}

impl ProjectContextTool {
    pub fn new(store: Store, project: impl Into<String>) -> Self {
        Self {
            store,
            project: project.into(),
        }
    }
}

#[async_trait]
impl Tool for ProjectContextTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: PROJECT_CONTEXT,
            description: "Lista as sessões do Ultron, da mais recente para a mais antiga.",
            input_schema: serde_json::to_value(schema_for!(ProjectContextArgs))
                .unwrap_or_else(|_| json!({ "type": "object" })),
            output_schema: serde_json::to_value(schema_for!(ProjectContextOutput))
                .unwrap_or_else(|_| json!({ "type": "object" })),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let args: ProjectContextArgs = parse_args(&args)?;
        if !(1..=50).contains(&args.limit) {
            return Err(ToolError::InvalidArguments(
                "limit deve estar entre 1 e 50".to_owned(),
            ));
        }

        let mut sessions = self
            .store
            .list_sessions()
            .await
            .map_err(|err| ToolError::Failed(err.to_string()))?;
        // Ordem estável: mais recente primeiro, id como desempate.
        sessions.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        let session_count = u64::try_from(sessions.len()).unwrap_or(u64::MAX);
        sessions.truncate(args.limit as usize);

        let output = ProjectContextOutput {
            project: self.project.clone(),
            session_count,
            sessions: sessions.iter().map(SessionSummary::from).collect(),
        };
        Ok(ToolOutput::new(
            serde_json::to_value(output).map_err(|err| ToolError::Failed(err.to_string()))?,
        ))
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentSessionStatusArgs {
    /// Sessão do Ultron a consultar.
    pub session_id: Uuid,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSummary {
    pub provider_id: String,
    pub provider_session_id: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSessionStatusOutput {
    pub session: SessionSummary,
    pub message_count: u64,
    pub agents: Vec<AgentSummary>,
}

/// Estado de uma sessão: mensagens gravadas e sessões abertas nos provedores.
#[derive(Debug, Clone)]
pub struct AgentSessionStatusTool {
    store: Store,
}

impl AgentSessionStatusTool {
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

#[async_trait]
impl Tool for AgentSessionStatusTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: AGENT_SESSION_STATUS,
            description: "Mostra o estado de uma sessão, suas mensagens e as sessões de agentes vinculadas.",
            input_schema: serde_json::to_value(schema_for!(AgentSessionStatusArgs))
                .unwrap_or_else(|_| json!({ "type": "object" })),
            output_schema: serde_json::to_value(schema_for!(AgentSessionStatusOutput))
                .unwrap_or_else(|_| json!({ "type": "object" })),
        }
    }

    async fn call(&self, args: Value) -> Result<ToolOutput, ToolError> {
        let args: AgentSessionStatusArgs = parse_args(&args)?;

        let session = self
            .store
            .get_session(args.session_id)
            .await
            .map_err(|err| ToolError::Failed(err.to_string()))?
            .ok_or_else(|| ToolError::NotFound(format!("sessão {}", args.session_id)))?;
        let message_count = self
            .store
            .count_messages(args.session_id)
            .await
            .map_err(|err| ToolError::Failed(err.to_string()))?;
        let agents = self
            .store
            .list_agent_sessions(args.session_id)
            .await
            .map_err(|err| ToolError::Failed(err.to_string()))?
            .into_iter()
            .map(|record| AgentSummary {
                provider_id: record.provider_id,
                provider_session_id: record.provider_session_id,
                updated_at: record.updated_at.to_rfc3339_opts(SecondsFormat::Secs, true),
            })
            .collect();

        let output = AgentSessionStatusOutput {
            session: SessionSummary::from(&session),
            message_count,
            agents,
        };
        Ok(ToolOutput::new(
            serde_json::to_value(output).map_err(|err| ToolError::Failed(err.to_string()))?,
        ))
    }
}
