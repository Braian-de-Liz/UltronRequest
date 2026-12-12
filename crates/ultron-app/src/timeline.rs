//! "O que o Ultron fez hoje": a linha do tempo de um dia, montada dos
//! eventos gravados (conversas, ferramentas, aprovações, agenda, memória),
//! em linguagem de gente.

use chrono::{Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ultron_events::{Event, EventSource, types};
use uuid::Uuid;

pub const EVENT_MEMORY_SAVED: &str = "memory.summarized";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    pub time: String,
    /// conversation | action | approval | auto_approval | denied | agenda | memory | problem
    pub kind: String,
    pub provider: Option<String>,
    pub text: String,
    pub session_id: Uuid,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineCounts {
    pub conversations: usize,
    pub actions: usize,
    pub approvals: usize,
    pub denied: usize,
    pub auto_approved: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineDto {
    pub date: String,
    pub date_label: String,
    pub counts: TimelineCounts,
    pub entries: Vec<TimelineEntry>,
}

const MAX_ENTRIES: usize = 500;

fn text<'a>(payload: &'a Value, key: &str) -> &'a str {
    payload.get(key).and_then(Value::as_str).unwrap_or("")
}

fn clip(value: &str, max: usize) -> String {
    let one: String = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut out: String = one.chars().take(max).collect();
    out.push('…');
    out
}

/// O alvo de uma ferramenta, quando dá para dizer em poucas palavras.
fn target(input: &Value) -> Option<String> {
    for key in [
        "path", "app", "window", "query", "url", "note", "text", "fact", "keys", "element",
    ] {
        if let Some(v) = input.get(key).and_then(Value::as_str)
            && !v.trim().is_empty()
        {
            return Some(clip(v, 60));
        }
    }
    input
        .get("command")
        .and_then(Value::as_str)
        .map(|c| clip(c, 60))
}

/// Nome amigável de uma ferramenta.
fn tool_label(tool: &str) -> String {
    let name = tool.strip_prefix("mcp__ultron__").unwrap_or(tool);
    let label = match name {
        "read_file" | "Read" => "leu um arquivo",
        "write_file" | "Write" | "Edit" | "MultiEdit" => "editou um arquivo",
        "list_dir" | "LS" | "Glob" => "olhou uma pasta",
        "search_files" | "Grep" => "procurou nos arquivos",
        "vault_search" | "vault_read" => "consultou a memória",
        "remember" => "guardou na memória",
        "list_windows" => "olhou as janelas",
        "focus_window" => "trouxe uma janela para a frente",
        "close_window" => "fechou uma janela",
        "move_window" => "moveu uma janela",
        "launch_app" | "open_app" => "abriu um programa",
        "type_text" => "digitou",
        "click_element" => "clicou",
        "press_keys" => "apertou teclas",
        "screenshot" => "olhou a tela",
        "list_processes" => "olhou os processos",
        "clipboard_read" => "leu a área de transferência",
        "clipboard_write" => "copiou para a área de transferência",
        "set_volume" => "mudou o volume",
        "set_brightness" => "mudou o brilho",
        "lock_screen" => "bloqueou a tela",
        "power" => "mexeu na energia do computador",
        "open_folder" => "abriu uma pasta",
        "trash_file" => "mandou para a lixeira",
        "undo_last_change" => "desfez uma alteração",
        "schedule_reminder" => "agendou um lembrete",
        "schedule_task" => "agendou uma tarefa",
        "cancel_schedule" => "cancelou um item da agenda",
        "list_schedule" => "olhou a agenda",
        "cli_run" => "rodou um programa (CLI)",
        "Bash" => "rodou um comando no terminal",
        "WebFetch" | "WebSearch" => "pesquisou na web",
        _ => return format!("usou {name}"),
    };
    label.to_owned()
}

