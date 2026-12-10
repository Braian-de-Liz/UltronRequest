//! Memória automática das conversas.
//!
//! - Depois que uma conversa fica parada um tempo (`idle`), o Ultron grava um
//!   resumo dela no vault, em `Ultron/Conversas/<data>-<sessão>.md`. A nota
//!   da conversa é reescrita a cada nova pausa, então fica sempre completa.
//!   Com o motor Nativo configurado, o resumo é feito pelo modelo; sem ele,
//!   sai um resumo extraído das próprias mensagens.
//! - A ferramenta `remember` guarda fatos e preferências duráveis do usuário
//!   em `Ultron/Memoria/fatos.md`, que entra no contexto de toda conversa do
//!   Nativo e que os agentes externos acham com `vault_search`.
//!
//! Tudo fica nas pastas do próprio Ultron no vault (`VaultWriter` recusa
//! escrever fora de `Ultron/` e `Inbox/`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use ultron_memory::VaultWriter;
use ultron_providers::{LlmEvent, LlmMessage, LlmProvider, LlmRequest};
use uuid::Uuid;

use crate::memory::SharedVault;

pub const SUMMARY_DIR: &str = "Ultron/Conversas";
pub const FACTS_NOTE: &str = "Ultron/Memoria/fatos.md";
/// Quanto tempo a conversa fica parada antes do resumo.
pub const DEFAULT_IDLE: Duration = Duration::from_secs(10 * 60);

const MAX_FACT_CHARS: usize = 500;
const MAX_FACTS_CONTEXT: usize = 4_000;
const MAX_MESSAGE_CHARS: usize = 2_000;
const MAX_TRANSCRIPT_CHARS: usize = 24_000;
const SUMMARY_TIMEOUT: Duration = Duration::from_secs(90);

/// Uma fala da conversa (papel `user` ou `assistant`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    pub role: String,
    pub text: String,
}

/// Nota gravada pela memória automática.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSummary {
    pub path: String,
    pub title: String,
}

/// Modelo usado para resumir (o mesmo do motor Nativo).
#[derive(Debug, Clone)]
pub struct Summarizer {
    pub llm: Arc<dyn LlmProvider>,
    pub model: String,
}

#[derive(Debug, Default)]
struct Memo {
    generation: u64,
    /// Quantas falas o último resumo cobriu.
    covered: usize,
    started: Option<DateTime<Utc>>,
}

#[derive(Debug)]
pub struct ConversationMemory {
    vault: SharedVault,
    writer: VaultWriter,
    summarizer: OnceLock<Summarizer>,
    idle: Option<Duration>,
    memos: Mutex<HashMap<Uuid, Memo>>,
}

impl ConversationMemory {
    pub fn new(vault: SharedVault, idle: Option<Duration>) -> Self {
        let root = vault
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .vault_root()
            .to_path_buf();
        Self {
            vault,
            writer: VaultWriter::new(root),
            summarizer: OnceLock::new(),
            idle,
            memos: Mutex::new(HashMap::new()),
        }
    }

    /// Tempo de espera da configuração (`0` = desligado).
    pub fn idle_from_secs(secs: u64) -> Option<Duration> {
        (secs > 0).then(|| Duration::from_secs(secs))
    }

    /// Liga o resumo pelo modelo (o motor Nativo é montado depois das
    /// ferramentas, que já precisam da memória).
    pub fn set_summarizer(&self, summarizer: Summarizer) {
        let _ = self.summarizer.set(summarizer);
    }

