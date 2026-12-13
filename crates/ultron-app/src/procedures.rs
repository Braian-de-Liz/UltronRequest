//! Procedimentos: o Ultron grava as ações que faz (abrir programa, clicar,
//! digitar, escrever arquivo...) e depois repete.
//!
//! - Gravar: enquanto a gravação está ligada, cada ação que dá certo, de
//!   qualquer cérebro, vira um passo. Consultas (ler, listar, olhar a tela)
//!   não entram.
//! - Salvar: `procedures/<slug>.json` nos dados do app e uma nota legível em
//!   `Ultron/Procedimentos/<slug>.md` no vault (com segredos mascarados).
//! - Repetir: `run_procedure` devolve os passos ao cérebro, que os executa
//!   um a um pelas ferramentas de sempre. Nada pula a política: cada passo
//!   passa pelas mesmas regras e aprovações de quando foi gravado.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ultron_desktop::{ProcedureStep, RecordedProcedure};
use ultron_memory::VaultWriter;
use ultron_security::redact_json;
use uuid::Uuid;

use crate::memory::SharedVault;

pub const PROCEDURES_DIR: &str = "procedures";
const VAULT_DIR: &str = "Ultron/Procedimentos";
const MAX_STEPS: usize = 200;
const MAX_OUTPUT: usize = 300;

/// Ferramentas que não são ação (só olham) ou que mexem na própria
/// gravação, agenda e memória: não viram passo.
const NOT_STEPS: &[&str] = &[
    crate::tools::READ_FILE,
    crate::tools::LIST_DIR,
    crate::tools::SEARCH_FILES,
    crate::tools::VAULT_SEARCH,
    crate::tools::VAULT_READ,
    crate::tools::LIST_PROCESSES,
    crate::tools::LIST_WINDOWS,
    crate::tools::SCREENSHOT,
    crate::tools::CLIPBOARD_READ,
    crate::tools::FIND_BOOKMARK,
    crate::tools::CLI_LIST,
    crate::tools::CLI_HELP,
    crate::tools::LIST_SCHEDULE,
    crate::tools::REMEMBER,
    crate::tools::UNDO_LAST_CHANGE,
    crate::tools::START_RECORDING,
    crate::tools::STOP_RECORDING,
    crate::tools::LIST_PROCEDURES,
    crate::tools::RUN_PROCEDURE,
];

pub fn is_step(tool: &str) -> bool {
    !NOT_STEPS.contains(&tool)
}

/// Resumo para a interface e para `list_procedures`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcedureSummary {
    pub slug: String,
    pub title: String,
    pub steps: usize,
    pub created_at: String,
}

/// Estado da gravação e procedimentos salvos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProceduresDto {
    /// Passos gravados até agora; `None` sem gravação.
    pub recording: Option<usize>,
    pub saved: Vec<ProcedureSummary>,
}

#[derive(Debug)]
struct Recording {
    steps: Vec<ProcedureStep>,
    started_at: DateTime<Utc>,
}

#[derive(Debug)]
pub struct Procedures {
    dir: PathBuf,
    vault: Option<SharedVault>,
    recording: Mutex<Option<Recording>>,
}