fn provider_of(e: &Event) -> Option<String> {
    match &e.source {
        EventSource::Provider { id } => Some(id.clone()),
        _ => e
            .payload
            .get("provider_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// Monta a linha do tempo do dia `day` (no fuso do computador).
pub fn build(events: &[Event], day: NaiveDate) -> TimelineDto {
    let mut counts = TimelineCounts::default();
    let mut entries = Vec::new();
    for e in events {
        let local = e.timestamp.with_timezone(&Local);
        if local.date_naive() != day {
            continue;
        }
        let p = &e.payload;
        let (kind, text) = match e.event_type.as_str() {
            types::SESSION_CREATED => {
                counts.conversations += 1;
                (
                    "conversation",
                    format!("Conversa nova: {}", clip(text(p, "title"), 80)),
                )
            }
            types::AGENT_TOOL_STARTED => {
                counts.actions += 1;
                let mut line = tool_label(text(p, "name"));
                if let Some(t) = p.get("input").and_then(target) {
                    line.push_str(&format!(": {t}"));
                }
                ("action", line)
            }
            types::APPROVAL_RESOLVED => match text(p, "response") {
                "approved" => {
                    counts.approvals += 1;
                    ("approval", String::from("Você aprovou"))
                }
                "denied" => {
                    counts.denied += 1;
                    ("denied", String::from("Você negou"))
                }
                "timed_out" => ("denied", String::from("Pedido de aprovação expirou")),
                _ => continue,
            },
            types::APPROVAL_REQUESTED => (
                "approval",
                format!("Pediu aprovação para {}", tool_label(text(p, "tool"))),
            ),
            types::APPROVAL_AUTO => {
                counts.auto_approved += 1;
                (
                    "auto_approval",
                    format!(
                        "{} (aprovado pelo prazo que você deu)",
                        tool_label(text(p, "tool"))
                    ),
                )
            }
            types::AGENT_TURN_FAILED => (
                "problem",
                format!("Um turno falhou: {}", clip(text(p, "message"), 120)),
            ),
            types::AGENT_DIED => ("problem", String::from("O agente parou no meio do turno")),
            crate::app::EVENT_REMINDER => (
                "agenda",
                format!("Lembrete: {}", clip(text(p, "text"), 120)),
            ),
            crate::app::EVENT_TASK_DONE => {
                let ok = p.get("ok").and_then(Value::as_bool) == Some(true);
                (
                    "agenda",
                    format!(
                        "Tarefa agendada {}: {}",
                        if ok { "feita" } else { "falhou" },
                        clip(text(p, "text"), 120)
                    ),
                )
            }
            EVENT_MEMORY_SAVED => (
                "memory",
                format!(
                    "Guardou o resumo da conversa: {}",
                    clip(text(p, "title"), 80)
                ),
            ),
            _ => continue,
        };
        entries.push((
            e.timestamp,
            TimelineEntry {
                time: local.format("%H:%M").to_string(),
                kind: kind.to_owned(),
                provider: provider_of(e),
                text,
                session_id: e.correlation_id,
            },
        ));
    }
    entries.sort_by_key(|(at, _)| *at);
    let skip = entries.len().saturating_sub(MAX_ENTRIES);
    TimelineDto {
        date: day.format("%Y-%m-%d").to_string(),
        date_label: crate::agenda::format_local(
            day.and_hms_opt(12, 0, 0)
                .and_then(|d| d.and_local_timezone(Local).earliest())
                .map(|d| d.with_timezone(&chrono::Utc))
                .unwrap_or_else(chrono::Utc::now),
        )
        .split(' ')
        .take(2)
        .collect::<Vec<_>>()
        .join(" "),
        counts,
        entries: entries.into_iter().skip(skip).map(|(_, e)| e).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use serde_json::json;

    fn ev(kind: &str, payload: Value) -> Event {
        Event::new(
            Uuid::new_v4(),
            kind,
            Utc::now(),
            Uuid::from_u128(1),
            EventSource::Provider {
                id: "native-engine".into(),
            },
            payload,
        )
    }

    #[test]
    fn tells_the_day_in_plain_words() {
        let mut old = ev(types::SESSION_CREATED, json!({ "title": "ontem" }));
        old.timestamp = Utc::now() - chrono::Duration::days(2);
        let events = vec![
            old,
            ev(types::SESSION_CREATED, json!({ "title": "Backup" })),
            ev(
                types::AGENT_TOOL_STARTED,
                json!({ "name": "write_file", "input": { "path": "notas/a.txt" } }),
            ),
            ev(types::APPROVAL_RESOLVED, json!({ "response": "approved" })),
            ev(types::APPROVAL_AUTO, json!({ "tool": "write_file" })),
            ev(types::APPROVAL_RESOLVED, json!({ "response": "denied" })),
            ev(types::AGENT_TEXT_DELTA, json!({ "text": "x" })),
        ];
        let day = Local::now().date_naive();
        let t = build(&events, day);
        assert_eq!(t.counts.conversations, 1);
        assert_eq!(t.counts.actions, 1);
        assert_eq!(t.counts.approvals, 1);
        assert_eq!(t.counts.denied, 1);
        assert_eq!(t.counts.auto_approved, 1);
        assert_eq!(t.entries.len(), 5);
        assert_eq!(t.entries[0].text, "Conversa nova: Backup");
        assert_eq!(t.entries[1].text, "editou um arquivo: notas/a.txt");
        assert!(t.entries[3].text.contains("prazo"));
    }
}
