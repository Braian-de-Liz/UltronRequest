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
use std::io::{self, BufWriter, Read, Write};
use std::process::{Command, Stdio, exit};
use std::time::{Duration, Instant};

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
            Some("__pretooluse") => {
                handle_pretooluse(&mut out, &value, &session_id, &invocation.settings)?;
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
    settings: Vec<String>,
}

impl Invocation {
    fn parse(argv: Vec<String>) -> Self {
        let mut invocation = Self {
            argv,
            prompt: None,
            session: None,
            resume: None,
            settings: Vec::new(),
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
                "--settings" => {
                    if let Some(path) = invocation.argv.get(i + 1).cloned() {
                        invocation.settings.push(path);
                    }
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

struct HookCommand {
    command: String,
    args: Vec<String>,
    timeout_ms: Option<u64>,
}

fn find_pretooluse_hook(settings_files: &[String]) -> Option<HookCommand> {
    for path in settings_files {
        let Ok(raw) = fs::read_to_string(path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(entries) = json
            .get("hooks")
            .and_then(|h| h.get("PreToolUse"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for entry in entries {
            let Some(hooks) = entry.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for hook in hooks {
                let Some(command) = hook.get("command").and_then(Value::as_str) else {
                    continue;
                };
                let args = hook
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                let timeout_ms = hook.get("timeout_ms").and_then(Value::as_u64).or_else(|| {
                    // Como no CLI real: "timeout" em segundos.
                    hook.get("timeout")
                        .and_then(Value::as_u64)
                        .map(|s| s * 1000)
                });
                return Some(HookCommand {
                    command: command.to_owned(),
                    args,
                    timeout_ms,
                });
            }
        }
    }
    None
}

fn run_pretooluse_hook(
    hook: &HookCommand,
    tool_name: &str,
    tool_input: &Value,
    timeout: Duration,
) -> (String, String) {
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool_name,
        "tool_input": tool_input,
    });

    let mut child = match Command::new(&hook.command)
        .args(&hook.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return ("deny".to_owned(), "hook indisponível".to_owned()),
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{payload}");
    }

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                let _ = child.kill();
                break None;
            }
        }
    };

    let Some(status) = status else {
        return ("deny".to_owned(), "prazo esgotado".to_owned());
    };
    if !status.success() {
        return ("deny".to_owned(), "hook falhou".to_owned());
    }

    let mut stdout = String::new();
    if let Some(mut reader) = child.stdout.take() {
        let _ = reader.read_to_string(&mut stdout);
    }
    let Ok(parsed) = serde_json::from_str::<Value>(&stdout) else {
        return ("deny".to_owned(), "resposta inválida do hook".to_owned());
    };
    let specific = &parsed["hookSpecificOutput"];
    let decision = specific["permissionDecision"]
        .as_str()
        .unwrap_or("deny")
        .to_owned();
    let reason = specific["permissionDecisionReason"]
        .as_str()
        .unwrap_or("negado pelo hook")
        .to_owned();
    (decision, reason)
}

fn handle_pretooluse(
    out: &mut BufWriter<io::StdoutLock<'_>>,
    value: &Value,
    session_id: &str,
    settings_files: &[String],
) -> io::Result<()> {
    let call_id = value.get("id").and_then(Value::as_str).unwrap_or("call_0");
    let name = value.get("name").and_then(Value::as_str).unwrap_or("");
    let input = value.get("input").cloned().unwrap_or_else(|| json!({}));
    let marker = value.get("marker").and_then(Value::as_str);

    let tool_use = json!({
        "type": "assistant",
        "session_id": session_id,
        "message": {
            "role": "assistant",
            "content": [{
                "type": "tool_use",
                "id": call_id,
                "name": name,
                "input": input,
            }],
        },
    });
    writeln!(out, "{tool_use}")?;
    out.flush()?;

    let (decision, reason) = match find_pretooluse_hook(settings_files) {
        Some(hook) => {
            let timeout_ms = value
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .or(hook.timeout_ms)
                .unwrap_or(2_000);
            run_pretooluse_hook(&hook, name, &input, Duration::from_millis(timeout_ms))
        }
        None => ("deny".to_owned(), "sem hook configurado".to_owned()),
    };

    let (is_error, content) = if decision == "allow" {
        if let Some(path) = marker {
            fs::write(path, "executed")?;
        }
        (false, "ok".to_owned())
    } else {
        (true, reason)
    };

    let tool_result = json!({
        "type": "user",
        "session_id": session_id,
        "message": {
            "role": "user",
            "content": [{
                "type": "tool_result",
                "tool_use_id": call_id,
                "content": content,
                "is_error": is_error,
            }],
        },
    });
    writeln!(out, "{tool_result}")?;
    out.flush()
}
