//! Agente ACP falso (Agent Client Protocol v1) para testes determinísticos.
//!
//! Fala JSON-RPC 2.0 sobre stdin/stdout, uma mensagem por linha, e é
//! **estrito**: recusa o que foge da especificação (versão como texto,
//! `cwd` relativo, `prompt` sem blocos de conteúdo...), para os testes
//! pegarem qualquer desvio do cliente.
//!
//! Opções:
//! - `--no-load`: não anuncia `loadSession`.
//! - `--auth-required`: `session/new` falha com "autenticação necessária".
//! - `--request-permission <kind>`: cada prompt pede permissão para uma
//!   ferramenta desse tipo antes de agir.
//! - `--no-reject-option`: o pedido de permissão não oferece opção de recusa.
//! - `--permission-title <título>`: título do pedido de permissão (padrão
//!   `ferramenta <kind>`).
//! - `--mcp-http`: anuncia `mcpCapabilities.http`.
//!
//! O texto do usuário é o último bloco do prompt; blocos antes dele são
//! instruções do cliente. Prompts especiais: `instrucoes` responde as
//! instruções recebidas na sessão; `mcp` responde o `mcpServers` recebido;
//! `cwd` responde a pasta da sessão; `espera` manda um
//! pedaço e só termina quando chega `session/cancel`; `muito:<n>` manda n
//! pedaços; `morre` encerra o processo no meio do turno.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

struct Config {
    load_session: bool,
    auth_required: bool,
    permission_kind: Option<String>,
    permission_title: Option<String>,
    reject_option: bool,
    mcp_http: bool,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        load_session: true,
        auth_required: false,
        permission_kind: None,
        permission_title: None,
        reject_option: true,
        mcp_http: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-load" => cfg.load_session = false,
            "--auth-required" => cfg.auth_required = true,
            "--request-permission" => cfg.permission_kind = args.next(),
            "--no-reject-option" => cfg.reject_option = false,
            "--permission-title" => cfg.permission_title = args.next(),
            "--mcp-http" => cfg.mcp_http = true,
            _ => {}
        }
    }
    cfg
}

struct Out(io::Stdout);

impl Out {
    fn send(&mut self, value: &Value) {
        let mut lock = self.0.lock();
        if let Ok(line) = serde_json::to_string(value) {
            let _ = writeln!(lock, "{line}");
            let _ = lock.flush();
        }
    }
    fn result(&mut self, id: &Value, result: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
    fn error(&mut self, id: &Value, code: i64, message: &str) {
        self.send(
            &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        );
    }
    fn update(&mut self, session: &str, update: Value) {
        self.send(&json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": { "sessionId": session, "update": update },
        }));
    }
    fn chunk(&mut self, session: &str, text: &str) {
        self.update(
            session,
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } }),
        );
    }
}

struct Session {
    cwd: String,
    /// (pergunta, resposta) de cada turno, reenviados no `session/load`.
    history: Vec<(String, String)>,
    /// Blocos de instrução recebidos antes da mensagem do usuário.
    instructions: String,
    /// `mcpServers` recebido no `session/new`.
    mcp: Value,
}

