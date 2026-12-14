//! Servidor de aprovação para agentes externos (Claude Code via `ultron-hook`).
//!
//! Quando a política pede aprovação para uma ferramenta do Claude Code, o
//! hook faz `POST /approval` aqui e espera. O pedido vira o mesmo evento
//! `approval.requested` do motor Nativo, então a interface mostra o mesmo
//! modal. A resposta do humano volta ao hook, que concede a aprovação para a
//! chamada exata e decide de novo. Só loopback, com token.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use ultron_core::{ApprovalGate, ApprovalRequest, ApprovalResponse, UltronCore};
use ultron_events::{Event, EventSource, types};
use uuid::Uuid;

use crate::approvals::UiApprovalGate;

const MAX_BODY: usize = 1 << 20;

#[derive(Debug)]
pub struct ApprovalServer {
    pub url: String,
    pub token: String,
    shutdown: watch::Sender<bool>,
}

impl Drop for ApprovalServer {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
    }
}

pub async fn start_approval_server(
    core: UltronCore,
    gate: Arc<UiApprovalGate>,
    wait: Duration,
) -> std::io::Result<ApprovalServer> {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
    let addr = listener.local_addr()?;
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let (shutdown, mut rx) = watch::channel(false);
    let expected = token.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = rx.changed() => if *rx.borrow() { break },
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { continue };
                    let (core, gate, token) = (core.clone(), gate.clone(), expected.clone());
                    tokio::spawn(async move {
                        let _ = handle(stream, &core, &gate, &token, wait).await;
                    });
                }
            }
        }
    });
    Ok(ApprovalServer {
        url: format!("http://{addr}/approval"),
        token,
        shutdown,
    })
}

async fn respond(stream: &mut TcpStream, status: &str, body: &Value) -> std::io::Result<()> {
    let body = body.to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.flush().await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn handle(
    stream: TcpStream,
    core: &UltronCore,
    gate: &UiApprovalGate,
    token: &str,
    wait: Duration,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (method, path) = (method.to_owned(), path.to_owned());
    let mut length = 0usize;
    let mut auth = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).await? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = v.trim().parse().unwrap_or(0),
                "authorization" => auth = Some(v.trim().to_owned()),
                _ => {}
            }
        }
    }
    let mut body = vec![0u8; length.min(MAX_BODY)];
    reader.read_exact(&mut body).await?;
    let mut stream = reader.into_inner();

    let authorized = auth
        .as_deref()
        .and_then(|a| a.strip_prefix("Bearer "))
        .is_some_and(|t| constant_time_eq(t.as_bytes(), token.as_bytes()));
    if !authorized {
        return respond(
            &mut stream,
            "401 Unauthorized",
            &json!({ "error": "token" }),
        )
        .await;
    }
    if method != "POST" || path != "/approval" || length > MAX_BODY {
        return respond(&mut stream, "404 Not Found", &json!({ "error": "rota" })).await;
    }
    let Ok(input) = serde_json::from_slice::<Value>(&body) else {
        return respond(&mut stream, "400 Bad Request", &json!({ "error": "json" })).await;
    };
    let text = |k: &str| {
        input
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let Ok(session_id) = Uuid::parse_str(&text("session_id")) else {
        return respond(
            &mut stream,
            "400 Bad Request",
            &json!({ "error": "sessão" }),
        )
        .await;
    };
    let request = ApprovalRequest {
        approval_id: core.ports().ids.new_id(),
        session_id,
        provider_id: text("provider_id"),
        tool: text("tool"),
        input: input.get("input").cloned().unwrap_or(Value::Null),
        call_hash: text("call_hash"),
        reason: text("reason"),
        target: None,
        grant_key: None,
        grant_blocked: false,
    };
    let approval_id = request.approval_id;
    let response = ask_human(core, gate, request, wait).await;
    respond(
        &mut stream,
        "200 OK",
        &json!({
            "approved": response == ApprovalResponse::Approved,
            "approval_id": approval_id,
        }),
    )
    .await
}

/// Mostra o pedido no modal (evento `approval.requested`) e espera o humano
/// até `wait`. Usado pelo hook do Claude Code e pelos agentes ACP.
pub(crate) async fn ask_human(
    core: &UltronCore,
    gate: &UiApprovalGate,
    request: ApprovalRequest,
    wait: Duration,
) -> ApprovalResponse {
    let approval_id = request.approval_id;
    let session_id = request.session_id;
    let provider = request.provider_id.clone();
    if gate.standing_approval(&request) {
        emit(
            core,
            session_id,
            &provider,
            types::APPROVAL_AUTO,
            serde_json::to_value(&request).unwrap_or(Value::Null),
        )
        .await;
        return ApprovalResponse::Approved;
    }
    let mut payload = serde_json::to_value(&request).unwrap_or(Value::Null);
    payload["grantable"] = json!(gate.grantable(&request));
    emit(
        core,
        session_id,
        &provider,
        types::APPROVAL_REQUESTED,
        payload,
    )
    .await;
    let response = tokio::time::timeout(wait, gate.request(request))
        .await
        .unwrap_or(ApprovalResponse::TimedOut);
    emit(
        core,
        session_id,
        &provider,
        types::APPROVAL_RESOLVED,
        json!({ "approval_id": approval_id, "response": response.as_str() }),
    )
    .await;
    response
}

async fn emit(core: &UltronCore, session_id: Uuid, provider: &str, kind: &str, payload: Value) {
    let event = Event::new(
        core.ports().ids.new_id(),
        kind,
        core.ports().clock.now(),
        session_id,
        EventSource::Provider {
            id: provider.to_owned(),
        },
        payload,
    );
    let _ = core.store().append_event(event.clone()).await;
    core.events().publish(event);
}
