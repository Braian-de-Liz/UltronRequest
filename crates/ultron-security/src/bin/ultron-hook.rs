//! Hook `PreToolUse` do Claude Code.
//!
//! Lê o payload do hook no stdin, consulta o Policy Engine e devolve a decisão
//! no formato que o CLI entende:
//!
//! `{"hookSpecificOutput":{"hookEventName":"PreToolUse", ...}}`
//!
//! Qualquer falha (configuração, payload, auditoria, prazo) vira `deny`. O
//! processo só sai com código 2 quando os próprios argumentos são inválidos,
//! o que o CLI também trata como bloqueio.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use ultron_security::{
    JsonlAudit, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest, ToolCall,
};
use uuid::Uuid;

const MAX_PAYLOAD_BYTES: u64 = 1 << 20;
const DEFAULT_TIMEOUT_MS: u64 = 500;
/// Variável com a sessão do Ultron, definida pelo provedor a cada turno.
const SESSION_ENV: &str = "ULTRON_SESSION_ID";

#[derive(Debug, Deserialize)]
struct HookPayload {
    hook_event_name: Option<String>,
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
}

struct Args {
    policy: PathBuf,
    audit: PathBuf,
    session: Uuid,
    provider: String,
    project: String,
    root: PathBuf,
    timeout: Duration,
}

fn main() {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("ultron-hook: {message}");
            std::process::exit(2);
        }
    };

    let output = match decide(&args) {
        Ok(decision) => hook_output(&decision),
        Err(reason) => deny_output(reason),
    };

    let mut stdout = std::io::stdout().lock();
    let written = serde_json::to_writer(&mut stdout, &output)
        .and_then(|()| stdout.write_all(b"\n").map_err(serde_json::Error::io))
        .and_then(|()| stdout.flush().map_err(serde_json::Error::io));
    if written.is_err() {
        std::process::exit(2);
    }
}

impl Args {
    fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut policy = None;
        let mut audit = None;
        let mut session = None;
        let mut provider = String::from("claude-code");
        let mut project = String::from("default");
        let mut root = None;
        let mut timeout_ms = DEFAULT_TIMEOUT_MS;
        let mut args = args.into_iter();

        match args.next().as_deref() {
            Some("pretooluse") => {}
            Some(other) => return Err(format!("subcomando desconhecido: {other}\n{}", usage())),
            None => return Err(usage()),
        }

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--policy" => policy = Some(PathBuf::from(take(&mut args, "--policy")?)),
                "--audit" => audit = Some(PathBuf::from(take(&mut args, "--audit")?)),
                "--session" => {
                    let value = take(&mut args, "--session")?;
                    session =
                        Some(Uuid::parse_str(&value).map_err(|_| "--session deve ser um UUID")?);
                }
                "--provider" => provider = take(&mut args, "--provider")?,
                "--project" => project = take(&mut args, "--project")?,
                "--root" => root = Some(PathBuf::from(take(&mut args, "--root")?)),
                "--timeout-ms" => {
                    let value = take(&mut args, "--timeout-ms")?;
                    timeout_ms = value
                        .parse()
                        .map_err(|_| "--timeout-ms deve ser um inteiro")?;
                }
                "--help" | "-h" => return Err(usage()),
                other => return Err(format!("argumento desconhecido: {other}\n{}", usage())),
            }
        }

        Ok(Self {
            policy: policy.ok_or_else(|| format!("--policy é obrigatório\n{}", usage()))?,
            audit: audit.ok_or_else(|| format!("--audit é obrigatório\n{}", usage()))?,
            // Sem --session, vale a sessão do Ultron que o provedor exporta
            // para o processo do agente (um mesmo arquivo de settings serve
            // para todas as sessões).
            session: match session {
                Some(session) => session,
                None => std::env::var(SESSION_ENV)
                    .ok()
                    .and_then(|v| Uuid::parse_str(v.trim()).ok())
                    .ok_or_else(|| {
                        format!("--session ou {SESSION_ENV} é obrigatório\n{}", usage())
                    })?,
            },
            provider,
            project,
            root: root.ok_or_else(|| format!("--root é obrigatório\n{}", usage()))?,
            timeout: Duration::from_millis(timeout_ms),
        })
    }
}

fn take(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} exige um valor"))
}

fn usage() -> String {
    String::from(
        "uso: ultron-hook pretooluse --policy <policy.json> --audit <audit.jsonl> \
         [--session <uuid> | env ULTRON_SESSION_ID] --root <diretório> [--provider <id>] [--project <nome>] [--timeout-ms N]",
    )
}

fn decide(args: &Args) -> Result<PolicyDecision, &'static str> {
    let started = Instant::now();

    let mut payload = String::new();
    std::io::stdin()
        .take(MAX_PAYLOAD_BYTES + 1)
        .read_to_string(&mut payload)
        .map_err(|_| "entrada malformada")?;
    if payload.len() as u64 > MAX_PAYLOAD_BYTES {
        return Err("entrada malformada");
    }
    let payload: HookPayload = serde_json::from_str(&payload).map_err(|_| "entrada malformada")?;
    if let Some(event) = payload.hook_event_name.as_deref()
        && event != "PreToolUse"
    {
        return Err("evento inesperado");
    }

    let config_text = std::fs::read_to_string(&args.policy).map_err(|_| "política indisponível")?;
    let config: PolicyConfig =
        serde_json::from_str(&config_text).map_err(|_| "política indisponível")?;
    let audit = JsonlAudit::open(&args.audit).map_err(|_| "auditoria indisponível")?;
    let mut engine = PolicyEngine::try_new(config, audit).map_err(|_| "política indisponível")?;

    let request = PolicyRequest::parse(ToolCall {
        session_id: args.session,
        provider_id: args.provider.clone(),
        project: args.project.clone(),
        tool: payload.tool_name,
        input: payload.tool_input,
        root: args.root.clone(),
    })
    .map_err(|_| "entrada malformada")?;

    let timeout = chrono::Duration::from_std(args.timeout).unwrap_or(chrono::Duration::zero());
    let deadline = Utc::now() + timeout;
    let decision = engine.decide_with_deadline(&request, Utc::now(), Some(deadline));

    if started.elapsed() > args.timeout {
        // O prazo estourou depois da auditoria: a execução continua negada.
        return Ok(PolicyDecision::deny("prazo esgotado"));
    }
    Ok(decision)
}

fn hook_output(decision: &PolicyDecision) -> Value {
    let (permission, reason) = match decision {
        PolicyDecision::Allow { reason } => ("allow", *reason),
        PolicyDecision::RequireApproval { reason, .. } => ("ask", *reason),
        PolicyDecision::Deny { reason } => ("deny", *reason),
    };
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": permission,
            "permissionDecisionReason": reason,
        }
    })
}

fn deny_output(reason: &'static str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }
    })
}
