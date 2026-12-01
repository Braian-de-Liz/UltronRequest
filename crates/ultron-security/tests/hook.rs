//! Testes de contrato do binário `ultron-hook` (TDD.md, Fase 2 — Hooks e política mínima).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use tempfile::TempDir;
use ultron_security::{AutonomyProfile, PolicyConfig, RiskLevel, ToolRule};
use uuid::Uuid;

fn hook_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ultron-hook"))
}

struct HookHarness {
    dir: TempDir,
    policy: PathBuf,
    audit: PathBuf,
    root: PathBuf,
    session: Uuid,
}

impl HookHarness {
    fn new(config: &PolicyConfig) -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("workspace");
        fs::create_dir_all(&root).unwrap();
        let policy = dir.path().join("policy.json");
        fs::write(&policy, serde_json::to_string_pretty(config).unwrap()).unwrap();
        let audit = dir.path().join("audit.jsonl");
        Self {
            dir,
            policy,
            audit,
            root,
            session: Uuid::from_u128(42),
        }
    }

    fn run(&self, stdin_text: &str, extra_args: &[&str]) -> Output {
        run_hook_raw(
            &[
                "pretooluse",
                "--policy",
                self.policy.to_str().unwrap(),
                "--audit",
                self.audit.to_str().unwrap(),
                "--session",
                &self.session.to_string(),
                "--root",
                self.root.to_str().unwrap(),
            ],
            extra_args,
            stdin_text,
        )
    }

    fn audit_lines(&self) -> Vec<Value> {
        fs::read_to_string(&self.audit)
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

fn run_hook_raw(base_args: &[&str], extra_args: &[&str], stdin_text: &str) -> Output {
    let mut child = Command::new(hook_bin())
        .args(base_args)
        .args(extra_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Com argumentos inválidos o hook sai antes de ler o stdin: o pipe
    // fechado não é falha do teste, o código de saída é que importa.
    match child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(stdin_text.as_bytes())
    {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(err) => panic!("falha ao escrever no hook: {err}"),
    }
    drop(child.stdin.take());
    child.wait_with_output().unwrap()
}

fn parse_decision(output: &Output) -> (String, String) {
    assert!(
        output.status.success(),
        "hook saiu com {:?}, stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let body: Value = serde_json::from_slice(&output.stdout).unwrap();
    let specific = &body["hookSpecificOutput"];
    assert_eq!(specific["hookEventName"], "PreToolUse");
    (
        specific["permissionDecision"].as_str().unwrap().to_owned(),
        specific["permissionDecisionReason"]
            .as_str()
            .unwrap()
            .to_owned(),
    )
}

fn assisted_config() -> PolicyConfig {
    PolicyConfig {
        profile: AutonomyProfile::Assisted,
        rules: vec![
            ToolRule {
                tool: "Read".to_owned(),
                risk: RiskLevel::L1,
                external_effect: false,
            },
            ToolRule {
                tool: "Write".to_owned(),
                risk: RiskLevel::L2,
                external_effect: false,
            },
        ],
    }
}

#[test]
fn allowed_tool_returns_allow_and_writes_audit() {
    let h = HookHarness::new(&assisted_config());
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "src/main.rs" }
    });

    let output = h.run(&payload.to_string(), &[]);
    let (decision, reason) = parse_decision(&output);
    assert_eq!(decision, "allow");
    assert_eq!(reason, "operação permitida");

    let entries = h.audit_lines();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["decision"], "allow");
    assert_eq!(entries[0]["tool"], "Read");
}

#[test]
fn denied_tool_returns_deny_with_reason_and_writes_audit() {
    let h = HookHarness::new(&assisted_config());
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "rm -rf /" }
    });

    let output = h.run(&payload.to_string(), &[]);
    let (decision, reason) = parse_decision(&output);
    assert_eq!(decision, "deny");
    assert_eq!(reason, "sem regra aplicável");

    let entries = h.audit_lines();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["decision"], "deny");

    // Travessia de caminho fora da raiz também é negada.
    let escape_payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "../segredo.txt" }
    });
    let output = h.run(&escape_payload.to_string(), &[]);
    let (decision, reason) = parse_decision(&output);
    assert_eq!(decision, "deny");
    assert_eq!(reason, "caminho fora das pastas liberadas");
}

