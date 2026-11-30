//! Decodificadores SSE puros para Anthropic e OpenAI-compatible (TDD.md, Fase 3).
//!
//! Operam sobre texto SSE sem rede, permitindo testar fixtures gravadas de cada
//! provedor e garantir comportamento observável idêntico ao trocar de adaptador.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::Value;

use crate::{
    LlmError, LlmEvent, LlmEventStream, LlmProvider, LlmRequest, LlmResult, ModelCapabilities,
    StopReason, llm_event_channel,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SseFormat {
    Anthropic,
    OpenAiCompatible,
}

#[derive(Debug, Default)]
struct PendingTool {
    call_id: String,
    name: String,
    args_json: String,
}

/// Decodificador incremental de SSE: recebe uma linha por vez e devolve os
/// eventos assim que ficam prontos. É o mesmo código para fixtures gravadas
/// (`decode_*_sse`) e para o stream HTTP real, então o comportamento
/// observável é idêntico nos dois casos.
#[derive(Debug)]
pub struct SseDecoder {
    format: SseFormat,
    pending_tools: BTreeMap<usize, PendingTool>,
    stop_reason: StopReason,
    saw_stop: bool,
    saw_content: bool,
    current_event: Option<String>,
    data_lines: Vec<String>,
}

impl SseDecoder {
    pub fn new(format: SseFormat) -> Self {
        Self {
            format,
            pending_tools: BTreeMap::new(),
            stop_reason: StopReason::EndTurn,
            saw_stop: false,
            saw_content: false,
            current_event: None,
            data_lines: Vec::new(),
        }
    }

    /// O provedor já sinalizou o fim do stream.
    pub fn is_finished(&self) -> bool {
        self.saw_stop
    }

    /// Processa uma linha (sem o `\n`).
    pub fn push_line(&mut self, line: &str) -> LlmResult<Vec<LlmEvent>> {
        let line = line.trim_end_matches('\r');
        match self.format {
            SseFormat::Anthropic => self.push_anthropic_line(line),
            SseFormat::OpenAiCompatible => self.push_openai_line(line),
        }
    }

    /// Fecha o stream: valida o término e emite os eventos finais.
    pub fn finish(mut self) -> LlmResult<Vec<LlmEvent>> {
        match self.format {
            SseFormat::Anthropic => {
                let mut events = self.push_anthropic_line("")?;
                if !self.saw_stop {
                    return Err(LlmError::StreamTruncated);
                }
                if let Some((_idx, leftover)) = self.pending_tools.into_iter().next() {
                    return Err(LlmError::InvalidToolJson {
                        call_id: leftover.call_id,
                        name: leftover.name,
                        raw: leftover.args_json,
                    });
                }
                if !self.saw_content {
                    return Err(LlmError::EmptyResponse);
                }
                events.push(LlmEvent::Done {
                    stop_reason: self.stop_reason,
                });
                Ok(events)
            }
            SseFormat::OpenAiCompatible => {
                if !self.saw_stop {
                    return Err(LlmError::StreamTruncated);
                }
                let mut events = Vec::new();
                for (_index, tool) in std::mem::take(&mut self.pending_tools) {
                    let raw_json = if tool.args_json.trim().is_empty() {
                        "{}"
                    } else {
                        tool.args_json.as_str()
                    };
                    let input: Value =
                        serde_json::from_str(raw_json).map_err(|_| LlmError::InvalidToolJson {
                            call_id: tool.call_id.clone(),
                            name: tool.name.clone(),
                            raw: tool.args_json.clone(),
                        })?;
                    self.saw_content = true;
                    events.push(LlmEvent::ToolUse {
                        call_id: tool.call_id,
                        name: tool.name,
                        input,
                    });
                }
                if !self.saw_content {
                    return Err(LlmError::EmptyResponse);
                }
                events.push(LlmEvent::Done {
                    stop_reason: self.stop_reason,
                });
                Ok(events)
            }
        }
    }

    fn push_anthropic_line(&mut self, line: &str) -> LlmResult<Vec<LlmEvent>> {
        let mut events = Vec::new();
        if line.is_empty() {
            if self.data_lines.is_empty() {
                self.current_event = None;
            } else {
                let data = self.data_lines.join("\n");
                let ev_name = self.current_event.take();
                self.data_lines.clear();
                process_anthropic_frame(
                    ev_name.as_deref(),
                    &data,
                    &mut events,
                    &mut self.pending_tools,
                    &mut self.stop_reason,
                    &mut self.saw_stop,
                    &mut self.saw_content,
                )?;
            }
        } else if let Some(rest) = line.strip_prefix("event:") {
            self.current_event = Some(rest.trim().to_owned());
        } else if let Some(rest) = line.strip_prefix("data:") {
            self.data_lines.push(rest.trim_start().to_owned());
        }
        Ok(events)
    }

    fn push_openai_line(&mut self, line: &str) -> LlmResult<Vec<LlmEvent>> {
        let mut events = Vec::new();
        if self.saw_stop {
            return Ok(events);
        }
        let Some(rest) = line.strip_prefix("data:") else {
            return Ok(events);
        };
        let payload = rest.trim();
        if payload.is_empty() {
            return Ok(events);
        }
        if payload == "[DONE]" {
            self.saw_stop = true;
            return Ok(events);
        }

        let parsed: Value = serde_json::from_str(payload)
            .map_err(|e| LlmError::Protocol(format!("frame SSE OpenAI inválido: {e}")))?;

        if let Some(err) = parsed.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("erro no stream");
            return Err(LlmError::Protocol(msg.to_owned()));
        }

        let Some(choice) = parsed
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
        else {
            return Ok(events);
        };

        if let Some(delta) = choice.get("delta") {
            if let Some(reasoning) = delta.get("reasoning_content").and_then(Value::as_str)
                && !reasoning.is_empty()
            {
                self.saw_content = true;
                events.push(LlmEvent::ThinkingDelta {
                    text: reasoning.to_owned(),
                });
            }
            if let Some(text) = delta.get("content").and_then(Value::as_str)
                && !text.is_empty()
            {
                self.saw_content = true;
                events.push(LlmEvent::TextDelta {
                    text: text.to_owned(),
                });
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for call in tool_calls {
                    let index = call.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                    let entry = self.pending_tools.entry(index).or_default();
                    if let Some(id) = call.get("id").and_then(Value::as_str) {
                        entry.call_id = id.to_owned();
                    }
                    if let Some(func) = call.get("function") {
                        if let Some(name) = func.get("name").and_then(Value::as_str) {
                            entry.name.push_str(name);
                        }
                        if let Some(args) = func.get("arguments").and_then(Value::as_str) {
                            entry.args_json.push_str(args);
                        }
                    }
                }
            }
        }

        if let Some(finish) = choice.get("finish_reason").and_then(Value::as_str) {
            self.stop_reason = match finish {
                "tool_calls" => StopReason::ToolUse,
                "length" => StopReason::MaxTokens,
                _ => StopReason::EndTurn,
            };
        }
        Ok(events)
    }
}

