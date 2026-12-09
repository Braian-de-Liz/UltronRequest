//! Adaptador do Claude Code (Plano Diretor, 4.3): processo oficial, saída
//! `stream-json` (TDD.md, Fase 2).
//!
//! Um processo por turno. O primeiro turno usa `--session-id` com o id gerado
//! pelo Ultron; os seguintes usam `--resume`. O processo é morto no
//! cancelamento e o canal de eventos fecha quando ele morre no meio do turno.
//! Eventos desconhecidos e linhas inválidas são registrados e ignorados; linha
//! grande demais e silêncio além do limite viram falha controlada.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    AgentCapabilities, AgentEvent, AgentEventSender, AgentMessage, AgentProvider, AgentSession,
    ProviderError, ProviderMode, ProviderResult, SessionConfig, event_channel,
};

/// Identificador estável do provedor.
pub const CLAUDE_CODE_ID: &str = "claude-code";

/// Configuração do processo do Claude Code.
#[derive(Debug, Clone)]
pub struct ClaudeCodeConfig {
    /// Binário oficial (ou o `fake-claude` nos testes de contrato).
    pub executable: PathBuf,
    /// Argumentos extras repassados ao CLI.
    pub extra_args: Vec<String>,
    /// Arquivos de settings repassados com `--settings` (hooks, permissões).
    pub settings_files: Vec<PathBuf>,
    /// Variáveis de ambiente adicionais do processo.
    pub env: Vec<(String, String)>,
    /// Pasta em que o CLI roda (a raiz do projeto). Sem ela, herda a do app.
    pub working_dir: Option<PathBuf>,
    /// Tempo máximo de um turno (silêncio prolongado vira falha controlada).
    pub turn_timeout: Duration,
    /// Tempo de espera pelo encerramento do processo depois do `result`.
    pub exit_timeout: Duration,
    /// Tamanho máximo de uma linha de `stream-json`.
    pub max_line_bytes: usize,
    /// Quanto do stderr é preservado na mensagem de falha.
    pub max_stderr_bytes: usize,
}

impl Default for ClaudeCodeConfig {
    fn default() -> Self {
        Self {
            executable: PathBuf::from("claude"),
            extra_args: Vec::new(),
            settings_files: Vec::new(),
            env: Vec::new(),
            working_dir: None,
            turn_timeout: Duration::from_secs(600),
            exit_timeout: Duration::from_secs(5),
            max_line_bytes: 8 * 1024 * 1024,
            max_stderr_bytes: 8 * 1024,
        }
    }
}

#[derive(Debug)]
struct SessionState {
    sender: AgentEventSender,
    ultron_session_id: Option<Uuid>,
    cancel: Arc<Notify>,
    busy: bool,
    started: bool,
    generation: u64,
}