#[test]
fn approval_required_tool_returns_ask_with_reason() {
    let h = HookHarness::new(&assisted_config());
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": "a.txt", "content": "oi" }
    });

    let output = h.run(&payload.to_string(), &[]);
    let (decision, reason) = parse_decision(&output);
    assert_eq!(decision, "ask");
    assert_eq!(reason, "requer aprovação humana");
}

#[test]
fn missing_or_corrupt_policy_fails_closed() {
    let h = HookHarness::new(&assisted_config());
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "a.txt" }
    })
    .to_string();

    // Política corrompida
    fs::write(&h.policy, "{ json quebrado").unwrap();
    let (decision, reason) = parse_decision(&h.run(&payload, &[]));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "política indisponível");

    // Política ausente
    fs::remove_file(&h.policy).unwrap();
    let (decision, reason) = parse_decision(&h.run(&payload, &[]));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "política indisponível");
}

#[test]
fn unwritable_audit_path_fails_closed() {
    let h = HookHarness::new(&assisted_config());
    // Aponta --audit para um diretório existente: abrir para escrita falha.
    let audit_dir = h.dir.path().join("audit-is-a-dir");
    fs::create_dir_all(&audit_dir).unwrap();
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "a.txt" }
    })
    .to_string();

    let output = run_hook_raw(
        &[
            "pretooluse",
            "--policy",
            h.policy.to_str().unwrap(),
            "--audit",
            audit_dir.to_str().unwrap(),
            "--session",
            &h.session.to_string(),
            "--root",
            h.root.to_str().unwrap(),
        ],
        &[],
        &payload,
    );
    let (decision, reason) = parse_decision(&output);
    assert_eq!(decision, "deny");
    assert_eq!(reason, "auditoria indisponível");
}

#[test]
fn malformed_payload_and_wrong_event_fail_closed() {
    let h = HookHarness::new(&assisted_config());

    let (decision, reason) = parse_decision(&h.run("{ truncado", &[]));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "entrada malformada");

    let wrong_event = json!({
        "hook_event_name": "PostToolUse",
        "tool_name": "Read",
        "tool_input": {}
    })
    .to_string();
    let (decision, reason) = parse_decision(&h.run(&wrong_event, &[]));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "evento inesperado");
}

#[test]
fn expired_timeout_fails_closed() {
    let h = HookHarness::new(&assisted_config());
    let payload = json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Read",
        "tool_input": { "file_path": "a.txt" }
    })
    .to_string();

    let (decision, reason) = parse_decision(&h.run(&payload, &["--timeout-ms", "0"]));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "prazo esgotado");
}

#[test]
fn invalid_cli_args_exit_with_code_2() {
    let output = run_hook_raw(&["desconhecido"], &[], "{}");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn scope_file_frees_other_folders_and_blocks_secrets() {
    let h = HookHarness::new(&assisted_config());
    let base = std::fs::canonicalize(h.dir.path()).unwrap();
    let extra = base.join("dados");
    let secrets = base.join("workspace/.ssh");
    fs::create_dir_all(&extra).unwrap();
    fs::create_dir_all(&secrets).unwrap();
    let scope = h.dir.path().join("scope.json");
    fs::write(
        &scope,
        serde_json::to_string(&ultron_security::FileScope::new(
            [base.join("workspace"), extra.clone()],
            [secrets.clone()],
        ))
        .unwrap(),
    )
    .unwrap();
    let read = |path: PathBuf| {
        json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "Read",
            "tool_input": { "file_path": path.to_string_lossy() }
        })
        .to_string()
    };
    let scope_arg = ["--scope", scope.to_str().unwrap()];

    // Sem --scope, a outra pasta está fora; com ele, está liberada.
    let (decision, _) = parse_decision(&h.run(&read(extra.join("a.txt")), &[]));
    assert_eq!(decision, "deny");
    let (decision, _) = parse_decision(&h.run(&read(extra.join("a.txt")), &scope_arg));
    assert_eq!(decision, "allow");

    let (decision, reason) = parse_decision(&h.run(&read(secrets.join("id")), &scope_arg));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "pasta protegida");

    // Arquivo de escopo sumiu: nega tudo (fail-closed).
    fs::remove_file(&scope).unwrap();
    let (decision, reason) = parse_decision(&h.run(&read(extra.join("a.txt")), &scope_arg));
    assert_eq!(decision, "deny");
    assert_eq!(reason, "escopo de arquivos indisponível");
}
