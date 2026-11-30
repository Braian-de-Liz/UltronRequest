use std::path::PathBuf;
use std::time::Duration;

use serde_json::json;
use ultron_events::{Event, EventBus, EventSource, types};
use ultron_storage::Store;
use uuid::Uuid;

use crate::{ChatService, CoreError, Ports, SessionManager};

/// Configuração mínima do Core. Nada aqui exige rede, provedor ou vault.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    /// Diretório de dados do Ultron (banco SQLite e afins).
    pub data_dir: PathBuf,
    /// Capacidade do Event Bus em memória.
    pub event_capacity: usize,
    /// Tempo máximo de um turno de agente. Um provedor travado não pode
    /// prender a sessão para sempre (achado A7).
    pub turn_timeout: Duration,
}

impl CoreConfig {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            event_capacity: 1024,
            turn_timeout: Duration::from_secs(15 * 60),
        }
    }

    pub fn database_path(&self) -> PathBuf {
        self.data_dir.join("ultron.db")
    }
}

/// O Core em execução.
#[derive(Debug, Clone)]
pub struct UltronCore {
    store: Store,
    bus: EventBus,
    sessions: SessionManager,
    chat: ChatService,
    ports: Ports,
    run_id: Uuid,
}

impl UltronCore {
    /// Inicia o Core: abre o banco, recupera sessões interrompidas e emite
    /// `system.started`.
    pub async fn start(config: CoreConfig, ports: Ports) -> Result<Self, CoreError> {
        std::fs::create_dir_all(&config.data_dir)?;
        let store = Store::open(config.database_path()).await?;
        let bus = EventBus::new(config.event_capacity);
        let sessions = SessionManager::new(store.clone(), bus.clone(), ports.clone());
        let run_id = ports.ids.new_id();

        let interrupted = sessions.interrupt_active("core_restart").await?;
        let chat = ChatService::new(
            store.clone(),
            bus.clone(),
            ports.clone(),
            sessions.clone(),
            config.turn_timeout,
        );

        let core = Self {
            store,
            bus,
            sessions,
            chat,
            ports,
            run_id,
        };
        core.emit_system(
            types::SYSTEM_STARTED,
            json!({
                "interrupted_sessions": interrupted
                    .iter()
                    .map(Uuid::to_string)
                    .collect::<Vec<_>>(),
            }),
        )
        .await?;
        tracing::info!(run_id = %run_id, interrupted = interrupted.len(), "core iniciado");
        Ok(core)
    }

    pub fn sessions(&self) -> &SessionManager {
        &self.sessions
    }

    /// Conversa com os agentes registrados.
    pub fn chat(&self) -> &ChatService {
        &self.chat
    }

    pub fn events(&self) -> &EventBus {
        &self.bus
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn ports(&self) -> &Ports {
        &self.ports
    }

    /// Identificador desta execução do Core (correlação dos eventos `system.*`).
    pub fn run_id(&self) -> Uuid {
        self.run_id
    }

    /// Emite `system.stopped` e encerra.
    pub async fn shutdown(self) -> Result<(), CoreError> {
        self.emit_system(types::SYSTEM_STOPPED, json!({})).await?;
        tracing::info!(run_id = %self.run_id, "core encerrado");
        Ok(())
    }

    async fn emit_system(
        &self,
        event_type: &str,
        payload: serde_json::Value,
    ) -> Result<(), CoreError> {
        let event = Event::new(
            self.ports.ids.new_id(),
            event_type,
            self.ports.clock.now(),
            self.run_id,
            EventSource::System,
            payload,
        );
        self.store.append_event(event.clone()).await?;
        self.bus.publish(event);
        Ok(())
    }
}
