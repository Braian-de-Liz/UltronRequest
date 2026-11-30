//! Testes de contrato SSE para Anthropic e OpenAI-compatible (TDD.md, Fase 3).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use ultron_providers::{LlmError, LlmEvent, StopReason, decode_anthropic_sse, decode_openai_sse};

#[test]
fn anthropic_plain_text_and_extended_thinking() {
    let fixture = "\
event: message_start\n\
data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\"}}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"pensando...\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"Olá, \"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"text_delta\",\"text\":\"mundo!\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

    let events = decode_anthropic_sse(fixture).unwrap();
    assert_eq!(
        events,
        vec![
            LlmEvent::ThinkingDelta {
                text: "pensando...".to_owned()
            },
            LlmEvent::TextDelta {
                text: "Olá, ".to_owned()
            },
            LlmEvent::TextDelta {
                text: "mundo!".to_owned()
            },
            LlmEvent::Done {
                stop_reason: StopReason::EndTurn
            },
        ]
    );
}

#[test]
fn anthropic_multiple_tools_with_fragmented_json() {
    let fixture = "\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Vou ler dois arquivos.\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"Read\",\"input\":{}}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"file_path\\\": \"}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"a.rs\\\"}\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":1}\n\n\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_2\",\"name\":\"Read\",\"input\":{}}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"file_path\\\":\\\"b.rs\\\"}\"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":2}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";

    let events = decode_anthropic_sse(fixture).unwrap();
    assert_eq!(
        events,
        vec![
            LlmEvent::TextDelta {
                text: "Vou ler dois arquivos.".to_owned()
            },
            LlmEvent::ToolUse {
                call_id: "toolu_1".to_owned(),
                name: "Read".to_owned(),
                input: json!({ "file_path": "a.rs" }),
            },
            LlmEvent::ToolUse {
                call_id: "toolu_2".to_owned(),
                name: "Read".to_owned(),
                input: json!({ "file_path": "b.rs" }),
            },
            LlmEvent::Done {
                stop_reason: StopReason::ToolUse
            },
        ]
    );
}

#[test]
fn anthropic_max_tokens_and_error_cases() {
    let max_tokens = "\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"cortado\"}}\n\n\
event: message_delta\n\
data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"max_tokens\"}}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";
    let events = decode_anthropic_sse(max_tokens).unwrap();
    assert_eq!(
        events.last(),
        Some(&LlmEvent::Done {
            stop_reason: StopReason::MaxTokens
        })
    );

    // Stream cortado sem message_stop
    let truncated = "\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"oi\"}}\n\n";
    assert_eq!(
        decode_anthropic_sse(truncated).unwrap_err(),
        LlmError::StreamTruncated
    );

    // JSON de tool incompleto
    let bad_tool = "\
event: content_block_start\n\
data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"Write\",\"input\":{}}}\n\n\
event: content_block_delta\n\
data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"file_path\\\": \"}}\n\n\
event: content_block_stop\n\
data: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: message_stop\n\
data: {\"type\":\"message_stop\"}\n\n";
    assert!(matches!(
        decode_anthropic_sse(bad_tool).unwrap_err(),
        LlmError::InvalidToolJson { call_id, name, .. } if call_id == "t1" && name == "Write"
    ));

    // Resposta vazia
    let empty = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    assert_eq!(
        decode_anthropic_sse(empty).unwrap_err(),
        LlmError::EmptyResponse
    );
}

#[test]
fn openai_text_reasoning_fragmented_tools_and_max_tokens() {
    let fixture = "\
data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"analisando\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"content\":\"Vou ler.\"}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"function\":{\"name\":\"Read\",\"arguments\":\"{\\\"file_\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"path\\\":\\\"a.rs\\\"}\"}}]}}]}\n\n\
data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n\
data: [DONE]\n\n";

    let events = decode_openai_sse(fixture).unwrap();
    assert_eq!(
        events,
        vec![
            LlmEvent::ThinkingDelta {
                text: "analisando".to_owned()
            },
            LlmEvent::TextDelta {
                text: "Vou ler.".to_owned()
            },
            LlmEvent::ToolUse {
                call_id: "call_1".to_owned(),
                name: "Read".to_owned(),
                input: json!({ "file_path": "a.rs" }),
            },
            LlmEvent::Done {
                stop_reason: StopReason::ToolUse
            },
        ]
    );

    let max_tokens = "\
data: {\"choices\":[{\"delta\":{\"content\":\"fim\"},\"finish_reason\":\"length\"}]}\n\n\
data: [DONE]\n\n";
    assert_eq!(
        decode_openai_sse(max_tokens).unwrap().last(),
        Some(&LlmEvent::Done {
            stop_reason: StopReason::MaxTokens
        })
    );

    // Stream cortado
    assert_eq!(
        decode_openai_sse("data: {\"choices\":[{\"delta\":{\"content\":\"oi\"}}]}\n\n")
            .unwrap_err(),
        LlmError::StreamTruncated
    );

    // JSON de tool incompleto
    let bad_tool = "\
data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"Write\",\"arguments\":\"{\\\"a\\\":\"}}]}}]}\n\n\
data: [DONE]\n\n";
    assert!(matches!(
        decode_openai_sse(bad_tool).unwrap_err(),
        LlmError::InvalidToolJson { call_id, name, .. } if call_id == "c1" && name == "Write"
    ));

    // Resposta vazia
    assert_eq!(
        decode_openai_sse("data: [DONE]\n\n").unwrap_err(),
        LlmError::EmptyResponse
    );
}

#[test]
fn http_status_errors_map_to_typed_llm_errors() {
    assert_eq!(
        LlmError::from_http_status(401, None, "invalid api key"),
        LlmError::Unauthorized
    );
    assert_eq!(
        LlmError::from_http_status(429, Some("15"), "rate limited"),
        LlmError::RateLimited {
            retry_after_secs: Some(15)
        }
    );
    assert!(LlmError::from_http_status(429, Some("5"), "").is_retryable());
    assert!(LlmError::from_http_status(503, None, "overloaded").is_retryable());
    assert!(!LlmError::Unauthorized.is_retryable());
    assert_eq!(
        LlmError::from_http_status(400, None, "context_length_exceeded: prompt is too long"),
        LlmError::ContextLengthExceeded
    );
}
