//! `HttpLlmProvider` contra um servidor HTTP local que imita as APIs da
//! Anthropic e OpenAI-compatible. Sem rede externa: o servidor responde em
//! 127.0.0.1 e o stream chega em pedaços cortados no meio das linhas.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ultron_providers::{
    HttpLlmConfig, HttpLlmProvider, LlmError, LlmEvent, LlmMessage, LlmProvider, LlmRequest,
    StopReason, ToolDefinition, ToolUseCall,
};

#[derive(Debug, Clone, Default)]
struct Captured {
    request_line: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Captured {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Sobe um servidor que atende uma requisição e devolve `status`, cabeçalhos
/// extras e o corpo em pedaços de `chunk` bytes.
async fn serve_once(
    status: &'static str,
    extra_headers: &'static str,
    body: String,
    chunk: usize,
) -> (String, Arc<Mutex<Captured>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Captured::default()));
    let sink = captured.clone();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut raw = Vec::new();
        let mut buf = [0u8; 4096];
        let header_end = loop {
            let n = stream.read(&mut buf).await.unwrap();
            raw.extend_from_slice(&buf[..n]);
            if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
        let mut lines = head.split("\r\n");
        let request_line = lines.next().unwrap().to_owned();
        let headers: Vec<(String, String)> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()))
            .collect();
        let len: usize = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .map(|(_, v)| v.parse().unwrap())
            .unwrap_or(0);
        while raw.len() < header_end + len {
            let n = stream.read(&mut buf).await.unwrap();
            raw.extend_from_slice(&buf[..n]);
        }
        let req_body: Value = serde_json::from_slice(&raw[header_end..header_end + len]).unwrap();
        *sink.lock().unwrap() = Captured {
            request_line,
            headers,
            body: req_body,
        };

        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/event-stream\r\n{extra_headers}connection: close\r\n\r\n"
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        for piece in body.as_bytes().chunks(chunk.max(1)) {
            stream.write_all(piece).await.unwrap();
            stream.flush().await.unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let _ = stream.shutdown().await;
    });
    (format!("http://{addr}"), captured)
}

async fn collect(mut rx: ultron_providers::LlmEventStream) -> Vec<LlmEvent> {
    let mut out = Vec::new();
    while let Some(ev) = rx.recv().await {
        out.push(ev);
    }
    out
}

fn request_with_history() -> LlmRequest {
    LlmRequest {
        model: "modelo-x".into(),
        messages: vec![
            LlmMessage::system("Você é o Ultron."),
            LlmMessage::user("leia a.rs"),
            LlmMessage::assistant(
                "Lendo.",
                vec![ToolUseCall {
                    call_id: "call_1".into(),
                    name: "read_file".into(),
                    input: json!({ "path": "a.rs" }),
                }],
            ),
            LlmMessage::tool_result("call_1", "fn main() {}", false),
            LlmMessage::user("e agora?"),
        ],
        max_tokens: None,
        tools: vec![ToolDefinition {
            name: "read_file".into(),
            description: "Lê um arquivo".into(),
            input_schema: json!({ "type": "object", "properties": { "path": { "type": "string" } } }),
        }],
    }
}

const ANTHROPIC_SSE: &str = "event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"id\":\"m1\"}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Olá, \"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"vou ler.\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_9\",\"name\":\"read_file\",\"input\":{}}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"pa\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"th\\\":\\\"b.rs\\\"}\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

#[tokio::test]
async fn anthropic_streams_text_and_tool_use_from_fragmented_chunks() {
    let (base, captured) = serve_once("200 OK", "", ANTHROPIC_SSE.to_owned(), 7).await;
    let mut config = HttpLlmConfig::anthropic("sk-teste");
    config.base_url = base;
    let provider = HttpLlmProvider::new(config).unwrap();

    let events = collect(provider.stream(request_with_history()).await.unwrap()).await;
    assert_eq!(
        events,
        vec![
            LlmEvent::TextDelta {
                text: "Olá, ".into()
            },
            LlmEvent::TextDelta {
                text: "vou ler.".into()
            },
            LlmEvent::ToolUse {
                call_id: "toolu_9".into(),
                name: "read_file".into(),
                input: json!({ "path": "b.rs" }),
            },
            LlmEvent::Done {
                stop_reason: StopReason::ToolUse
            },
        ]
    );

    let req = captured.lock().unwrap().clone();
    assert_eq!(req.request_line, "POST /v1/messages HTTP/1.1");
    assert_eq!(req.header("x-api-key"), Some("sk-teste"));
    assert_eq!(req.header("anthropic-version"), Some("2023-06-01"));
    let body = req.body;
    assert_eq!(body["model"], "modelo-x");
    assert_eq!(body["stream"], true);
    assert_eq!(body["max_tokens"], 4096);
    assert_eq!(body["system"], "Você é o Ultron.");
    assert_eq!(body["tools"][0]["name"], "read_file");
    // user, assistant(text + tool_use), user(tool_result + texto unidos)
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["content"][1]["type"], "tool_use");
    assert_eq!(messages[1]["content"][1]["id"], "call_1");
    assert_eq!(messages[2]["role"], "user");
    assert_eq!(messages[2]["content"][0]["type"], "tool_result");
    assert_eq!(messages[2]["content"][0]["tool_use_id"], "call_1");
    assert_eq!(messages[2]["content"][1]["text"], "e agora?");
}