#[derive(Debug, Default)]
struct Inner {
    sessions: Mutex<HashMap<String, SessionState>>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, SessionState>> {
        self.sessions.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Provedor de agente sobre o CLI oficial do Claude Code.
#[derive(Debug)]
pub struct ClaudeCodeProvider {
    config: Arc<ClaudeCodeConfig>,
    inner: Arc<Inner>,
}

impl ClaudeCodeProvider {
    pub fn new(config: ClaudeCodeConfig) -> Self {
        Self {
            config: Arc::new(config),
            inner: Arc::new(Inner::default()),
        }
    }

    /// Conveniência para o binário padrão.
    pub fn with_executable(executable: impl Into<PathBuf>) -> Self {
        Self::new(ClaudeCodeConfig {
            executable: executable.into(),
            ..ClaudeCodeConfig::default()
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, SessionState>> {
        self.inner.lock()
    }

    fn open(&self, session_id: String, started: bool) -> AgentSession {
        let (sender, events) = event_channel(256);
        self.lock().insert(
            session_id.clone(),
            SessionState {
                sender,
                ultron_session_id: None,
                cancel: Arc::new(Notify::new()),
                busy: false,
                started,
                generation: 0,
            },
        );
        AgentSession { session_id, events }
    }

    fn mark_started(&self, session_id: &str, generation: u64) {
        let mut sessions = self.lock();
        if let Some(state) = sessions.get_mut(session_id)
            && state.generation == generation
        {
            state.started = true;
        }
    }

    fn command(&self, session_id: &str, started: bool, text: &str) -> Command {
        let mut command = crate::launch::command_for(&self.config.executable);
        command
            .arg("-p")
            .arg(text)
            .args([
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
            ])
            .args(if started {
                ["--resume", session_id]
            } else {
                ["--session-id", session_id]
            })
            .args(&self.config.extra_args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for settings in &self.config.settings_files {
            command.arg("--settings").arg(settings);
        }
        for (key, value) in &self.config.env {
            command.env(key, value);
        }
        if let Some(dir) = &self.config.working_dir {
            command.current_dir(dir);
        }
        command
    }
}

#[async_trait]
impl AgentProvider for ClaudeCodeProvider {
    fn id(&self) -> &str {
        CLAUDE_CODE_ID
    }

    fn mode(&self) -> ProviderMode {
        ProviderMode::Managed
    }

    async fn initialize(&self) -> ProviderResult<()> {
        // A verificação de versão do CLI entra na Fase 0/2 live; o adaptador
        // não deve impedir o Core de subir quando o binário está ausente.
        Ok(())
    }

    async fn capabilities(&self) -> ProviderResult<AgentCapabilities> {
        Ok(AgentCapabilities {
            streaming: true,
            session_resume: true,
            interactive_input: false,
            permission_requests: false,
            structured_events: true,
            image_input: false,
            tool_observation: true,
            hooks: false,
            mcp_support: false,
        })
    }

    async fn create_session(&self, config: SessionConfig) -> ProviderResult<AgentSession> {
        let session_id = Uuid::now_v7().to_string();
        tracing::debug!(
            provider_session_id = %session_id,
            ultron_session_id = %config.ultron_session_id,
            "sessão do Claude Code criada"
        );
        let session = self.open(session_id, false);
        self.bind_ultron_session(&session.session_id, config.ultron_session_id);
        Ok(session)
    }

    fn bind_ultron_session(&self, provider_session_id: &str, ultron_session_id: Uuid) {
        if let Some(state) = self.lock().get_mut(provider_session_id) {
            state.ultron_session_id = Some(ultron_session_id);
        }
    }

    async fn send_message(&self, session_id: &str, message: AgentMessage) -> ProviderResult<()> {
        let (sender, cancel, generation, started, ultron_session_id) = {
            let mut sessions = self.lock();
            let state = sessions
                .get_mut(session_id)
                .ok_or_else(|| ProviderError::SessionNotFound(session_id.to_owned()))?;
            if state.busy {
                return Err(ProviderError::Protocol(format!(
                    "já existe um turno em andamento na sessão {session_id}"
                )));
            }
            state.busy = true;
            state.generation += 1;
            (
                state.sender.clone(),
                state.cancel.clone(),
                state.generation,
                state.started,
                state.ultron_session_id,
            )
        };

        let mut command = self.command(session_id, started, &message.text);
        if let Some(id) = ultron_session_id {
            // Lido pelo `ultron-hook` para auditar na sessão certa.
            command.env("ULTRON_SESSION_ID", id.to_string());
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(err) => {
                finish(&self.inner, session_id, generation, true);
                return Err(ProviderError::Process(format!(
                    "não foi possível iniciar {:?}: {err}",
                    self.config.executable
                )));
            }
        };
        self.mark_started(session_id, generation);

        tokio::spawn(run_turn(
            self.inner.clone(),
            self.config.clone(),
            child,
            session_id.to_owned(),
            generation,
            sender,
            cancel,
        ));
        Ok(())
    }

    async fn cancel(&self, session_id: &str) -> ProviderResult<()> {
        let sessions = self.lock();
        let state = sessions
            .get(session_id)
            .ok_or_else(|| ProviderError::SessionNotFound(session_id.to_owned()))?;
        if state.busy {
            state.cancel.notify_one();
        }
        Ok(())
    }

    async fn resume(&self, session_id: &str) -> ProviderResult<AgentSession> {
        tracing::debug!(provider_session_id = %session_id, "retomando sessão do Claude Code");
        Ok(self.open(session_id.to_owned(), true))
    }

    async fn shutdown(&self) -> ProviderResult<()> {
        self.lock().clear();
        Ok(())
    }
}

/// Fim de um turno observado pelo processo.
enum End {
    Completed,
    Failed(String),
    Cancelled,
    /// O processo morreu sem `result`.
    Died,
    /// Falha controlada (timeout, linha grande, saída indisponível).
    Killed(String),
}

async fn run_turn(
    inner: Arc<Inner>,
    config: Arc<ClaudeCodeConfig>,
    mut child: Child,
    session_id: String,
    generation: u64,
    sender: AgentEventSender,
    cancel: Arc<Notify>,
) {
    let stdout = child.stdout.take();
    let stderr_task = child
        .stderr
        .take()
        .map(|stderr| tokio::spawn(drain_stderr(stderr, config.max_stderr_bytes)));

    let end = match stdout {
        Some(stdout) => read_turn(stdout, &sender, &cancel, &config).await,
        None => End::Killed("stdout do processo não disponível".to_owned()),
    };

    match end {
        End::Completed => {
            // Encerra o processo antes de liberar o próximo turno: a próxima
            // mensagem usa `--resume` e a sessão já deve estar fechada.
            wait_for_exit(&mut child, config.exit_timeout).await;
            finish(&inner, &session_id, generation, true);
            let _ = take_stderr(stderr_task, config.exit_timeout).await;
            let _ = sender.send(AgentEvent::TurnCompleted).await;
        }
        End::Failed(message) => {
            wait_for_exit(&mut child, config.exit_timeout).await;
            finish(&inner, &session_id, generation, true);
            let stderr = take_stderr(stderr_task, config.exit_timeout).await;
            let _ = sender
                .send(AgentEvent::Failed {
                    message: with_stderr(message, &stderr),
                })
                .await;
        }
        End::Killed(message) => {
            kill(&mut child).await;
            finish(&inner, &session_id, generation, true);
            let stderr = take_stderr(stderr_task, config.exit_timeout).await;
            let _ = sender
                .send(AgentEvent::Failed {
                    message: with_stderr(message, &stderr),
                })
                .await;
        }
        End::Cancelled => {
            kill(&mut child).await;
            finish(&inner, &session_id, generation, false);
            let _ = take_stderr(stderr_task, config.exit_timeout).await;
            let _ = sender.send(AgentEvent::Cancelled).await;
        }
        End::Died => {
            kill(&mut child).await;
            finish(&inner, &session_id, generation, false);
            drop(stderr_task);
        }
    }
}

/// Coleta o stderr já encerrado; se o processo ainda não fechou o pipe, não
/// bloqueia o turno além do prazo.
async fn take_stderr(task: Option<tokio::task::JoinHandle<String>>, timeout: Duration) -> String {
    match task {
        Some(task) => match tokio::time::timeout(timeout, task).await {
            Ok(Ok(text)) => text,
            _ => String::new(),
        },
        None => String::new(),
    }
}

async fn read_turn(
    stdout: ChildStdout,
    sender: &AgentEventSender,
    cancel: &Notify,
    config: &ClaudeCodeConfig,
) -> End {
    let mut reader = BufReader::new(stdout);
    let deadline = tokio::time::Instant::now() + config.turn_timeout;
    let mut parser = TurnParser::default();

    loop {
        tokio::select! {
            _ = cancel.notified() => return End::Cancelled,
            line = read_line_capped(&mut reader, config.max_line_bytes) => {
                match line {
                    Ok(Some(line)) => {
                        if let Some(end) = parser.handle(&line, sender).await {
                            return end;
                        }
                    }
                    Ok(None) => return End::Died,
                    Err(err) => return End::Killed(format!("stream-json inválido: {err}")),
                }
            }
            _ = tokio::time::sleep_until(deadline) => {
                return End::Killed(format!(
                    "sem fim de turno após {:?}",
                    config.turn_timeout
                ));
            }
        }
    }
}

#[derive(Debug, Default)]
struct TurnParser {
    saw_delta: bool,
}

impl TurnParser {
    async fn handle(&mut self, line: &str, sender: &AgentEventSender) -> Option<End> {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            tracing::warn!(line, "linha stream-json inválida ignorada");
            return None;
        };
        let kind = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match kind {
            "system" => {
                if value.get("subtype").and_then(Value::as_str) == Some("init")
                    && let Some(id) = value.get("session_id").and_then(Value::as_str)
                {
                    tracing::debug!(provider_session_id = id, "sessão do Claude Code iniciada");
                }
                None
            }
            "stream_event" => {
                if let Some(text) = value.pointer("/event/delta/text").and_then(Value::as_str) {
                    self.saw_delta = true;
                    return self
                        .send(
                            sender,
                            AgentEvent::TextDelta {
                                text: text.to_owned(),
                            },
                        )
                        .await;
                }
                None
            }
            "assistant" => {
                let mut events = Vec::new();
                for block in content_blocks(&value) {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") if !self.saw_delta => {
                            if let Some(text) = block.get("text").and_then(Value::as_str) {
                                events.push(AgentEvent::TextDelta {
                                    text: text.to_owned(),
                                });
                            }
                        }
                        Some("tool_use") => events.push(AgentEvent::ToolStarted {
                            call_id: string_field(block, "id"),
                            name: string_field(block, "name"),
                            input: block.get("input").cloned().unwrap_or(Value::Null),
                        }),
                        _ => {}
                    }
                }
                self.send_all(sender, events).await
            }
            "user" => {
                let mut events = Vec::new();
                for block in content_blocks(&value) {
                    if block.get("type").and_then(Value::as_str) == Some("tool_result") {
                        events.push(AgentEvent::ToolCompleted {
                            call_id: string_field(block, "tool_use_id"),
                            output: block.get("content").cloned().unwrap_or(Value::Null),
                            is_error: block
                                .get("is_error")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                        });
                    }
                }
                self.send_all(sender, events).await
            }
            "result" => {
                let is_error = value
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                    || value.get("subtype").and_then(Value::as_str) != Some("success");
                if is_error {
                    Some(End::Failed(
                        value
                            .get("result")
                            .and_then(Value::as_str)
                            .unwrap_or("turno do Claude Code falhou")
                            .to_owned(),
                    ))
                } else {
                    Some(End::Completed)
                }
            }
            other => {
                tracing::debug!(
                    event_type = other,
                    "evento stream-json desconhecido ignorado"
                );
                None
            }
        }
    }

    async fn send_all(&self, sender: &AgentEventSender, events: Vec<AgentEvent>) -> Option<End> {
        for event in events {
            if let Some(end) = self.send(sender, event).await {
                return Some(end);
            }
        }
        None
    }

    async fn send(&self, sender: &AgentEventSender, event: AgentEvent) -> Option<End> {
        if sender.send(event).await.is_err() {
            return Some(End::Died);
        }
        None
    }
}

fn content_blocks(value: &Value) -> &[Value] {
    value
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn string_field(value: &Value, field: &str) -> String {
    value
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn with_stderr(message: String, stderr: &str) -> String {
    let stderr = stderr.trim();
    if stderr.is_empty() {
        message
    } else {
        format!("{message} (stderr: {stderr})")
    }
}

async fn read_line_capped(
    reader: &mut BufReader<ChildStdout>,
    max: usize,
) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(position) = available.iter().position(|&b| b == b'\n') {
            buf.extend_from_slice(&available[..=position]);
            reader.consume(position + 1);
            break;
        }
        let len = available.len();
        buf.extend_from_slice(available);
        reader.consume(len);
        if buf.len() > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("linha maior que {max} bytes"),
            ));
        }
    }
    if buf.len() > max {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("linha maior que {max} bytes"),
        ));
    }
    let text = String::from_utf8_lossy(&buf);
    Ok(Some(text.trim_end_matches(['\r', '\n']).to_owned()))
}

