//! Servidor ACP (Agent Client Protocol) falso para testes determinísticos da Fase 9.
//!
//! Comunica-se em JSON-RPC 2.0 sobre stdin/stdout (uma mensagem por linha).

use std::collections::HashSet;
use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

struct Config {
    streaming: bool,
    session_resume: bool,
    mcp_support: bool,
    permission_tool: Option<String>,
}

fn parse_args() -> Config {
    let mut cfg = Config {
        streaming: true,
        session_resume: true,
        mcp_support: true,
        permission_tool: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--no-streaming" => cfg.streaming = false,
            "--no-resume" => cfg.session_resume = false,
            "--no-mcp" => cfg.mcp_support = false,
            "--request-permission" => {
                cfg.permission_tool = args.next();
            }
            _ => {}
        }
    }
    cfg
}

fn write_json(stdout: &mut io::StdoutLock<'_>, value: &Value) {
    if let Ok(line) = serde_json::to_string(value) {
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }
}

fn send_update(stdout: &mut io::StdoutLock<'_>, session_id: &str, update: Value) {
    write_json(
        stdout,
        &json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": session_id,
                "update": update,
            }
        }),
    );
}

fn main() {
    let cfg = parse_args();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut lines = stdin.lock().lines();
    let mut out = stdout.lock();

    let mut sessions: HashSet<String> = HashSet::new();
    let mut next_session: u64 = 1;
    let mut next_server_req: u64 = 9000;

    while let Some(Ok(line)) = lines.next() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            continue;
        };
        let id = msg.get("id").cloned().unwrap_or(Value::Null);
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        match method {
            "initialize" => {
                write_json(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "protocolVersion": "1.0",
                            "capabilities": {
                                "streaming": cfg.streaming,
                                "session_resume": cfg.session_resume,
                                "interactive_input": true,
                                "permission_requests": true,
                                "structured_events": true,
                                "image_input": false,
                                "tool_observation": true,
                                "hooks": false,
                                "mcp_support": cfg.mcp_support,
                            }
                        }
                    }),
                );
            }
            "session/new" => {
                let sid = format!("kiro-sess-{next_session}");
                next_session += 1;
                sessions.insert(sid.clone());
                write_json(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "sessionId": sid }
                    }),
                );
            }
            "session/resume" => {
                let sid = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if sessions.contains(sid) {
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "sessionId": sid }
                        }),
                    );
                } else {
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32004, "message": format!("sessão desconhecida: {sid}") }
                        }),
                    );
                }
            }
            "session/cancel" => {
                let sid = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if sessions.contains(sid) {
                    send_update(&mut out, sid, json!({ "type": "cancelled" }));
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "cancelled": true }
                        }),
                    );
                } else {
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32004, "message": format!("sessão desconhecida: {sid}") }
                        }),
                    );
                }
            }
            "session/prompt" => {
                let sid = params
                    .get("sessionId")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !sessions.contains(sid) {
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": { "code": -32004, "message": format!("sessão desconhecida: {sid}") }
                        }),
                    );
                    continue;
                }
                let text = params
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default();

                // Se configurado para pedir permissão, realiza chamada bidirecional
                // `session/request_permission` ao cliente antes de agir.
                if let Some(tool) = &cfg.permission_tool {
                    let req_id = next_server_req;
                    next_server_req += 1;
                    let call_id = format!("acp-call-{req_id}");
                    write_json(
                        &mut out,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": req_id,
                            "method": "session/request_permission",
                            "params": {
                                "session_id": sid,
                                "call_id": call_id,
                                "tool": tool,
                                "input": { "prompt": text },
                            }
                        }),
                    );

                    // Aguarda a resposta do cliente ACP.
                    let allowed = if let Some(Ok(resp_line)) = lines.next() {
                        serde_json::from_str::<Value>(resp_line.trim())
                            .ok()
                            .and_then(|v| {
                                v.get("result")
                                    .and_then(|r| r.get("decision"))
                                    .and_then(Value::as_str)
                                    .map(|d| d == "allow")
                            })
                            .unwrap_or(false)
                    } else {
                        false
                    };

                    if allowed {
                        send_update(
                            &mut out,
                            sid,
                            json!({
                                "type": "tool_call",
                                "callId": call_id,
                                "name": tool,
                                "input": { "prompt": text },
                            }),
                        );
                        send_update(
                            &mut out,
                            sid,
                            json!({
                                "type": "tool_call_update",
                                "callId": call_id,
                                "output": { "status": "ok" },
                                "isError": false,
                            }),
                        );
                        send_update(
                            &mut out,
                            sid,
                            json!({
                                "type": "agent_message_chunk",
                                "text": format!("permitido:{tool}"),
                            }),
                        );
                    } else {
                        send_update(
                            &mut out,
                            sid,
                            json!({
                                "type": "agent_message_chunk",
                                "text": format!("negado:{tool}"),
                            }),
                        );
                    }
                } else {
                    send_update(
                        &mut out,
                        sid,
                        json!({
                            "type": "agent_message_chunk",
                            "text": "Echo: ",
                        }),
                    );
                    send_update(
                        &mut out,
                        sid,
                        json!({
                            "type": "agent_message_chunk",
                            "text": text,
                        }),
                    );
                }

                send_update(&mut out, sid, json!({ "type": "turn_completed" }));
                write_json(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": { "ok": true }
                    }),
                );
            }
            _ => {
                write_json(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32601, "message": format!("método desconhecido: {method}") }
                    }),
                );
            }
        }
    }
}