impl Procedures {
    pub fn new(dir: impl Into<PathBuf>, vault: Option<SharedVault>) -> Self {
        Self {
            dir: dir.into(),
            vault,
            recording: Mutex::new(None),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Recording>> {
        self.recording.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn recording(&self) -> Option<usize> {
        self.lock().as_ref().map(|r| r.steps.len())
    }

    pub fn start(&self) -> Result<String, String> {
        let mut rec = self.lock();
        if let Some(r) = rec.as_ref() {
            return Err(format!(
                "já estou gravando ({} passos); pare antes com stop_recording",
                r.steps.len()
            ));
        }
        *rec = Some(Recording {
            steps: Vec::new(),
            started_at: Utc::now(),
        });
        Ok(String::from(
            "gravando: cada ação que eu fizer agora vira um passo do procedimento",
        ))
    }

    /// Guarda uma ação que deu certo (sem gravação ligada, não faz nada).
    pub fn record(&self, tool: &str, input: &Value, output: &str) {
        if !is_step(tool) {
            return;
        }
        let mut rec = self.lock();
        let Some(r) = rec.as_mut() else {
            return;
        };
        if r.steps.len() >= MAX_STEPS {
            return;
        }
        r.steps.push(ProcedureStep {
            tool: tool.to_owned(),
            input: input.clone(),
            expected_output: output.chars().take(MAX_OUTPUT).collect(),
        });
    }

    pub fn discard(&self) -> bool {
        self.lock().take().is_some()
    }

    /// Para a gravação e salva com o nome dado.
    pub fn stop(&self, name: &str) -> Result<ProcedureSummary, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(String::from("dê um nome ao procedimento"));
        }
        let slug = slugify(name);
        if slug.is_empty() {
            return Err(String::from("nome inválido"));
        }
        let recording = {
            let mut rec = self.lock();
            match rec.as_ref() {
                None => return Err(String::from("não há gravação em andamento")),
                Some(r) if r.steps.is_empty() => {
                    return Err(String::from(
                        "a gravação ainda não tem nenhuma ação; faça os passos antes de salvar",
                    ));
                }
                Some(_) => {}
            }
            rec.take().unwrap_or(Recording {
                steps: Vec::new(),
                started_at: Utc::now(),
            })
        };
        let procedure = RecordedProcedure {
            slug: slug.clone(),
            title: name.to_owned(),
            project: None,
            origin: String::from("ultron"),
            session_id: Uuid::nil(),
            created_at: recording.started_at,
            steps: recording.steps,
        };
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("procedimentos: {e}"))?;
        let json = serde_json::to_vec_pretty(&procedure).map_err(|e| e.to_string())?;
        crate::memory::write_private(&self.path(&slug), &json)
            .map_err(|e| format!("procedimentos: {e}"))?;
        self.write_note(&procedure);
        Ok(summary(&procedure))
    }

    fn path(&self, slug: &str) -> PathBuf {
        self.dir.join(format!("{slug}.json"))
    }

    fn write_note(&self, procedure: &RecordedProcedure) {
        let Some(vault) = &self.vault else {
            return;
        };
        let root = vault
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .vault_root()
            .to_path_buf();
        let rel = format!("{VAULT_DIR}/{}.md", procedure.slug);
        let mut body = format!(
            "---\ntitle: \"{}\"\ntype: procedure\ncreated_at: {}\nsteps: {}\n---\n\n# {}\n\n\
             Procedimento gravado pelo Ultron. Para repetir, peça \"repita o procedimento {}\".\n\n",
            procedure.title.replace('"', "'"),
            procedure.created_at.to_rfc3339(),
            procedure.steps.len(),
            procedure.title,
            procedure.title,
        );
        for (n, step) in procedure.steps.iter().enumerate() {
            body.push_str(&format!(
                "{}. `{}` {}\n",
                n + 1,
                step.tool,
                redact_json(&step.input)
            ));
        }
        let written = VaultWriter::new(root)
            .write_note(&rel, &body)
            .map_err(|e| e.to_string())
            .and_then(|_| {
                vault
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .sync_file(&rel)
                    .map_err(|e| e.to_string())
            });
        if let Err(err) = written {
            tracing::warn!(error = %err, "procedimento: nota no vault não gravada");
        }
    }