#[tokio::test]
async fn openai_compatible_streams_and_sends_tool_history() {
    let sse = "data: {\"choices\":[{\"delta\":{\"content\":\"Oi\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"x\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";
    let (base, captured) = serve_once("200 OK", "", sse.to_owned(), 5).await;
    let mut config = HttpLlmConfig::openai_compatible("ollama", format!("{base}/v1"));
    config.api_key = Some("tok".into());
    let provider = HttpLlmProvider::new(config).unwrap();

    let events = collect(provider.stream(request_with_history()).await.unwrap()).await;
    assert_eq!(
        events,
        vec![
            LlmEvent::TextDelta { text: "Oi".into() },
            LlmEvent::ToolUse {
                call_id: "c1".into(),
                name: "read_file".into(),
                input: json!({ "path": "x" }),
            },
            LlmEvent::Done {
                stop_reason: StopReason::ToolUse
            },
        ]
    );

    let req = captured.lock().unwrap().clone();
    assert_eq!(req.request_line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(req.header("authorization"), Some("Bearer tok"));
    let messages = req.body["messages"].as_array().unwrap().clone();
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(
        messages[2]["tool_calls"][0]["function"]["arguments"],
        "{\"path\":\"a.rs\"}"
    );
    assert_eq!(messages[3]["role"], "tool");
    assert_eq!(messages[3]["tool_call_id"], "call_1");
    assert_eq!(req.body["tools"][0]["type"], "function");
}

#[tokio::test]
async fn http_errors_become_typed_errors() {
    let (base, _) = serve_once(
        "429 Too Many Requests",
        "retry-after: 7\r\n",
        "{\"error\":\"slow down\"}".to_owned(),
        64,
    )
    .await;
    let mut config = HttpLlmConfig::anthropic("k");
    config.base_url = base;
    let err = HttpLlmProvider::new(config)
        .unwrap()
        .stream(request_with_history())
        .await
        .unwrap_err();
    assert_eq!(
        err,
        LlmError::RateLimited {
            retry_after_secs: Some(7)
        }
    );

    let (base, _) = serve_once("401 Unauthorized", "", "{}".to_owned(), 64).await;
    let mut config = HttpLlmConfig::openai_compatible("x", base);
    config.api_key = Some("errada".into());
    let err = HttpLlmProvider::new(config)
        .unwrap()
        .stream(request_with_history())
        .await
        .unwrap_err();
    assert_eq!(err, LlmError::Unauthorized);
}

#[tokio::test]
async fn truncated_stream_ends_with_an_error_event() {
    let cut = ANTHROPIC_SSE.split("event: message_stop").next().unwrap();
    let (base, _) = serve_once("200 OK", "", cut.to_owned(), 11).await;
    let mut config = HttpLlmConfig::anthropic("k");
    config.base_url = base;
    let events = collect(
        HttpLlmProvider::new(config)
            .unwrap()
            .stream(request_with_history())
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        events.last(),
        Some(&LlmEvent::Error {
            error: LlmError::StreamTruncated
        })
    );
}

#[tokio::test]
async fn unreachable_server_is_a_retryable_error_without_leaking_the_url() {
    // Porta fechada em loopback.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let mut config = HttpLlmConfig::anthropic("sk-nao-vaza");
    config.base_url = format!("http://{addr}");
    let err = HttpLlmProvider::new(config)
        .unwrap()
        .stream(request_with_history())
        .await
        .unwrap_err();
    assert!(err.is_retryable(), "{err:?}");
    let text = err.to_string();
    assert!(!text.contains("sk-nao-vaza"));
    assert!(!text.contains(&addr.port().to_string()));
}
