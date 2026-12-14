//! Formatos trocados com a interface (camelCase, como o TypeScript espera).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ultron_core::{ApprovalRequest, ChatMessage, INTERRUPTED_MARKER, Role, Session};
use ultron_events::Event;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDto {
    pub id: Uuid,
    pub title: String,
    pub state: String,
    pub created_at: String,
    pub updated_at: String,
}

impl From<Session> for SessionDto {
    fn from(s: Session) -> Self {
        Self {
            id: s.id,
            title: s.title,
            state: s.state.as_str().to_owned(),
            created_at: s.created_at.to_rfc3339(),
            updated_at: s.updated_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    pub id: Uuid,
    pub session_id: Uuid,
    pub role: String,
    pub text: String,
    pub created_at: String,
    /// O turno não terminou normalmente (resposta parcial + motivo).
    pub interrupted: bool,
}

impl From<ChatMessage> for MessageDto {
    fn from(m: ChatMessage) -> Self {
        Self {
            interrupted: m.role == Role::Assistant && m.content.contains(INTERRUPTED_MARKER),
            id: m.id,
            session_id: m.session_id,
            role: m.role.as_str().to_owned(),
            text: m.content,
            created_at: m.created_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDto {
    pub id: String,
    pub name: String,
    /// `agent` (Claude Code, Kiro) ou `native` (motor do Ultron).
    pub kind: String,
    pub available: bool,
    pub detail: String,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub configured: bool,
    pub available: bool,
    pub notes: usize,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub stt: bool,
    pub tts: bool,
    pub detail: String,
    /// O Ultron consegue baixar a transcrição sozinho (`install_voice`).
    #[serde(default)]
    pub can_install: bool,
    /// Baixando agora.
    #[serde(default)]
    pub installing: bool,
    /// Voz de saída em uso: `system`, `piper` ou `custom` (`tts_command`).
    #[serde(default)]
    pub tts_engine: String,
    /// O Ultron consegue instalar ou usar o Piper neste sistema.
    #[serde(default)]
    pub piper_available: bool,
    /// Piper e a voz já estão baixados.
    #[serde(default)]
    pub piper_installed: bool,
    /// Baixando o Piper agora.
    #[serde(default)]
    pub piper_installing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub project: String,
    pub project_root: String,
    /// Onde o Ultron pode mexer em arquivos.
    #[serde(default)]
    pub folders: FoldersDto,
    pub data_dir: String,
    pub profile: String,
    pub providers: Vec<ProviderDto>,
    pub vault: VaultStatus,
    pub mcp: Option<String>,
    pub voice: VoiceStatus,
    pub desktop_windows: bool,
    /// Dá para digitar e clicar em outras janelas neste sistema.
    pub desktop_input: bool,
    /// Programas com CLI do CLI-Anything (`cli-anything-<nome>`) no PATH,
    /// disponíveis para o motor Nativo.
    #[serde(default)]
    pub cli_tools: Vec<String>,
    /// Servidores MCP externos ligados ao Ultron.
    #[serde(default)]
    pub mcp_servers: Vec<McpServerDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerDto {
    pub name: String,
    pub connected: bool,
    pub tools: usize,
    pub detail: String,
    /// `stdio` (programa local) ou `http`.
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoldersDto {
    /// Todas as pastas liberadas (a pessoal e as extras).
    pub roots: Vec<String>,
    /// As extras, que o usuário pode tirar.
    pub extra: Vec<String>,
    /// Quantas pastas protegidas (segredos, dados do Ultron) há dentro.
    pub protected: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDto {
    pub reply: String,
}

/// Resultado da parada de emergência.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmergencyStopDto {
    /// Turnos cancelados.
    pub cancelled: usize,
    /// Pedidos de aprovação negados.
    pub denied: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDto {
    pub id: Uuid,
    pub session_id: Uuid,
    pub provider_id: String,
    pub tool: String,
    pub input: Value,
    pub call_hash: String,
    pub reason: String,
    /// Aceita aprovação com prazo (sem efeito externo).
    #[serde(default)]
    pub grantable: bool,
    /// Programa e título da janela onde a ação cairia.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

impl From<ApprovalRequest> for ApprovalDto {
    fn from(r: ApprovalRequest) -> Self {
        Self {
            id: r.approval_id,
            session_id: r.session_id,
            provider_id: r.provider_id,
            tool: r.tool,
            input: r.input,
            call_hash: r.call_hash,
            reason: r.reason,
            grantable: false,
            target: r.target,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditDto {
    pub id: String,
    pub timestamp: String,
    pub kind: String,
    pub provider_id: String,
    pub summary: String,
    pub decision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiEvent {
    pub id: Uuid,
    pub kind: String,
    pub session_id: Uuid,
    pub timestamp: String,
    pub provider_id: Option<String>,
    pub payload: Value,
}

impl From<&Event> for UiEvent {
    fn from(e: &Event) -> Self {
        let provider_id = match &e.source {
            ultron_events::EventSource::Provider { id } => Some(id.clone()),
            _ => e
                .payload
                .get("provider_id")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        Self {
            id: e.event_id,
            kind: e.event_type.clone(),
            session_id: e.correlation_id,
            timestamp: e.timestamp.to_rfc3339(),
            provider_id,
            payload: e.payload.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNodeDto {
    pub id: String,
    pub label: String,
    pub group: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphEdgeDto {
    pub from: String,
    pub to: String,
    pub relation: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphDto {
    pub available: bool,
    pub nodes: Vec<GraphNodeDto>,
    pub edges: Vec<GraphEdgeDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechDto {
    pub sentences: usize,
    pub interrupted: bool,
}

/// Aprovação com prazo em vigor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrantDto {
    pub session_id: Uuid,
    pub provider_id: String,
    pub tool: String,
    pub until: String,
    pub until_label: String,
}

/// Item da agenda para a interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgendaItemDto {
    pub id: Uuid,
    pub short_id: String,
    pub kind: String,
    pub text: String,
    pub due: String,
    pub due_label: String,
    pub repeat: String,
    pub repeat_label: String,
    pub origin: String,
}

impl From<crate::agenda::AgendaItem> for AgendaItemDto {
    fn from(item: crate::agenda::AgendaItem) -> Self {
        let kind = match item.kind {
            crate::agenda::AgendaKind::Reminder => "reminder",
            crate::agenda::AgendaKind::Task => "task",
        };
        Self {
            id: item.id,
            short_id: item.short_id(),
            kind: kind.to_owned(),
            text: item.text.clone(),
            due: item.due.to_rfc3339(),
            due_label: crate::agenda::format_local(item.due),
            repeat: serde_json::to_value(item.repeat)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default(),
            repeat_label: item.repeat.label().to_owned(),
            origin: item.origin,
        }
    }
}