fn main() {
    let cfg = parse_args();
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = Out(io::stdout());
    let mut sessions: HashMap<String, Session> = HashMap::new();
    let mut next_session = 1u64;
    let mut next_request = 9000u64;

    while let Some(Ok(line)) = lines.next() {
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            continue;
        };
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let session_param = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        match (method, id) {
            ("initialize", Some(id)) => {
                if params.get("protocolVersion").and_then(Value::as_u64) != Some(1) {
                    out.error(&id, -32602, "protocolVersion deve ser o inteiro 1");
                    continue;
                }
                if params.get("clientCapabilities").is_none() {
                    out.error(&id, -32602, "clientCapabilities ausente");
                    continue;
                }
                out.result(
                    &id,
                    json!({
                        "protocolVersion": 1,
                        "agentCapabilities": {
                            "loadSession": cfg.load_session,
                            "promptCapabilities": { "image": false, "audio": false, "embeddedContext": false },
                            "mcpCapabilities": { "http": cfg.mcp_http, "sse": false },
                        },
                        "authMethods": [{ "id": "fake-login", "name": "Login falso" }],
                    }),
                );
            }
            ("session/new", Some(id)) => {
                if cfg.auth_required {
                    out.error(&id, -32000, "Authentication required");
                    continue;
                }
                let cwd = params
                    .get("cwd")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !std::path::Path::new(cwd).is_absolute() {
                    out.error(&id, -32602, "cwd deve ser caminho absoluto");
                    continue;
                }
                if !params.get("mcpServers").is_some_and(Value::is_array) {
                    out.error(&id, -32602, "mcpServers deve ser uma lista");
                    continue;
                }
                let sid = format!("acp-sess-{next_session}");
                next_session += 1;
                sessions.insert(
                    sid.clone(),
                    Session {
                        cwd: cwd.to_owned(),
                        history: Vec::new(),
                        instructions: String::new(),
                        mcp: params.get("mcpServers").cloned().unwrap_or(Value::Null),
                    },
                );
                out.result(&id, json!({ "sessionId": sid }));
            }
            ("session/load", Some(id)) => {
                if !cfg.load_session {
                    out.error(&id, -32601, "loadSession não suportado");
                    continue;
                }
                let Some(session) = sessions.get(&session_param) else {
                    out.error(
                        &id,
                        -32602,
                        &format!("sessão desconhecida: {session_param}"),
                    );
                    continue;
                };
                // O protocolo manda reenviar a conversa antes de responder.
                for (question, answer) in session.history.clone() {
                    out.update(
                        &session_param,
                        json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": question } }),
                    );
                    out.chunk(&session_param, &answer);
                }
                out.result(&id, Value::Null);
            }
            ("session/cancel", None) => {
                // Sem turno em andamento, não há o que cancelar.
            }
            ("session/prompt", Some(id)) => {
                if !sessions.contains_key(&session_param) {
                    out.error(
                        &id,
                        -32602,
                        &format!("sessão desconhecida: {session_param}"),
                    );
                    continue;
                }
                let Some(blocks) = params.get("prompt").and_then(Value::as_array) else {
                    out.error(
                        &id,
                        -32602,
                        "prompt deve ser uma lista de blocos de conteúdo",
                    );
                    continue;
                };
                let texts: Vec<&str> = blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                    .collect();
                let text: String = texts.last().copied().unwrap_or_default().to_owned();
                if texts.len() > 1
                    && let Some(session) = sessions.get_mut(&session_param)
                {
                    session.instructions = texts[..texts.len() - 1].join("\n");
                }
                let sid = session_param.clone();
                let mut answer = String::new();
                let mut say = |out: &mut Out, piece: &str| {
                    answer.push_str(piece);
                    out.chunk(&sid, piece);
                };
                // O cliente ecoa a mensagem do usuário? Não deve virar resposta.
                out.update(
                    &sid,
                    json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": text } }),
                );
                out.update(
                    &sid,
                    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "pensando" } }),
                );

                let mut stop = "end_turn";
                if let Some(kind) = &cfg.permission_kind {
                    let call_id = format!("call-{next_request}");
                    out.update(
                        &sid,
                        json!({
                            "sessionUpdate": "tool_call",
                            "toolCallId": call_id,
                            "title": cfg.permission_title.clone().unwrap_or_else(|| format!("ferramenta {kind}")),
                            "kind": kind,
                            "status": "pending",
                            "rawInput": { "prompt": text },
                        }),
                    );
                    let req_id = next_request;
                    next_request += 1;
                    let mut options = vec![
                        json!({ "optionId": "sempre", "name": "Sempre", "kind": "allow_always" }),
                        json!({ "optionId": "uma-vez", "name": "Permitir", "kind": "allow_once" }),
                    ];
                    if cfg.reject_option {
                        options.push(
                            json!({ "optionId": "nao", "name": "Recusar", "kind": "reject_once" }),
                        );
                    }
                    out.send(&json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "method": "session/request_permission",
                        "params": {
                            "sessionId": sid,
                            "toolCall": {
                                "toolCallId": call_id,
                                "title": cfg.permission_title.clone().unwrap_or_else(|| format!("ferramenta {kind}")),
                                "kind": kind,
                                "rawInput": { "prompt": text },
                            },
                            "options": options,
                        },
                    }));
                    // Espera a resposta (outras mensagens no meio são ignoradas,
                    // exceto o cancelamento).
                    let mut outcome = Value::Null;
                    while let Some(Ok(next)) = lines.next() {
                        let Ok(reply) = serde_json::from_str::<Value>(next.trim()) else {
                            continue;
                        };
                        if reply.get("id").and_then(Value::as_u64) == Some(req_id) {
                            outcome = reply
                                .pointer("/result/outcome")
                                .cloned()
                                .unwrap_or(Value::Null);
                            break;
                        }
                    }
                    match (
                        outcome.get("outcome").and_then(Value::as_str),
                        outcome.get("optionId").and_then(Value::as_str),
                    ) {
                        (Some("selected"), Some(option)) if option != "nao" => {
                            out.update(
                                &sid,
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": call_id, "status": "completed", "rawOutput": { "ok": true } }),
                            );
                            say(&mut out, &format!("permitido:{option}"));
                        }
                        (Some("selected"), Some(option)) => {
                            out.update(
                                &sid,
                                json!({ "sessionUpdate": "tool_call_update", "toolCallId": call_id, "status": "failed" }),
                            );
                            say(&mut out, &format!("negado:{option}"));
                        }
                        _ => stop = "cancelled",
                    }
                } else if text == "instrucoes" {
                    let instructions = sessions
                        .get(&sid)
                        .map(|s| s.instructions.clone())
                        .unwrap_or_default();
                    say(&mut out, &instructions);
                } else if text == "mcp" {
                    let mcp = sessions
                        .get(&sid)
                        .map(|s| s.mcp.to_string())
                        .unwrap_or_default();
                    say(&mut out, &mcp);
                } else if text == "cwd" {
                    let cwd = sessions
                        .get(&sid)
                        .map(|s| s.cwd.clone())
                        .unwrap_or_default();
                    say(&mut out, &cwd);
                } else if text == "espera" {
                    say(&mut out, "começando");
                    while let Some(Ok(next)) = lines.next() {
                        let Ok(m) = serde_json::from_str::<Value>(next.trim()) else {
                            continue;
                        };
                        if m.get("method").and_then(Value::as_str) == Some("session/cancel")
                            && m.get("id").is_none()
                        {
                            stop = "cancelled";
                            break;
                        }
                    }
                } else if let Some(n) = text.strip_prefix("muito:") {
                    for i in 0..n.parse::<usize>().unwrap_or(0) {
                        say(&mut out, &format!("{} ", i));
                    }
                } else if text == "morre" {
                    say(&mut out, "tchau");
                    std::process::exit(1);
                } else {
                    say(&mut out, "Echo: ");
                    say(&mut out, &text);
                }

                if stop == "end_turn"
                    && let Some(session) = sessions.get_mut(&sid)
                {
                    session.history.push((text.clone(), answer));
                }
                out.result(&id, json!({ "stopReason": stop }));
            }
            (other, Some(id)) => out.error(&id, -32601, &format!("método desconhecido: {other}")),
            (_, None) => {}
        }
    }
}
