//! Agenda do Ultron: lembretes e tarefas agendadas.
//!
//! - **Lembrete**: na hora, o Ultron avisa (notificação do sistema, aviso na
//!   tela e, com a voz ligada, falado).
//! - **Tarefa**: na hora, o Ultron roda o pedido numa conversa nova, como se
//!   o usuário tivesse pedido, com a mesma política e as mesmas aprovações;
//!   no fim, avisa com o resultado.
//!
//! Fica salva em `agenda.json` nos dados do app. Ao abrir, o que venceu com
//! o app fechado dispara uma vez (o que se repete pula para a próxima vez).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, NaiveTime,
    TimeZone, Utc, Weekday,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;
use uuid::Uuid;

pub const AGENDA_FILE: &str = "agenda.json";
const MAX_ITEMS: usize = 200;
const MAX_TEXT: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgendaKind {
    Reminder,
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Repeat {
    #[default]
    Never,
    Hourly,
    Daily,
    Weekdays,
    Weekly,
}

impl Repeat {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        Ok(
            match raw
                .map(|r| r.trim().to_lowercase())
                .as_deref()
                .unwrap_or("")
            {
                "" | "never" | "nunca" | "none" | "não" => Self::Never,
                "hourly" | "de hora em hora" | "toda hora" => Self::Hourly,
                "daily" | "diário" | "diario" | "todo dia" | "todos os dias" => Self::Daily,
                "weekdays" | "dias úteis" | "dias uteis" => Self::Weekdays,
                "weekly" | "semanal" | "toda semana" => Self::Weekly,
                other => {
                    return Err(format!(
                        "repeat inválido: {other} (use never, hourly, daily, weekdays ou weekly)"
                    ));
                }
            },
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "uma vez",
            Self::Hourly => "de hora em hora",
            Self::Daily => "todo dia",
            Self::Weekdays => "dias úteis",
            Self::Weekly => "toda semana",
        }
    }

    /// Próxima vez depois de `after`, a partir de `due`.
    fn next(self, due: DateTime<Utc>, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if self == Self::Never {
            return None;
        }
        let mut next = due;
        // Limite de voltas: um ano de horas.
        for _ in 0..10_000 {
            next = match self {
                Self::Never => return None,
                Self::Hourly => next + ChronoDuration::hours(1),
                Self::Daily => add_local_days(next, 1),
                Self::Weekly => add_local_days(next, 7),
                Self::Weekdays => {
                    let mut n = add_local_days(next, 1);
                    while matches!(
                        n.with_timezone(&Local).weekday(),
                        Weekday::Sat | Weekday::Sun
                    ) {
                        n = add_local_days(n, 1);
                    }
                    n
                }
            };
            if next > after {
                return Some(next);
            }
        }
        None
    }
}

/// Soma dias no relógio local (mantém a hora mesmo com horário de verão).
fn add_local_days(at: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    let local = at.with_timezone(&Local).naive_local() + ChronoDuration::days(days);
    local_to_utc(local).unwrap_or(at + ChronoDuration::days(days))
}

fn local_to_utc(naive: NaiveDateTime) -> Option<DateTime<Utc>> {
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.with_timezone(&Utc))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgendaItem {
    pub id: Uuid,
    pub kind: AgendaKind,
    /// Texto do lembrete, ou o pedido da tarefa.
    pub text: String,
    pub due: DateTime<Utc>,
    #[serde(default)]
    pub repeat: Repeat,
    /// Quem agendou (cérebro ou interface).
    #[serde(default)]
    pub origin: String,
    pub created_at: DateTime<Utc>,
}

impl AgendaItem {
    pub fn short_id(&self) -> String {
        self.id.simple().to_string().chars().take(8).collect()
    }

    pub fn describe(&self) -> String {
        let kind = match self.kind {
            AgendaKind::Reminder => "lembrete",
            AgendaKind::Task => "tarefa",
        };
        format!(
            "[{}] {kind} em {} ({}): {}",
            self.short_id(),
            format_local(self.due),
            self.repeat.label(),
            self.text
        )
    }
}

#[derive(Debug)]
pub struct Agenda {
    path: Option<PathBuf>,
    items: Mutex<Vec<AgendaItem>>,
    changed: Notify,
}