    pub fn idle(&self) -> Option<Duration> {
        self.idle
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Uuid, Memo>> {
        self.memos.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Marca atividade na conversa. Devolve a geração: o resumo agendado só
    /// roda se nada mais aconteceu até lá (`is_current`).
    pub fn touch(&self, session_id: Uuid) -> u64 {
        let mut memos = self.lock();
        let memo = memos.entry(session_id).or_default();
        memo.generation += 1;
        memo.started.get_or_insert_with(Utc::now);
        memo.generation
    }

    pub fn is_current(&self, session_id: Uuid, generation: u64) -> bool {
        self.lock()
            .get(&session_id)
            .is_some_and(|m| m.generation == generation)
    }

    /// Caminho (relativo ao vault) da nota de uma conversa.
    pub fn note_path(session_id: Uuid, started: DateTime<Utc>) -> String {
        let date = started.with_timezone(&Local).format("%Y-%m-%d");
        let short: String = session_id.simple().to_string().chars().take(8).collect();
        format!("{SUMMARY_DIR}/{date}-{short}.md")
    }

    /// Resume a conversa e grava a nota. `Ok(None)` quando não há nada novo.
    pub async fn summarize(
        &self,
        session_id: Uuid,
        origin: &str,
        utterances: &[Utterance],
    ) -> Result<Option<SavedSummary>, String> {
        let talk: Vec<&Utterance> = utterances
            .iter()
            .filter(|u| !u.text.trim().is_empty() && (u.role == "user" || u.role == "assistant"))
            .collect();
        if !talk.iter().any(|u| u.role == "user") || !talk.iter().any(|u| u.role == "assistant") {
            return Ok(None);
        }
        let started = {
            let memos = self.lock();
            let memo = memos.get(&session_id);
            if memo.is_some_and(|m| m.covered >= talk.len()) {
                return Ok(None);
            }
            memo.and_then(|m| m.started).unwrap_or_else(Utc::now)
        };

        let (title, body) = match self.ask_model(&talk).await {
            Some(found) => found,
            None => extractive(&talk),
        };
        let rel = Self::note_path(session_id, started);
        let content = format!(
            "---\n\
             title: {}\n\
             type: conversation\n\
             origin: {}\n\
             session_id: {session_id}\n\
             created_at: {}\n\
             updated_at: {}\n\
             messages: {}\n\
             ---\n\n\
             # {title}\n\n\
             {}\n",
            yaml_quote(&title),
            yaml_quote(origin),
            started.to_rfc3339(),
            Utc::now().to_rfc3339(),
            talk.len(),
            body.trim_end(),
        );
        self.write(&rel, &content)?;
        if let Some(memo) = self.lock().get_mut(&session_id) {
            memo.covered = talk.len();
        }
        Ok(Some(SavedSummary { path: rel, title }))
    }

    async fn ask_model(&self, talk: &[&Utterance]) -> Option<(String, String)> {
        let summarizer = self.summarizer.get()?;
        let mut transcript = String::new();
        for u in talk {
            let who = if u.role == "user" {
                "Usuário"
            } else {
                "Ultron"
            };
            transcript.push_str(&format!("{who}: {}\n\n", clip(&u.text, MAX_MESSAGE_CHARS)));
        }
        // Guarda o fim da conversa, que é onde ficam as conclusões.
        let transcript = tail(&transcript, MAX_TRANSCRIPT_CHARS);
        let prompt = format!(
            "Resuma a conversa abaixo entre o usuário e o Ultron (o assistente dele) para a \
             memória de longo prazo do Ultron. Responda só neste formato, em português do Brasil:\n\
             TÍTULO: <até 8 palavras>\n\
             ## Resumo\n<3 a 6 linhas: o que foi pedido, o que foi feito, o resultado>\n\
             ## Sobre o usuário\n<preferências, fatos e decisões dele que valem lembrar; \
             \"- nada\" se não houver>\n\
             ## Pendências\n<o que ficou para depois; \"- nada\" se não houver>\n\n\
             Não invente nada que não esteja na conversa. Não copie senhas, tokens ou dados \
             de cartão.\n\n--- CONVERSA ---\n{transcript}"
        );
        let request = LlmRequest {
            model: summarizer.model.clone(),
            messages: vec![LlmMessage::user(prompt)],
            max_tokens: Some(800),
            tools: Vec::new(),
        };
        let text = tokio::time::timeout(SUMMARY_TIMEOUT, async {
            let mut stream = summarizer.llm.stream(request).await.ok()?;
            let mut text = String::new();
            while let Some(event) = stream.recv().await {
                match event {
                    LlmEvent::TextDelta { text: t } => text.push_str(&t),
                    LlmEvent::Done { .. } => break,
                    LlmEvent::Error { .. } => return None,
                    _ => {}
                }
            }
            Some(text)
        })
        .await
        .ok()??;
        parse_model_summary(&text)
    }

    /// Guarda um fato ou preferência do usuário. Repetido não duplica.
    pub fn remember(&self, fact: &str) -> Result<String, String> {
        let fact = fact.split_whitespace().collect::<Vec<_>>().join(" ");
        if fact.is_empty() {
            return Err(String::from("fato vazio"));
        }
        if fact.chars().count() > MAX_FACT_CHARS {
            return Err(format!(
                "fato longo demais (máximo {MAX_FACT_CHARS} caracteres)"
            ));
        }
        let path = self.writer.vault_root().join(FACTS_NOTE);
        let mut content = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            String::from(
                "---\ntitle: O que o Ultron sabe sobre você\ntype: memory\n---\n\n\
                 # O que o Ultron sabe sobre você\n\n\
                 Fatos e preferências que o Ultron guardou nas conversas. \
                 Pode editar ou apagar à vontade.\n\n",
            )
        });
        let lower = fact.to_lowercase();
        if fact_lines(&content).any(|line| line.to_lowercase() == lower) {
            return Ok(format!("já estava guardado: {fact}"));
        }
        if !content.ends_with('\n') {
            content.push('\n');
        }
        let date = Local::now().format("%Y-%m-%d");
        content.push_str(&format!("- {fact} <!-- {date} -->\n"));
        self.write(FACTS_NOTE, &content)?;
        Ok(format!("guardado na memória: {fact}"))
    }

