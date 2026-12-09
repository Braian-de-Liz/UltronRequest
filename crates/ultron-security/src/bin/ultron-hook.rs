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
//!
//! `ultron-hook mcp-proxy --url http://127.0.0.1:<porta>/mcp` é a ponte stdio
//! para agentes ACP que só aceitam MCP por stdio: cada linha JSON-RPC do
//! stdin vai por POST ao servidor MCP do Ultron (token em `ULTRON_MCP_TOKEN`)
//! e a resposta volta numa linha do stdout. A política continua no Ultron.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde::Deserialize;
use serde_json::{Value, json};
use ultron_security::{
    FileScope, JsonlAudit, PathError, PolicyConfig, PolicyDecision, PolicyEngine, PolicyRequest,
    RequestError, ToolCall, redact_json,
};
use uuid::Uuid;

const MAX_PAYLOAD_BYTES: u64 = 1 << 20;
const DEFAULT_TIMEOUT_MS: u64 = 500;
/// Variável com a sessão do Ultron, definida pelo provedor a cada turno.
const SESSION_ENV: &str = "ULTRON_SESSION_ID";
/// Endereço (`http://127.0.0.1:porta/approval`) e token do app para pedir
/// aprovação ao humano. Sem eles, `RequireApproval` vira `ask` como antes.
const APPROVAL_URL_ENV: &str = "ULTRON_APPROVAL_URL";
const APPROVAL_TOKEN_ENV: &str = "ULTRON_APPROVAL_TOKEN";
const APPROVAL_TIMEOUT_ENV: &str = "ULTRON_APPROVAL_TIMEOUT_SECS";
const DEFAULT_APPROVAL_TIMEOUT_SECS: u64 = 300;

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
    /// Escopo de arquivos (JSON de `FileScope`), relido a cada chamada para
    /// valer na hora quando o app muda as pastas liberadas.
    scope: Option<PathBuf>,
    timeout: Duration,
}

/// Token do servidor MCP do Ultron para a ponte `mcp-proxy`.
const MCP_TOKEN_ENV: &str = "ULTRON_MCP_TOKEN";
/// Uma chamada pode esperar o humano aprovar no modal.
const MCP_PROXY_WAIT: Duration = Duration::from_secs(30 * 60);

fn main() {
    let mut raw = std::env::args().skip(1);
    if raw.next().as_deref() == Some("mcp-proxy") {
        std::process::exit(mcp_proxy(raw));
    }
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
        let mut scope = None;
        let mut timeout_ms = DEFAULT_TIMEOUT_MS;
        let mut args = args.into_iter();

        match args.next().as_deref() {
            Some("pretooluse") => {}
            Some("version") => {
                println!("ultron-hook {}", ultron_security::HOOK_PROTOCOL);
                std::process::exit(0);
            }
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
                "--scope" => scope = Some(PathBuf::from(take(&mut args, "--scope")?)),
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
            scope,
            timeout: Duration::from_millis(timeout_ms),
        })
    }
}

fn mcp_proxy(mut args: impl Iterator<Item = String>) -> i32 {
    let url = match (args.next().as_deref(), args.next()) {
        (Some("--url"), Some(url)) => url,
        _ => {
            eprintln!("uso: ultron-hook mcp-proxy --url http://127.0.0.1:<porta>/mcp");
            return 2;
        }
    };
    let token = std::env::var(MCP_TOKEN_ENV).unwrap_or_default();
    let stdin = std::io::stdin();
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::BufRead::read_line(&mut stdin.lock(), &mut line) {
            Ok(0) | Err(_) => return 0,
            Ok(_) => {}
        }
        let request = line.trim();
        if request.is_empty() {
            continue;
        }
        let reply = match post_json(&url, &token, request, MCP_PROXY_WAIT) {
            Ok(Some(body)) => body,
            Ok(None) => continue, // notificação: sem resposta
            Err(why) => {
                // Pedido com id recebe um erro JSON-RPC; notificação, nada.
                let Some(id) = serde_json::from_str::<Value>(request)
                    .ok()
                    .and_then(|v| v.get("id").cloned())
                else {
                    continue;
                };
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": { "code": -32603, "message": format!("Ultron indisponível: {why}") },
                })
                .to_string()
            }
        };
        let mut stdout = std::io::stdout().lock();
        if stdout
            .write_all(reply.trim().as_bytes())
            .and_then(|()| stdout.write_all(b"\n"))
            .and_then(|()| stdout.flush())
            .is_err()
        {
            return 0;
        }
    }
}