impl Agenda {
    /// Lê a agenda salva (arquivo ausente ou ilegível = agenda vazia).
    pub fn load(path: &Path) -> Self {
        let items = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            path: Some(path.to_path_buf()),
            items: Mutex::new(items),
            changed: Notify::new(),
        }
    }

    /// Agenda só em memória (testes).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            items: Mutex::new(Vec::new()),
            changed: Notify::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<AgendaItem>> {
        self.items.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, items: &[AgendaItem]) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let json = serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?;
        crate::memory::write_private(path, &json).map_err(|e| format!("agenda: {e}"))
    }

    pub fn list(&self) -> Vec<AgendaItem> {
        let mut items = self.lock().clone();
        items.sort_by_key(|i| i.due);
        items
    }

    pub fn add(
        &self,
        kind: AgendaKind,
        text: &str,
        due: DateTime<Utc>,
        repeat: Repeat,
        origin: &str,
    ) -> Result<AgendaItem, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(String::from("texto vazio"));
        }
        if text.chars().count() > MAX_TEXT {
            return Err(format!("texto longo demais (máximo {MAX_TEXT} caracteres)"));
        }
        let item = AgendaItem {
            id: Uuid::new_v4(),
            kind,
            text: text.to_owned(),
            due,
            repeat,
            origin: origin.to_owned(),
            created_at: Utc::now(),
        };
        {
            let mut items = self.lock();
            if items.len() >= MAX_ITEMS {
                return Err(format!("a agenda já tem {MAX_ITEMS} itens"));
            }
            items.push(item.clone());
            self.save(&items)?;
        }
        self.changed.notify_one();
        Ok(item)
    }

    /// Cancela pelo id completo ou pelo começo dele (o `[abcd1234]` da lista).
    pub fn cancel(&self, id: &str) -> Result<AgendaItem, String> {
        let id = id
            .trim()
            .trim_matches(|c| c == '[' || c == ']')
            .to_lowercase();
        let compact = id.replace('-', "");
        if compact.len() < 4 {
            return Err(String::from("id curto demais"));
        }
        let removed = {
            let mut items = self.lock();
            let matches: Vec<usize> = items
                .iter()
                .enumerate()
                .filter(|(_, i)| i.id.simple().to_string().starts_with(&compact))
                .map(|(n, _)| n)
                .collect();
            match matches.as_slice() {
                [] => return Err(format!("nada na agenda com o id {id}")),
                [n] => {
                    let removed = items.remove(*n);
                    self.save(&items)?;
                    removed
                }
                _ => return Err(format!("mais de um item começa com {id}")),
            }
        };
        self.changed.notify_one();
        Ok(removed)
    }

    pub fn next_due(&self) -> Option<DateTime<Utc>> {
        self.lock().iter().map(|i| i.due).min()
    }

    /// Tira o que venceu: o que não se repete sai da agenda; o resto pula
    /// para a próxima vez depois de `now`.
    pub fn take_due(&self, now: DateTime<Utc>) -> Vec<AgendaItem> {
        let mut items = self.lock();
        let mut due = Vec::new();
        let mut keep = Vec::with_capacity(items.len());
        for item in items.drain(..) {
            if item.due > now {
                keep.push(item);
                continue;
            }
            due.push(item.clone());
            if let Some(next) = item.repeat.next(item.due, now) {
                keep.push(AgendaItem { due: next, ..item });
            }
        }
        *items = keep;
        if !due.is_empty()
            && let Err(err) = self.save(&items)
        {
            tracing::warn!(error = %err, "agenda: não deu para salvar");
        }
        due
    }

    /// Espera uma mudança na agenda (para o laço recalcular a próxima vez).
    pub async fn changed(&self) {
        self.changed.notified().await;
    }
}

