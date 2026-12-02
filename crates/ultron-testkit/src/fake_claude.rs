//! Roteiros do binário `fake-claude` (TDD.md, seção 3).
//!
//! O binário reproduz `claude -p --output-format stream-json`: lê um roteiro
//! `.jsonl` e o emite no stdout, com falhas controladas. Os testes de contrato
//! do adaptador usam estes helpers para escrever o roteiro e ler o registro
//! das invocações.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Roteiro em JSONL consumido por `fake-claude`.
///
/// Eventos normais são emitidos como vieram (o `session_id` é preenchido pelo
/// binário). Eventos `__*` controlam o processo.
#[derive(Debug, Default, Clone)]
pub struct FakeClaudeScript {
    lines: Vec<String>,
}

impl FakeClaudeScript {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn event(mut self, value: Value) -> Self {
        self.lines.push(value.to_string());
        self
    }

    /// Evento `system/init`; o `session_id` é o informado na linha de comando.
    pub fn init(self) -> Self {
        self.event(json!({
            "type": "system",
            "subtype": "init",
            "session_id": "{{session_id}}",
            "model": "claude-fake",
        }))
    }

    /// Delta de texto (equivale a `--include-partial-messages`).
    pub fn text_delta(self, text: &str) -> Self {
        self.event(json!({
            "type": "stream_event",
            "event": {
                "type": "content_block_delta",
                "index": 0,
                "delta": { "type": "text_delta", "text": text },
            },
        }))
    }

    /// Mensagem `assistant` completa (sem deltas, como sem streaming).
    pub fn assistant_text(self, text: &str) -> Self {
        self.event(json!({
            "type": "assistant",
            "message": {
                "role": "assistant",
                "content": [{ "type": "text", "text": text }],
            },
        }))
    }

    pub fn tool_use(self, call_id: &str, name: &str, input: Value) -> Self {
        self.event(json!({
            "type": "assistant",
            "message": {
                "role": "assistant",
                "content": [{
                    "type": "tool_use",
                    "id": call_id,
                    "name": name,
                    "input": input,
                }],
            },
        }))
    }

    pub fn tool_result(self, call_id: &str, output: Value, is_error: bool) -> Self {
        self.event(json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": call_id,
                    "content": output,
                    "is_error": is_error,
                }],
            },
        }))
    }

    /// Simula uma chamada de tool protegida pelo hook `PreToolUse` configurado
    /// em `--settings`. Se o hook permitir, cria o arquivo `marker` (se informado)
    /// e emite `tool_result` com sucesso; se negar ou estourar o prazo, não cria
    /// o marcador e emite `tool_result` com `is_error: true` e o motivo.
    pub fn pretooluse(
        self,
        call_id: &str,
        name: &str,
        input: Value,
        marker: Option<&Path>,
        timeout_ms: Option<u64>,
    ) -> Self {
        let mut ev = json!({
            "type": "__pretooluse",
            "id": call_id,
            "name": name,
            "input": input,
        });
        if let Some(path) = marker {
            ev["marker"] = json!(path.to_string_lossy());
        }
        if let Some(ms) = timeout_ms {
            ev["timeout_ms"] = json!(ms);
        }
        self.event(ev)
    }

    /// Evento `result` de sucesso: encerra o turno.
    pub fn result(self, text: &str) -> Self {
        self.event(json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": text,
        }))
    }

    /// Evento `result` de erro: o turno falha sem matar o processo.
    pub fn error_result(self, text: &str) -> Self {
        self.event(json!({
            "type": "result",
            "subtype": "error_during_execution",
            "is_error": true,
            "result": text,
        }))
    }

    /// Tipo desconhecido: deve ser registrado e ignorado.
    pub fn unknown(self, kind: &str) -> Self {
        self.event(json!({ "type": kind }))
    }

    /// Pausa antes do próximo evento.
    pub fn delay(self, ms: u64) -> Self {
        self.event(json!({ "type": "__delay", "ms": ms }))
    }

    /// Encerra o processo com o código informado, no meio do turno.
    pub fn exit(self, code: i32) -> Self {
        self.event(json!({ "type": "__exit", "code": code }))
    }

    /// Trava sem produzir saída (para testar timeout e cancelamento).
    pub fn hang(self) -> Self {
        self.event(json!({ "type": "__hang" }))
    }

    /// Escreve uma linha crua (JSON inválido ou truncado).
    pub fn raw(self, text: &str) -> Self {
        self.event(json!({ "type": "__raw", "text": text }))
    }

    /// Escreve no stderr.
    pub fn stderr(self, text: &str) -> Self {
        self.event(json!({ "type": "__stderr", "text": text }))
    }

    /// Escreve uma linha gigante (teste de saída enorme).
    pub fn huge(self, bytes: usize) -> Self {
        self.event(json!({ "type": "__huge", "bytes": bytes }))
    }

    pub fn write(&self, dir: &Path) -> std::io::Result<PathBuf> {
        let path = dir.join("fake-claude-script.jsonl");
        let mut content = self.lines.join("\n");
        content.push('\n');
        std::fs::write(&path, content)?;
        Ok(path)
    }
}

/// Caminho do binário `fake-claude`.
///
/// Usa `ULTRON_FAKE_CLAUDE` quando definido; senão procura em `target/debug`.
/// Se o binário ainda não foi construído (ex.: `cargo test -p ultron-core`),
/// compila sob demanda para que o teste funcione fora do `--workspace`.
pub fn fake_claude_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ULTRON_FAKE_CLAUDE") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) {
        "fake-claude.exe"
    } else {
        "fake-claude"
    };
    // Sempre passa pelo cargo (uma vez por processo): um binário velho em
    // `target/` não serve, e com ele em dia o build não faz nada.
    static BUILT: std::sync::Once = std::sync::Once::new();
    BUILT.call_once(build_fake_claude);
    target_debug_dir().join(name)
}

/// Caminho do binário `ultron-hook`, recompilado se o código mudou.
pub fn ultron_hook_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ULTRON_HOOK_BIN") {
        return PathBuf::from(path);
    }
    let name = if cfg!(windows) {
        "ultron-hook.exe"
    } else {
        "ultron-hook"
    };
    // Um hook velho em `target/` recusaria os argumentos novos do app.
    static BUILT: std::sync::Once = std::sync::Once::new();
    BUILT.call_once(|| build_binary("ultron-security", "ultron-hook"));
    target_debug_dir().join(name)
}

/// Lê o registro das invocações do `fake-claude` (uma por linha).
pub fn read_fake_claude_log(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn target_debug_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .and_then(|deps| deps.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("target/debug"))
}

fn build_fake_claude() {
    build_binary("ultron-testkit", "fake-claude");
}

fn build_binary(package: &str, bin: &str) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::process::Command::new(cargo)
        .args(["build", "--quiet", "-p", package, "--bin", bin])
        .current_dir(manifest)
        .status();
    match status {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("{bin}: cargo build falhou com {status}"),
        Err(err) => eprintln!("{bin}: não foi possível executar o cargo: {err}"),
    }
}