    fn write(&self, rel: &str, content: &str) -> Result<(), String> {
        self.writer
            .write_note(rel, content)
            .map_err(|e| e.to_string())?;
        self.vault
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sync_file(rel)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Os fatos guardados, para o contexto de cada conversa.
pub fn facts_context(vault_root: &Path) -> Option<String> {
    let content = std::fs::read_to_string(vault_root.join(FACTS_NOTE)).ok()?;
    let mut out = String::new();
    for fact in fact_lines(&content) {
        if out.len() + fact.len() > MAX_FACTS_CONTEXT {
            break;
        }
        out.push_str("\n- ");
        out.push_str(fact);
    }
    (!out.is_empty()).then(|| {
        format!(
            "O que você já sabe sobre o usuário (guardado por você com `remember`; \
             use sem precisar comentar):{out}"
        )
    })
}

/// Os itens `- fato <!-- data -->` da nota de fatos, sem a data.
fn fact_lines(content: &str) -> impl Iterator<Item = &str> {
    content.lines().filter_map(|line| {
        let item = line.trim().strip_prefix("- ")?;
        let item = match item.find("<!--") {
            Some(at) => &item[..at],
            None => item,
        };
        let item = item.trim();
        (!item.is_empty()).then_some(item)
    })
}

fn parse_model_summary(text: &str) -> Option<(String, String)> {
    let text = text.trim();
    let mut lines = text.lines();
    let first = lines.next()?.trim();
    let title = first
        .strip_prefix("TÍTULO:")
        .or_else(|| first.strip_prefix("TITULO:"))
        .or_else(|| first.strip_prefix("Título:"))?
        .trim()
        .trim_matches(|c| c == '"' || c == '*')
        .to_owned();
    let body: String = lines.collect::<Vec<_>>().join("\n").trim().to_owned();
    if title.is_empty() || !body.contains("## Resumo") {
        return None;
    }
    Some((clip(&title, 80), body))
}

/// Resumo sem modelo: os pedidos do usuário e a última resposta.
fn extractive(talk: &[&Utterance]) -> (String, String) {
    let first = talk
        .iter()
        .find(|u| u.role == "user")
        .map(|u| u.text.as_str())
        .unwrap_or("Conversa");
    let title = clip(&one_line(first), 60);
    let mut body = String::from("## Pedidos\n");
    for u in talk.iter().filter(|u| u.role == "user").take(12) {
        body.push_str(&format!("- {}\n", clip(&one_line(&u.text), 200)));
    }
    if let Some(last) = talk.iter().rev().find(|u| u.role == "assistant") {
        body.push_str(&format!(
            "\n## Última resposta\n{}\n",
            clip(last.text.trim(), 800)
        ));
    }
    body.push_str("\n_Resumo automático sem modelo (motor Nativo desligado)._\n");
    (title, body)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let rest: String = text.chars().skip(count - max).collect();
    format!("[…início da conversa cortado…]\n{rest}")
}

fn yaml_quote(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\n', '\r'], " ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_zero_turns_it_off() {
        assert_eq!(ConversationMemory::idle_from_secs(0), None);
        assert_eq!(
            ConversationMemory::idle_from_secs(5),
            Some(Duration::from_secs(5))
        );
    }

    #[test]
    fn parses_model_summary() {
        let (title, body) =
            parse_model_summary("TÍTULO: Configurar o backup\n## Resumo\nFez o backup.\n").unwrap();
        assert_eq!(title, "Configurar o backup");
        assert!(body.starts_with("## Resumo"));
        assert!(parse_model_summary("um texto qualquer").is_none());
    }

    #[test]
    fn fact_lines_strip_dates() {
        let content = "# t\n\n- gosta de café <!-- 2026-01-01 -->\n- usa Windows\ntexto\n";
        let facts: Vec<&str> = fact_lines(content).collect();
        assert_eq!(facts, vec!["gosta de café", "usa Windows"]);
    }

    #[test]
    fn extractive_summary_lists_requests() {
        let a = Utterance {
            role: "user".into(),
            text: "abre o\nbloco de notas".into(),
        };
        let b = Utterance {
            role: "assistant".into(),
            text: "Pronto.".into(),
        };
        let (title, body) = extractive(&[&a, &b]);
        assert_eq!(title, "abre o bloco de notas");
        assert!(body.contains("- abre o bloco de notas"));
        assert!(body.contains("Pronto."));
    }
}