    pub fn list(&self) -> Vec<ProcedureSummary> {
        let mut out: Vec<ProcedureSummary> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| load(&e.path()))
            .map(|p| summary(&p))
            .collect();
        out.sort_by_key(|s| s.title.to_lowercase());
        out
    }

    pub fn dto(&self) -> ProceduresDto {
        ProceduresDto {
            recording: self.recording(),
            saved: self.list(),
        }
    }

    /// Acha pelo slug ou pelo nome (sem diferenciar maiúsculas).
    pub fn find(&self, name: &str) -> Option<RecordedProcedure> {
        let slug = slugify(name);
        if let Some(p) = load(&self.path(&slug)) {
            return Some(p);
        }
        let wanted = name.trim().to_lowercase();
        self.list()
            .into_iter()
            .find(|s| s.title.to_lowercase() == wanted)
            .and_then(|s| load(&self.path(&s.slug)))
    }

    pub fn delete(&self, slug: &str) -> Result<(), String> {
        let slug = slugify(slug);
        std::fs::remove_file(self.path(&slug))
            .map_err(|_| format!("procedimento {slug} não existe"))
    }

    /// Os passos como instruções para o cérebro executar.
    pub fn replay_instructions(&self, name: &str) -> Result<String, String> {
        let procedure = self.find(name).ok_or_else(|| {
            let known: Vec<String> = self.list().into_iter().map(|s| s.title).collect();
            if known.is_empty() {
                format!("não conheço o procedimento \"{name}\" (nenhum gravado)")
            } else {
                format!(
                    "não conheço o procedimento \"{name}\"; os gravados são: {}",
                    known.join(", ")
                )
            }
        })?;
        let mut out = format!(
            "Procedimento \"{}\" ({} passos). Execute os passos abaixo em ordem, chamando \
             cada ferramenta com exatamente esta entrada. Depois de cada passo, confira se o \
             resultado faz sentido (parecido com o esperado); se algo divergir — janela que não \
             existe, erro, tela diferente — PARE e conte ao usuário em que passo parou, sem \
             improvisar.\n",
            procedure.title,
            procedure.steps.len()
        );
        for (n, step) in procedure.steps.iter().enumerate() {
            out.push_str(&format!(
                "\n{}. {} {}\n   esperado: {}",
                n + 1,
                step.tool,
                step.input,
                if step.expected_output.is_empty() {
                    "(sem saída)"
                } else {
                    step.expected_output.as_str()
                }
            ));
        }
        Ok(out)
    }
}

fn load(path: &Path) -> Option<RecordedProcedure> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

fn summary(p: &RecordedProcedure) -> ProcedureSummary {
    ProcedureSummary {
        slug: p.slug.clone(),
        title: p.title.clone(),
        steps: p.steps.len(),
        created_at: p.created_at.to_rfc3339(),
    }
}

/// Nome de arquivo seguro: letras e números ASCII, separados por `-`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars() {
        let c = match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'ê' | 'è' | 'É' | 'Ê' => 'e',
            'í' | 'î' | 'Í' => 'i',
            'ó' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ü' | 'Ú' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-');
    out.chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn records_only_actions_and_replays_as_instructions() {
        let dir = tempfile::tempdir().unwrap();
        let procs = Procedures::new(dir.path().join("p"), None);
        procs.record("launch_app", &json!({ "app": "x" }), "fora da gravação");
        assert!(procs.stop("nada").is_err());
        procs.start().unwrap();
        assert!(procs.start().is_err());
        procs.record("list_windows", &json!({}), "janelas");
        procs.record("launch_app", &json!({ "app": "notepad" }), "aberto");
        procs.record(
            "type_text",
            &json!({ "window": "Bloco", "text": "oi" }),
            "ok",
        );
        assert_eq!(procs.recording(), Some(2));
        let saved = procs.stop("Relatório Diário").unwrap();
        assert_eq!(saved.slug, "relatorio-diario");
        assert_eq!(saved.steps, 2);
        assert_eq!(procs.recording(), None);

        let text = procs.replay_instructions("relatório diário").unwrap();
        assert!(
            text.contains("1. launch_app {\"app\":\"notepad\"}"),
            "{text}"
        );
        assert!(text.contains("2. type_text"));
        assert!(procs.replay_instructions("outro").is_err());
        procs.delete("relatorio-diario").unwrap();
        assert!(procs.list().is_empty());
    }

    #[test]
    fn slugs_are_safe() {
        assert_eq!(slugify("  Ação: ../../etc  "), "acao-etc");
        assert_eq!(slugify("***"), "");
    }
}