/// POST de uma mensagem JSON-RPC ao MCP do Ultron (só loopback). `None`
/// quando o servidor não tem o que responder (202).
fn post_json(url: &str, token: &str, body: &str, wait: Duration) -> Result<Option<String>, String> {
    use std::net::{SocketAddr, TcpStream};
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| String::from("URL sem http://"))?;
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let addr: SocketAddr = host
        .parse()
        .map_err(|_| String::from("endereço inválido"))?;
    if !addr.ip().is_loopback() {
        return Err(String::from("só loopback"));
    }
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(wait))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|e| e.to_string())?;
    let (head, body) = response
        .split_once("\r\n\r\n")
        .ok_or_else(|| String::from("resposta HTTP inválida"))?;
    let status = head.split_whitespace().nth(1).unwrap_or("");
    match status {
        "200" if !body.trim().is_empty() => Ok(Some(body.to_owned())),
        "200" | "202" => Ok(None),
        other => Err(format!("HTTP {other}")),
    }
}

fn take(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} exige um valor"))
}

fn usage() -> String {
    String::from(
        "uso: ultron-hook version | ultron-hook mcp-proxy --url <mcp> | ultron-hook pretooluse --policy <policy.json> --audit <audit.jsonl> \
         [--session <uuid> | env ULTRON_SESSION_ID] --root <diretório> [--scope <escopo.json>] [--provider <id>] [--project <nome>] [--timeout-ms N]",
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

    let tool_name = payload.tool_name.clone();
    let redacted_input = redact_json(&payload.tool_input);
    // Sem o arquivo de escopo que o app indicou, nada passa (fail-closed).
    let scope = match &args.scope {
        None => FileScope::default(),
        Some(path) => std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<FileScope>(&text).ok())
            .ok_or("escopo de arquivos indisponível")?,
    };
    let request = PolicyRequest::parse_in(
        ToolCall {
            session_id: args.session,
            provider_id: args.provider.clone(),
            project: args.project.clone(),
            tool: payload.tool_name,
            input: payload.tool_input,
            root: args.root.clone(),
        },
        &scope,
    )
    .map_err(|e| match e {
        RequestError::Path(PathError::Blocked) => "pasta protegida",
        RequestError::Path(_) => "caminho fora das pastas liberadas",
        _ => "entrada malformada",
    })?;

    let timeout = chrono::Duration::from_std(args.timeout).unwrap_or(chrono::Duration::zero());
    let deadline = Utc::now() + timeout;
    let decision = engine.decide_with_deadline(&request, Utc::now(), Some(deadline));

    if started.elapsed() > args.timeout {
        // O prazo estourou depois da auditoria: a execução continua negada.
        return Ok(PolicyDecision::deny("prazo esgotado"));
    }

    // Pede ao humano pelo app (modal do Ultron), quando o app oferece.
    if let PolicyDecision::RequireApproval { reason, .. } = &decision
        && let (Ok(url), Ok(token)) = (
            std::env::var(APPROVAL_URL_ENV),
            std::env::var(APPROVAL_TOKEN_ENV),
        )
    {
        let body = json!({
            "session_id": args.session,
            "provider_id": args.provider,
            "tool": tool_name,
            "input": redacted_input,
            "call_hash": request.call_hash(),
            "reason": reason,
        });
        let wait = std::env::var(APPROVAL_TIMEOUT_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(DEFAULT_APPROVAL_TIMEOUT_SECS);
        // Qualquer falha (app fora, prazo, resposta estranha) nega.
        return Ok(
            match ask_app(&url, &token, &body, Duration::from_secs(wait)) {
                Some((true, approval_id)) => {
                    match engine.grant_pending_approval(
                        &request,
                        approval_id,
                        Utc::now(),
                        chrono::Duration::minutes(5),
                    ) {
                        Some(_) => engine.decide(&request, Utc::now()),
                        None => {
                            PolicyDecision::deny("aprovação não corresponde à chamada pendente")
                        }
                    }
                }
                Some((false, _)) => PolicyDecision::deny("negado pelo usuário"),
                None => PolicyDecision::deny("aprovação indisponível ou expirada"),
            },
        );
    }
    Ok(decision)
}

/// POST no servidor de aprovação do app (só loopback, HTTP/1.1 simples).
/// Devolve `(aprovado, id da aprovação)`.
fn ask_app(url: &str, token: &str, body: &Value, wait: Duration) -> Option<(bool, Uuid)> {
    use std::net::{SocketAddr, TcpStream};
    let rest = url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/').map_or((rest, "/"), |(h, p)| (h, p));
    let addr: SocketAddr = host.parse().ok()?;
    if !addr.ip().is_loopback() {
        return None;
    }
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
    stream.set_read_timeout(Some(wait)).ok()?;
    let payload = body.to_string();
    let request = format!(
        "POST /{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = String::new();
    stream.read_to_string(&mut response).ok()?;
    let (head, body) = response.split_once("\r\n\r\n")?;
    if !head.starts_with("HTTP/1.1 200") {
        return None;
    }
    let value: Value = serde_json::from_str(body.trim()).ok()?;
    let approved = value.get("approved")?.as_bool()?;
    let id = value
        .get("approval_id")
        .and_then(Value::as_str)
        .and_then(|v| Uuid::parse_str(v).ok())
        .unwrap_or_else(Uuid::now_v7);
    Some((approved, id))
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
