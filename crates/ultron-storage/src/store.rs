use std::path::{Path, PathBuf};
use std::sync::mpsc;

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use tokio::sync::oneshot;
use ultron_events::Event;
use uuid::Uuid;

use crate::migrations::{MIGRATIONS, migrate};
use crate::{AgentSessionRecord, MessageRecord, SessionRecord, StoreError, StoredEvent};

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// Handle para o banco do Ultron. Clonável; todos os clones compartilham a
/// mesma thread de escrita, dona da única conexão.
#[derive(Debug, Clone)]
pub struct Store {
    jobs: mpsc::Sender<Job>,
}

impl Store {
    /// Abre (ou cria) o banco em `path`, em modo WAL, e aplica as migrações.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let path: PathBuf = path.as_ref().to_owned();
        Self::spawn(move || {
            let conn = Connection::open(&path)?;
            let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
            if !mode.eq_ignore_ascii_case("wal") {
                return Err(StoreError::InvalidData(format!(
                    "não foi possível ativar WAL (modo atual: {mode})"
                )));
            }
            conn.execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;
            Ok(conn)
        })
        .await
    }

    /// Banco em memória com o mesmo schema e migrações (fake padrão dos testes).
    pub async fn open_in_memory() -> Result<Self, StoreError> {
        Self::spawn(|| {
            let conn = Connection::open_in_memory()?;
            conn.execute_batch("PRAGMA foreign_keys = ON;")?;
            Ok(conn)
        })
        .await
    }

    async fn spawn(
        open: impl FnOnce() -> Result<Connection, StoreError> + Send + 'static,
    ) -> Result<Self, StoreError> {
        let (jobs, rx) = mpsc::channel::<Job>();
        let (ready_tx, ready_rx) = oneshot::channel();

        std::thread::Builder::new()
            .name("ultron-store-writer".into())
            .spawn(move || {
                let opened = open().and_then(|mut conn| {
                    migrate(&mut conn, MIGRATIONS)?;
                    Ok(conn)
                });
                let mut conn = match opened {
                    Ok(conn) => {
                        let _ = ready_tx.send(Ok(()));
                        conn
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                        return;
                    }
                };
                // Termina quando todos os handles do Store forem descartados.
                for job in rx {
                    job(&mut conn);
                }
            })
            .map_err(StoreError::Io)?;

        ready_rx.await.map_err(|_| StoreError::WriterGone)??;
        Ok(Self { jobs })
    }

    async fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Connection) -> Result<R, StoreError> + Send + 'static,
    ) -> Result<R, StoreError> {
        let (tx, rx) = oneshot::channel();
        self.jobs
            .send(Box::new(move |conn| {
                let _ = tx.send(f(conn));
            }))
            .map_err(|_| StoreError::WriterGone)?;
        rx.await.map_err(|_| StoreError::WriterGone)?
    }

    pub async fn journal_mode(&self) -> Result<String, StoreError> {
        self.call(|conn| Ok(conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?))
            .await
    }

    /// Copia um snapshot consistente do banco para `path` (que não pode existir).
    pub async fn backup_to(&self, path: impl AsRef<Path>) -> Result<(), StoreError> {
        let target = path
            .as_ref()
            .to_str()
            .ok_or_else(|| StoreError::InvalidData("caminho de backup não é UTF-8".into()))?
            .to_owned();
        self.call(move |conn| {
            conn.execute("VACUUM INTO ?1", params![target])?;
            Ok(())
        })
        .await
    }

    /// Grava o estado da sessão e, opcionalmente, o evento que descreve a
    /// mudança, na mesma transação.
    pub async fn save_session(
        &self,
        session: SessionRecord,
        event: Option<Event>,
    ) -> Result<(), StoreError> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO sessions (id, title, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET
                     title = excluded.title,
                     state = excluded.state,
                     updated_at = excluded.updated_at",
                params![
                    session.id.to_string(),
                    session.title,
                    session.state,
                    fmt_time(session.created_at),
                    fmt_time(session.updated_at),
                ],
            )?;
            if let Some(event) = &event {
                insert_event(&tx, event)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn get_session(&self, id: Uuid) -> Result<Option<SessionRecord>, StoreError> {
        self.call(move |conn| {
            conn.query_row(
                "SELECT id, title, state, created_at, updated_at FROM sessions WHERE id = ?1",
                params![id.to_string()],
                raw_session,
            )
            .optional()?
            .map(RawSession::parse)
            .transpose()
        })
        .await
    }

    /// Sessões em ordem de criação.
    pub async fn list_sessions(&self) -> Result<Vec<SessionRecord>, StoreError> {
        self.call(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, title, state, created_at, updated_at FROM sessions
                 ORDER BY created_at, id",
            )?;
            let rows = stmt.query_map([], raw_session)?;
            rows.map(|r| r.map_err(StoreError::from).and_then(RawSession::parse))
                .collect()
        })
        .await
    }

    /// Persiste o evento e retorna sua sequência. Reenviar o mesmo
    /// `event_id` não duplica: retorna a sequência original.
    pub async fn append_event(&self, event: Event) -> Result<u64, StoreError> {
        self.call(move |conn| insert_event(conn, &event)).await
    }

    /// Todos os eventos, em ordem de sequência.
    pub async fn list_events(&self) -> Result<Vec<StoredEvent>, StoreError> {
        self.call(|conn| {
            let mut stmt = conn.prepare(&format!("{EVENT_COLUMNS} ORDER BY sequence"))?;
            let rows = stmt.query_map([], raw_event)?;
            rows.map(|r| r.map_err(StoreError::from).and_then(RawEvent::parse))
                .collect()
        })
        .await
    }

    pub async fn list_events_by_correlation(
        &self,
        correlation_id: Uuid,
    ) -> Result<Vec<StoredEvent>, StoreError> {
        self.call(move |conn| {
            let mut stmt = conn.prepare(&format!(
                "{EVENT_COLUMNS} WHERE correlation_id = ?1 ORDER BY sequence"
            ))?;
            let rows = stmt.query_map(params![correlation_id.to_string()], raw_event)?;
            rows.map(|r| r.map_err(StoreError::from).and_then(RawEvent::parse))
                .collect()
        })
        .await
    }

    /// Grava a mensagem e os eventos que a acompanham na mesma transação.
    pub async fn append_message(
        &self,
        message: MessageRecord,
        events: Vec<Event>,
    ) -> Result<(), StoreError> {
        self.call(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO messages (id, session_id, role, content, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    message.id.to_string(),
                    message.session_id.to_string(),
                    message.role,
                    message.content,
                    fmt_time(message.created_at),
                ],
            )?;
            for event in &events {
                insert_event(&tx, event)?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    /// Mensagens da sessão em ordem de gravação.
    pub async fn list_messages(&self, session_id: Uuid) -> Result<Vec<MessageRecord>, StoreError> {
        self.call(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, session_id, role, content, created_at FROM messages
                 WHERE session_id = ?1 ORDER BY rowid",
            )?;
            let rows = stmt.query_map(params![session_id.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            rows.map(|row| {
                let (id, session_id, role, content, created_at) = row?;
                Ok(MessageRecord {
                    id: parse_uuid(&id)?,
                    session_id: parse_uuid(&session_id)?,
                    role,
                    content,
                    created_at: parse_time(&created_at)?,
                })
            })
            .collect()
        })
        .await
    }

    /// Cria ou atualiza o vínculo entre a sessão do Ultron e a do provedor.
    pub async fn save_agent_session(&self, record: AgentSessionRecord) -> Result<(), StoreError> {
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO agent_sessions
                     (session_id, provider_id, provider_session_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (session_id, provider_id) DO UPDATE SET
                     provider_session_id = excluded.provider_session_id,
                     updated_at = excluded.updated_at",
                params![
                    record.session_id.to_string(),
                    record.provider_id,
                    record.provider_session_id,
                    fmt_time(record.created_at),
                    fmt_time(record.updated_at),
                ],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn get_agent_session(
        &self,
        session_id: Uuid,
        provider_id: &str,
    ) -> Result<Option<AgentSessionRecord>, StoreError> {
        let provider_id = provider_id.to_owned();
        self.call(move |conn| {
            let row = conn
                .query_row(
                    "SELECT provider_session_id, created_at, updated_at FROM agent_sessions
                     WHERE session_id = ?1 AND provider_id = ?2",
                    params![session_id.to_string(), provider_id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?;
            row.map(|(provider_session_id, created_at, updated_at)| {
                Ok(AgentSessionRecord {
                    session_id,
                    provider_id,
                    provider_session_id,
                    created_at: parse_time(&created_at)?,
                    updated_at: parse_time(&updated_at)?,
                })
            })
            .transpose()
        })
        .await
    }

    /// Todas as sessões de agentes vinculadas a uma sessão do Ultron, por
    /// provedor. Usado pelo MCP Server para responder `agent_session_status`.
    pub async fn list_agent_sessions(
        &self,
        session_id: Uuid,
    ) -> Result<Vec<AgentSessionRecord>, StoreError> {
        self.call(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT provider_id, provider_session_id, created_at, updated_at
                 FROM agent_sessions WHERE session_id = ?1 ORDER BY provider_id",
            )?;
            let rows = stmt.query_map(params![session_id.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            rows.map(|row| {
                let (provider_id, provider_session_id, created_at, updated_at) = row?;
                Ok(AgentSessionRecord {
                    session_id,
                    provider_id,
                    provider_session_id,
                    created_at: parse_time(&created_at)?,
                    updated_at: parse_time(&updated_at)?,
                })
            })
            .collect()
        })
        .await
    }

    /// Quantidade de mensagens da sessão, sem carregar o conteúdo.
    pub async fn count_messages(&self, session_id: Uuid) -> Result<u64, StoreError> {
        self.call(move |conn| {
            let count: i64 = conn.query_row(
                "SELECT COUNT(*) FROM messages WHERE session_id = ?1",
                params![session_id.to_string()],
                |r| r.get(0),
            )?;
            u64::try_from(count).map_err(|_| StoreError::InvalidData("contagem negativa".into()))
        })
        .await
    }
}

const EVENT_COLUMNS: &str = "SELECT sequence, event_id, event_type, timestamp, correlation_id,
        causation_id, source, payload FROM events";

fn insert_event(conn: &Connection, event: &Event) -> Result<u64, StoreError> {
    conn.execute(
        "INSERT INTO events
             (event_id, event_type, timestamp, correlation_id, causation_id, source, payload)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (event_id) DO NOTHING",
        params![
            event.event_id.to_string(),
            event.event_type,
            fmt_time(event.timestamp),
            event.correlation_id.to_string(),
            event.causation_id.map(|id| id.to_string()),
            serde_json::to_string(&event.source)?,
            serde_json::to_string(&event.payload)?,
        ],
    )?;
    let sequence: i64 = conn.query_row(
        "SELECT sequence FROM events WHERE event_id = ?1",
        params![event.event_id.to_string()],
        |r| r.get(0),
    )?;
    u64::try_from(sequence).map_err(|_| StoreError::InvalidData("sequência negativa".into()))
}

/// Formato fixo (nanossegundos, `Z`) para que a ordem do texto seja a ordem do tempo.
fn fmt_time(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn parse_time(text: &str) -> Result<DateTime<Utc>, StoreError> {
    DateTime::parse_from_rfc3339(text)
        .map(|t| t.with_timezone(&Utc))
        .map_err(|e| StoreError::InvalidData(format!("timestamp {text:?}: {e}")))
}

fn parse_uuid(text: &str) -> Result<Uuid, StoreError> {
    Uuid::parse_str(text).map_err(|e| StoreError::InvalidData(format!("uuid {text:?}: {e}")))
}

struct RawSession {
    id: String,
    title: String,
    state: String,
    created_at: String,
    updated_at: String,
}

fn raw_session(row: &Row<'_>) -> rusqlite::Result<RawSession> {
    Ok(RawSession {
        id: row.get(0)?,
        title: row.get(1)?,
        state: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

impl RawSession {
    fn parse(self) -> Result<SessionRecord, StoreError> {
        Ok(SessionRecord {
            id: parse_uuid(&self.id)?,
            title: self.title,
            state: self.state,
            created_at: parse_time(&self.created_at)?,
            updated_at: parse_time(&self.updated_at)?,
        })
    }
}

struct RawEvent {
    sequence: i64,
    event_id: String,
    event_type: String,
    timestamp: String,
    correlation_id: String,
    causation_id: Option<String>,
    source: String,
    payload: String,
}

fn raw_event(row: &Row<'_>) -> rusqlite::Result<RawEvent> {
    Ok(RawEvent {
        sequence: row.get(0)?,
        event_id: row.get(1)?,
        event_type: row.get(2)?,
        timestamp: row.get(3)?,
        correlation_id: row.get(4)?,
        causation_id: row.get(5)?,
        source: row.get(6)?,
        payload: row.get(7)?,
    })
}

impl RawEvent {
    fn parse(self) -> Result<StoredEvent, StoreError> {
        let mut event = Event::new(
            parse_uuid(&self.event_id)?,
            self.event_type,
            parse_time(&self.timestamp)?,
            parse_uuid(&self.correlation_id)?,
            serde_json::from_str(&self.source)?,
            serde_json::from_str(&self.payload)?,
        );
        event.causation_id = self.causation_id.as_deref().map(parse_uuid).transpose()?;
        Ok(StoredEvent {
            sequence: u64::try_from(self.sequence)
                .map_err(|_| StoreError::InvalidData("sequência negativa".into()))?,
            event,
        })
    }
}