fn decode_all(format: SseFormat, raw: &str) -> LlmResult<Vec<LlmEvent>> {
    let mut decoder = SseDecoder::new(format);
    let mut events = Vec::new();
    for line in raw.lines() {
        events.extend(decoder.push_line(line)?);
    }
    events.extend(decoder.finish()?);
    Ok(events)
}

/// Decodifica um stream SSE no formato da API Messages da Anthropic.
pub fn decode_anthropic_sse(raw: &str) -> LlmResult<Vec<LlmEvent>> {
    decode_all(SseFormat::Anthropic, raw)
}

fn process_anthropic_frame(
    event_name: Option<&str>,
    data: &str,
    events: &mut Vec<LlmEvent>,
    pending_tools: &mut BTreeMap<usize, PendingTool>,
    stop_reason: &mut StopReason,
    saw_stop: &mut bool,
    saw_content: &mut bool,
) -> LlmResult<()> {
    let parsed: Value = serde_json::from_str(data)
        .map_err(|e| LlmError::Protocol(format!("frame SSE Anthropic inválido: {e}")))?;
    let kind = parsed
        .get("type")
        .and_then(Value::as_str)
        .or(event_name)
        .unwrap_or("");

    match kind {
        "content_block_start" => {
            let index = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(block) = parsed.get("content_block")
                && block.get("type").and_then(Value::as_str) == Some("tool_use")
            {
                let call_id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let initial = match block.get("input") {
                    Some(Value::Object(map)) if !map.is_empty() => {
                        Value::Object(map.clone()).to_string()
                    }
                    _ => String::new(),
                };
                pending_tools.insert(
                    index,
                    PendingTool {
                        call_id,
                        name,
                        args_json: initial,
                    },
                );
            }
        }
        "content_block_delta" => {
            let index = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            let Some(delta) = parsed.get("delta") else {
                return Ok(());
            };
            match delta.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    if let Some(text) = delta.get("text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        *saw_content = true;
                        events.push(LlmEvent::TextDelta {
                            text: text.to_owned(),
                        });
                    }
                }
                Some("thinking_delta") => {
                    if let Some(text) = delta.get("thinking").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        *saw_content = true;
                        events.push(LlmEvent::ThinkingDelta {
                            text: text.to_owned(),
                        });
                    }
                }
                Some("input_json_delta") => {
                    if let Some(partial) = delta.get("partial_json").and_then(Value::as_str)
                        && let Some(tool) = pending_tools.get_mut(&index)
                    {
                        tool.args_json.push_str(partial);
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            let index = parsed.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
            if let Some(tool) = pending_tools.remove(&index) {
                let raw_json = if tool.args_json.trim().is_empty() {
                    "{}"
                } else {
                    tool.args_json.as_str()
                };
                let input: Value =
                    serde_json::from_str(raw_json).map_err(|_| LlmError::InvalidToolJson {
                        call_id: tool.call_id.clone(),
                        name: tool.name.clone(),
                        raw: tool.args_json.clone(),
                    })?;
                *saw_content = true;
                events.push(LlmEvent::ToolUse {
                    call_id: tool.call_id,
                    name: tool.name,
                    input,
                });
            }
        }
        "message_delta" => {
            if let Some(reason) = parsed
                .get("delta")
                .and_then(|d| d.get("stop_reason"))
                .and_then(Value::as_str)
            {
                *stop_reason = match reason {
                    "tool_use" => StopReason::ToolUse,
                    "max_tokens" => StopReason::MaxTokens,
                    "stop_sequence" => StopReason::StopSequence,
                    _ => StopReason::EndTurn,
                };
            }
        }
        "message_stop" => {
            *saw_stop = true;
        }
        "error" => {
            let err_type = parsed
                .get("error")
                .and_then(|e| e.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let msg = parsed
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("erro no stream");
            return Err(match err_type {
                "authentication_error" => LlmError::Unauthorized,
                "rate_limit_error" => LlmError::RateLimited {
                    retry_after_secs: None,
                },
                "overloaded_error" => LlmError::ServerError {
                    status: 529,
                    message: msg.to_owned(),
                },
                "invalid_request_error" if msg.to_lowercase().contains("too long") => {
                    LlmError::ContextLengthExceeded
                }
                _ => LlmError::Protocol(format!("{err_type}: {msg}")),
            });
        }
        _ => {}
    }

    Ok(())
}

/// Decodifica um stream SSE no formato OpenAI Chat Completions (`data: {...}`).
pub fn decode_openai_sse(raw: &str) -> LlmResult<Vec<LlmEvent>> {
    decode_all(SseFormat::OpenAiCompatible, raw)
}

/// Provedor `LlmProvider` determinístico que decodifica fixtures SSE reais de
/// Anthropic ou OpenAI-compatible sem acesso à rede.
#[derive(Debug)]
pub struct SseFixtureProvider {
    id: String,
    format: SseFormat,
    capabilities: ModelCapabilities,
    fixtures: Mutex<VecDeque<Result<String, LlmError>>>,
}

impl SseFixtureProvider {
    pub fn new(id: impl Into<String>, format: SseFormat) -> Self {
        Self {
            id: id.into(),
            format,
            capabilities: ModelCapabilities {
                streaming: true,
                tool_calling: true,
                vision: false,
                structured_output: true,
                reasoning_effort: true,
                context_window: Some(200_000),
            },
            fixtures: Mutex::new(VecDeque::new()),
        }
    }

    pub fn push_sse(&self, raw_sse: impl Into<String>) {
        self.fixtures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Ok(raw_sse.into()));
    }

    pub fn push_http_error(&self, status: u16, retry_after_header: Option<&str>, body: &str) {
        self.fixtures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(Err(LlmError::from_http_status(
                status,
                retry_after_header,
                body,
            )));
    }
}

#[async_trait]
impl LlmProvider for SseFixtureProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn capabilities(&self) -> ModelCapabilities {
        self.capabilities.clone()
    }

    async fn stream(&self, _request: LlmRequest) -> LlmResult<LlmEventStream> {
        let next = self
            .fixtures
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .ok_or_else(|| {
                LlmError::Protocol(format!(
                    "SseFixtureProvider '{}' sem fixtures restantes",
                    self.id
                ))
            })?;

        let raw = next?;
        let events = match self.format {
            SseFormat::Anthropic => decode_anthropic_sse(&raw)?,
            SseFormat::OpenAiCompatible => decode_openai_sse(&raw)?,
        };
        let (tx, rx) = llm_event_channel(events.len().max(1));
        for event in events {
            let _ = tx.send(event).await;
        }
        Ok(rx)
    }
}
