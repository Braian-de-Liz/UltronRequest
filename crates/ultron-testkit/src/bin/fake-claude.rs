//! `fake-claude`: imita `claude -p --output-format stream-json` (TDD.md, 3).
//!
//! Lê um roteiro JSONL de `ULTRON_FAKE_CLAUDE_SCRIPT` e o reproduz no stdout.
//! Cada invocação é registrada em `ULTRON_FAKE_CLAUDE_LOG` (se definido), para
//! que os testes de contrato verifiquem argumentos e prompt.
//!
//! Eventos de controle no roteiro: `__delay`, `__exit`, `__hang`, `__raw`,
//! `__stderr` e `__huge`. Qualquer outro evento é emitido como veio, com o
//! `session_id` da linha de comando preenchido.

use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::process::exit;
use std::time::Duration;

use serde_json::{Value, json};

fn main() {
    if let Err(err) = run() {
        eprintln!("fake-claude: {err}");
        exit(2);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let invocation = Invocation::parse(argv);
    invocation.log()?;

    let script = std::env::var("ULTRON_FAKE_CLAUDE_SCRIPT")
        .map_err(|_| "defina ULTRON_FAKE_CLAUDE_SCRIPT com o roteiro .jsonl")?;
    let content = fs::read_to_string(script)?;
    let session_id = invocation.session_id();

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line)?;
        let kind = value.get("type").and_then(Value::as_str).map(str::to_owned);
        match kind.as_deref() {
            Some("__delay") => {
                out.flush()?;
                let ms = value.get("ms").and_then(Value::as_u64).unwrap_or(0);
                std::thread::sleep(Duration::from_millis(ms));
            }
            Some("__exit") => {
                out.flush()?;
                let code = value.get("code").and_then(Value::as_i64).unwrap_or(1);
                exit(code.clamp(0, 255) as i32);
            }
            Some("__hang") => {
                out.flush()?;
                loop {
                    std::thread::sleep(Duration::from_secs(3600));
                }
            }
            Some("__raw") => {
                writeln!(out, "{}", text_field(&value))?;
                out.flush()?;
            }
            Some("__stderr") => {
                out.flush()?;
                eprintln!("{}", text_field(&value));
            }
            Some("__huge") => {
                let bytes = value.get("bytes").and_then(Value::as_u64).unwrap_or(0);
                writeln!(out, "{}", "x".repeat(bytes as usize))?;
                out.flush()?;
            }
            Some(kind) => {
                let mut value = value;
                fill_session_id(&mut value, kind, &session_id);
                let rendered = value.to_string().replace("{{session_id}}", &session_id);
                writeln!(out, "{rendered}")?;
                out.flush()?;
            }
            None => {
                writeln!(out, "{value}")?;
                out.flush()?;
            }
        }
    }
    out.flush()?;
    Ok(())
}

fn text_field(value: &Value) -> &str {
    value.get("text").and_then(Value::as_str).unwrap_or("")
}

/// Preenche `session_id` nos eventos do protocolo que não o trazem.
fn fill_session_id(value: &mut Value, kind: &str, session_id: &str) {
    let protocol = matches!(
        kind,
        "system" | "assistant" | "user" | "result" | "stream_event"
    );
    if !protocol {
        return;
    }
    if let Some(object) = value.as_object_mut() {
        object
            .entry("session_id")
            .or_insert_with(|| json!(session_id));
    }
}

#[derive(Debug)]
struct Invocation {
    argv: Vec<String>,
    prompt: Option<String>,
    session: Option<String>,
    resume: Option<String>,
}

impl Invocation {
    fn parse(argv: Vec<String>) -> Self {
        let mut invocation = Self {
            argv,
            prompt: None,
            session: None,
            resume: None,
        };
        let mut i = 0;
        while i < invocation.argv.len() {
            match invocation.argv[i].as_str() {
                "-p" | "--print" => {
                    invocation.prompt = invocation.argv.get(i + 1).cloned();
                    i += 1;
                }
                "--session-id" => {
                    invocation.session = invocation.argv.get(i + 1).cloned();
                    i += 1;
                }
                "--resume" => {
                    invocation.resume = invocation.argv.get(i + 1).cloned();
                    i += 1;
                }
                _ => {}
            }
            i += 1;
        }
        invocation
    }

    fn session_id(&self) -> String {
        self.resume
            .clone()
            .or_else(|| self.session.clone())
            .unwrap_or_else(|| "00000000-0000-0000-0000-000000000000".to_owned())
    }

    fn log(&self) -> io::Result<()> {
        let Some(path) = std::env::var_os("ULTRON_FAKE_CLAUDE_LOG") else {
            return Ok(());
        };
        let line = json!({
            "pid": std::process::id(),
            "argv": self.argv,
            "prompt": self.prompt,
            "session_id": self.session,
            "resume": self.resume,
        });
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{line}")?;
        file.flush()
    }
}