async fn drain_stderr(mut stderr: ChildStderr, max: usize) -> String {
    let mut collected = String::new();
    let mut buf = [0u8; 4096];
    loop {
        match stderr.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                if collected.len() < max {
                    let room = max - collected.len();
                    let take = room.min(read);
                    collected.push_str(&String::from_utf8_lossy(&buf[..take]));
                }
            }
        }
    }
    collected
}

async fn wait_for_exit(child: &mut Child, timeout: Duration) {
    if tokio::time::timeout(timeout, child.wait()).await.is_err() {
        kill(child).await;
    }
}

async fn kill(child: &mut Child) {
    let _ = child.kill().await;
    let _ = child.wait().await;
}

/// Mantém a sessão viva (para retomada) ou a descarta, sem apagar o estado de
/// um turno mais novo que possa ter começado depois.
fn finish(inner: &Inner, session_id: &str, generation: u64, keep: bool) {
    let mut sessions = inner.lock();
    let current = sessions
        .get(session_id)
        .map(|state| state.generation == generation)
        .unwrap_or(false);
    if !current {
        return;
    }
    if keep {
        if let Some(state) = sessions.get_mut(session_id) {
            state.busy = false;
        }
    } else {
        sessions.remove(session_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_uses_the_official_binary() {
        let config = ClaudeCodeConfig::default();
        assert_eq!(config.executable, PathBuf::from("claude"));
        assert_eq!(config.turn_timeout, Duration::from_secs(600));
    }
}