/// Quando: `in_minutes` (número) ou `at` (`AAAA-MM-DD HH:MM`, `HH:MM` ou
/// RFC 3339), no fuso do computador.
pub fn parse_when(input: &Value, now: DateTime<Local>) -> Result<DateTime<Utc>, String> {
    if let Some(minutes) = input.get("in_minutes").and_then(Value::as_f64) {
        if !(0.0..=60.0 * 24.0 * 366.0).contains(&minutes) {
            return Err(String::from("in_minutes fora da faixa (0 a um ano)"));
        }
        let seconds = (minutes * 60.0).round() as i64;
        return Ok((now + ChronoDuration::seconds(seconds)).with_timezone(&Utc));
    }
    let Some(at) = input.get("at").and_then(Value::as_str).map(str::trim) else {
        return Err(String::from("diga quando: in_minutes ou at"));
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(at) {
        return Ok(dt.with_timezone(&Utc));
    }
    for format in [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%d/%m/%Y %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(at, format) {
            return local_to_utc(naive).ok_or_else(|| format!("horário inexistente: {at}"));
        }
    }
    for format in ["%H:%M", "%Hh%M", "%Hh"] {
        let parsed = if format == "%Hh" {
            at.strip_suffix('h')
                .and_then(|h| h.parse::<u32>().ok())
                .and_then(|h| NaiveTime::from_hms_opt(h, 0, 0))
        } else {
            NaiveTime::parse_from_str(at, format).ok()
        };
        if let Some(time) = parsed {
            let today = now.date_naive();
            let mut when = local_to_utc(today.and_time(time))
                .ok_or_else(|| format!("horário inexistente: {at}"))?;
            if when <= now.with_timezone(&Utc) {
                let tomorrow = today.succ_opt().unwrap_or(today);
                when = local_to_utc(tomorrow.and_time(time))
                    .ok_or_else(|| format!("horário inexistente: {at}"))?;
            }
            return Ok(when);
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(at, "%Y-%m-%d") {
        let nine = NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default();
        return local_to_utc(date.and_time(nine)).ok_or_else(|| format!("data inválida: {at}"));
    }
    Err(format!(
        "não entendi o horário \"{at}\" (use AAAA-MM-DD HH:MM, HH:MM ou in_minutes)"
    ))
}

const WEEKDAYS: [&str; 7] = [
    "segunda-feira",
    "terça-feira",
    "quarta-feira",
    "quinta-feira",
    "sexta-feira",
    "sábado",
    "domingo",
];

pub fn format_local(at: DateTime<Utc>) -> String {
    let local = at.with_timezone(&Local);
    format!(
        "{} {}",
        WEEKDAYS[local.weekday().num_days_from_monday() as usize],
        local.format("%d/%m/%Y %H:%M")
    )
}

/// "Agora é ..." para o contexto dos cérebros.
pub fn now_line() -> String {
    format!(
        "Agora é {} (horário do computador do usuário).",
        format_local(Utc::now())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(y, m, d, h, min, 0)
            .earliest()
            .unwrap()
    }

    #[test]
    fn parses_relative_and_absolute_times() {
        let now = local(2026, 3, 10, 14, 0);
        let utc = |d: DateTime<Local>| d.with_timezone(&Utc);
        assert_eq!(
            parse_when(&json!({ "in_minutes": 30 }), now).unwrap(),
            utc(local(2026, 3, 10, 14, 30))
        );
        assert_eq!(
            parse_when(&json!({ "at": "2026-03-12 08:15" }), now).unwrap(),
            utc(local(2026, 3, 12, 8, 15))
        );
        // Hora já passada hoje: amanhã.
        assert_eq!(
            parse_when(&json!({ "at": "09:00" }), now).unwrap(),
            utc(local(2026, 3, 11, 9, 0))
        );
        assert_eq!(
            parse_when(&json!({ "at": "18h" }), now).unwrap(),
            utc(local(2026, 3, 10, 18, 0))
        );
        assert!(parse_when(&json!({ "at": "amanhã cedo" }), now).is_err());
        assert!(parse_when(&json!({}), now).is_err());
    }

    #[test]
    fn repeating_items_move_to_the_next_time() {
        let agenda = Agenda::in_memory();
        let start = local(2026, 3, 13, 9, 0).with_timezone(&Utc); // sexta
        agenda
            .add(AgendaKind::Reminder, "ponto", start, Repeat::Weekdays, "ui")
            .unwrap();
        agenda
            .add(AgendaKind::Task, "backup", start, Repeat::Never, "ui")
            .unwrap();
        let fired = agenda.take_due(start + ChronoDuration::minutes(1));
        assert_eq!(fired.len(), 2);
        let left = agenda.list();
        assert_eq!(left.len(), 1);
        // Pula sábado e domingo.
        assert_eq!(left[0].due, local(2026, 3, 16, 9, 0).with_timezone(&Utc));
        assert!(agenda.take_due(start + ChronoDuration::hours(1)).is_empty());
    }

    #[test]
    fn missed_repeats_fire_once() {
        let agenda = Agenda::in_memory();
        let start = local(2026, 3, 1, 8, 0).with_timezone(&Utc);
        agenda
            .add(AgendaKind::Reminder, "água", start, Repeat::Hourly, "ui")
            .unwrap();
        let now = start + ChronoDuration::hours(5) + ChronoDuration::minutes(10);
        assert_eq!(agenda.take_due(now).len(), 1);
        assert_eq!(agenda.list()[0].due, start + ChronoDuration::hours(6));
    }

    #[test]
    fn cancel_by_short_id() {
        let agenda = Agenda::in_memory();
        let item = agenda
            .add(AgendaKind::Reminder, "x", Utc::now(), Repeat::Never, "ui")
            .unwrap();
        assert!(agenda.cancel("ab").is_err());
        let removed = agenda.cancel(&format!("[{}]", item.short_id())).unwrap();
        assert_eq!(removed.id, item.id);
        assert!(agenda.list().is_empty());
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(AGENDA_FILE);
        let agenda = Agenda::load(&path);
        agenda
            .add(
                AgendaKind::Task,
                "resumo dos e-mails",
                Utc::now(),
                Repeat::Daily,
                "native-engine",
            )
            .unwrap();
        let again = Agenda::load(&path);
        assert_eq!(again.list(), agenda.list());
    }
}
