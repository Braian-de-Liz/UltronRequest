//! `LlmProvider` sobre HTTP real: API Messages da Anthropic e APIs
//! compatíveis com OpenAI Chat Completions (OpenAI, Ollama, LM Studio, vLLM).
//!
//! O stream é lido linha a linha e decodificado pelo mesmo `SseDecoder` usado
//! nas fixtures, então o comportamento observável é idêntico ao dos testes.
//! A chave de API nunca aparece em `Debug` nem em mensagens de erro.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Map, Value, json};

use crate::{
    LlmError, LlmEvent, LlmEventStream, LlmMessage, LlmProvider, LlmRequest, LlmResult, LlmRole,
    ModelCapabilities, SseDecoder, SseFormat, llm_event_channel,
};

/// Dialeto da API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpApi {
    Anthropic,
    OpenAiCompatible,
}

/// Configuração de um provedor HTTP.
#[derive(Clone)]
pub struct HttpLlmConfig {
    /// Identificador estável (ex.: `anthropic`, `ollama`).
    pub id: String,
    pub api: HttpApi,
    /// Raiz da API: `https://api.anthropic.com` ou `http://localhost:11434/v1`.
    pub base_url: String,
    pub api_key: Option<String>,
    /// `max_tokens` usado quando a requisição não define (obrigatório na Anthropic).
    pub default_max_tokens: u32,
    pub connect_timeout: Duration,
    /// Silêncio máximo entre dois pedaços do stream.
    pub idle_timeout: Duration,
    pub capabilities: ModelCapabilities,
}

impl std::fmt::Debug for HttpLlmConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpLlmConfig")
            .field("id", &self.id)
            .field("api", &self.api)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish_non_exhaustive()
    }
}

impl HttpLlmConfig {
    pub fn anthropic(api_key: impl Into<String>) -> Self {
        Self {
            id: String::from("anthropic"),
            api: HttpApi::Anthropic,
            base_url: String::from("https://api.anthropic.com"),
            api_key: Some(api_key.into()),
            ..Self::defaults()
        }
    }

    pub fn openai_compatible(id: impl Into<String>, base_url: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            api: HttpApi::OpenAiCompatible,
            base_url: base_url.into(),
            api_key: None,
            ..Self::defaults()
        }
    }

    fn defaults() -> Self {
        Self {
            id: String::new(),
            api: HttpApi::Anthropic,
            base_url: String::new(),
            api_key: None,
            default_max_tokens: 4096,
            connect_timeout: Duration::from_secs(15),
            idle_timeout: Duration::from_secs(120),
            capabilities: ModelCapabilities::default(),
        }
    }

    fn endpoint(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        match self.api {
            HttpApi::Anthropic => format!("{base}/v1/messages"),
            HttpApi::OpenAiCompatible => format!("{base}/chat/completions"),
        }
    }
}

/// Provedor HTTP com streaming.
#[derive(Debug, Clone)]
pub struct HttpLlmProvider {
    config: HttpLlmConfig,
    client: reqwest::Client,
}

impl HttpLlmProvider {
    pub fn new(config: HttpLlmConfig) -> LlmResult<Self> {
        let mut builder = reqwest::Client::builder().connect_timeout(config.connect_timeout);
        // Servidores locais (Ollama, testes) nunca passam por proxy.
        if is_loopback_url(&config.base_url) {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| LlmError::Protocol(format!("cliente HTTP: {e}")))?;
        Ok(Self { config, client })
    }

    pub fn config(&self) -> &HttpLlmConfig {
        &self.config
    }

    fn body(&self, request: &LlmRequest) -> Value {
        match self.config.api {
            HttpApi::Anthropic => anthropic_body(request, self.config.default_max_tokens),
            HttpApi::OpenAiCompatible => openai_body(request),
        }
    }
}

#[async_trait]
impl LlmProvider for HttpLlmProvider {
    fn id(&self) -> &str {
        &self.config.id
    }

    fn capabilities(&self) -> ModelCapabilities {
        self.config.capabilities.clone()
    }

    async fn stream(&self, request: LlmRequest) -> LlmResult<LlmEventStream> {
        let mut http = self
            .client
            .post(self.config.endpoint())
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        match (self.config.api, &self.config.api_key) {
            (HttpApi::Anthropic, Some(key)) => {
                http = http
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01");
            }
            (HttpApi::Anthropic, None) => return Err(LlmError::Unauthorized),
            (HttpApi::OpenAiCompatible, Some(key)) => {
                http = http.bearer_auth(key);
            }
            (HttpApi::OpenAiCompatible, None) => {}
        }

        let response = http
            .json(&self.body(&request))
            .send()
            .await
            .map_err(|e| transport_error(&e))?;

        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let body = response.text().await.unwrap_or_default();
            return Err(LlmError::from_http_status(
                status,
                retry_after.as_deref(),
                &body,
            ));
        }

        let format = match self.config.api {
            HttpApi::Anthropic => SseFormat::Anthropic,
            HttpApi::OpenAiCompatible => SseFormat::OpenAiCompatible,
        };
        let idle = self.config.idle_timeout;
        let (tx, rx) = llm_event_channel(256);
        tokio::spawn(async move {
            let mut bytes = response.bytes_stream();
            let mut decoder = SseDecoder::new(format);
            let mut buffer: Vec<u8> = Vec::new();
            let outcome: LlmResult<()> = async {
                loop {
                    let chunk = match tokio::time::timeout(idle, bytes.next()).await {
                        Err(_) => {
                            return Err(LlmError::Protocol(String::from(
                                "o provedor ficou em silêncio além do limite",
                            )));
                        }
                        Ok(None) => break,
                        Ok(Some(Err(e))) => return Err(transport_error(&e)),
                        Ok(Some(Ok(chunk))) => chunk,
                    };
                    buffer.extend_from_slice(&chunk);
                    while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buffer.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&line[..line.len() - 1]).into_owned();
                        for event in decoder.push_line(&line)? {
                            if tx.send(event).await.is_err() {
                                return Ok(());
                            }
                        }
                    }
                }
                if !buffer.is_empty() {
                    let line = String::from_utf8_lossy(&buffer).into_owned();
                    for event in decoder.push_line(&line)? {
                        let _ = tx.send(event).await;
                    }
                }
                for event in decoder.finish()? {
                    let _ = tx.send(event).await;
                }
                Ok(())
            }
            .await;
            if let Err(error) = outcome {
                let _ = tx.send(LlmEvent::Error { error }).await;
            }
        });
        Ok(rx)
    }
}

fn transport_error(error: &reqwest::Error) -> LlmError {
    // Sem URL nem cabeçalhos: só o tipo de falha.
    let kind = if error.is_timeout() {
        "tempo esgotado"
    } else if error.is_connect() {
        "não foi possível conectar"
    } else {
        "falha de transporte"
    };
    LlmError::ServerError {
        status: 0,
        message: format!("{kind} ao falar com o provedor"),
    }
}

fn is_loopback_url(url: &str) -> bool {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = rest.split(['/', ':']).next().unwrap_or("");
    let host = if rest.starts_with('[') {
        rest.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host
    };
    matches!(host, "localhost" | "127.0.0.1" | "::1") || host.starts_with("127.")
}

/// Corpo da API Messages da Anthropic. Mensagens seguidas do mesmo papel são
/// unidas (resultados de ferramenta viram blocos `tool_result` do usuário).
pub fn anthropic_body(request: &LlmRequest, default_max_tokens: u32) -> Value {
    let system: Vec<&str> = request
        .messages
        .iter()
        .filter(|m| m.role == LlmRole::System)
        .map(|m| m.content.as_str())
        .collect();

    let mut messages: Vec<(String, Vec<Value>)> = Vec::new();
    for message in &request.messages {
        let (role, blocks) = match message.role {
            LlmRole::System => continue,
            LlmRole::User => ("user", text_block(&message.content)),
            LlmRole::Assistant => {
                let mut blocks = text_block(&message.content);
                for call in &message.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.call_id,
                        "name": call.name,
                        "input": call.input,
                    }));
                }
                ("assistant", blocks)
            }
            LlmRole::Tool => {
                // Com imagens, o conteúdo vira uma lista de blocos: o texto e
                // cada imagem em base64 (a API aceita imagem em `tool_result`).
                let content = if message.images.is_empty() {
                    json!(message.content)
                } else {
                    let mut parts = text_block(&message.content);
                    parts.extend(message.images.iter().map(|image| {
                        json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": image.media_type,
                                "data": image.data,
                            },
                        })
                    }));
                    Value::Array(parts)
                };
                (
                    "user",
                    vec![json!({
                        "type": "tool_result",
                        "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                        "content": content,
                        "is_error": message.is_error,
                    })],
                )
            }
        };
        if blocks.is_empty() {
            continue;
        }
        match messages.last_mut() {
            Some((last_role, last_blocks)) if last_role == role => last_blocks.extend(blocks),
            _ => messages.push((role.to_owned(), blocks)),
        }
    }

    let mut body = Map::new();
    body.insert("model".into(), json!(request.model));
    body.insert(
        "max_tokens".into(),
        json!(request.max_tokens.unwrap_or(default_max_tokens)),
    );
    body.insert("stream".into(), json!(true));
    if !system.is_empty() {
        body.insert("system".into(), json!(system.join("\n\n")));
    }
    body.insert(
        "messages".into(),
        Value::Array(
            messages
                .into_iter()
                .map(|(role, content)| json!({ "role": role, "content": content }))
                .collect(),
        ),
    );
    if !request.tools.is_empty() {
        body.insert(
            "tools".into(),
            Value::Array(
                request
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "input_schema": t.input_schema,
                        })
                    })
                    .collect(),
            ),
        );
    }
    Value::Object(body)
}

fn text_block(text: &str) -> Vec<Value> {
    if text.trim().is_empty() {
        Vec::new()
    } else {
        vec![json!({ "type": "text", "text": text })]
    }
}

/// Corpo da API Chat Completions (OpenAI e compatíveis).
pub fn openai_body(request: &LlmRequest) -> Value {
    // Mensagens `tool` só aceitam texto: as imagens das ferramentas vão numa
    // mensagem de usuário logo depois do bloco de resultados (no meio dele
    // quebraria a sequência que a API exige após `tool_calls`).
    let mut messages: Vec<Value> = Vec::with_capacity(request.messages.len());
    let mut pending: Vec<Value> = Vec::new();
    for message in &request.messages {
        if message.role != LlmRole::Tool && !pending.is_empty() {
            messages.push(openai_images_message(std::mem::take(&mut pending)));
        }
        messages.push(openai_message(message));
        if message.role == LlmRole::Tool {
            pending.extend(message.images.iter().map(|image| {
                json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:{};base64,{}", image.media_type, image.data) },
                })
            }));
        }
    }
    if !pending.is_empty() {
        messages.push(openai_images_message(pending));
    }
    let mut body = Map::new();
    body.insert("model".into(), json!(request.model));
    body.insert("stream".into(), json!(true));
    body.insert("messages".into(), Value::Array(messages));
    if let Some(max) = request.max_tokens {
        body.insert("max_tokens".into(), json!(max));
    }
    if !request.tools.is_empty() {
        body.insert(
            "tools".into(),
            Value::Array(
                request
                    .tools
                    .iter()
                    .map(|t| {
                        json!({
                            "type": "function",
                            "function": {
                                "name": t.name,
                                "description": t.description,
                                "parameters": t.input_schema,
                            },
                        })
                    })
                    .collect(),
            ),
        );
    }
    Value::Object(body)
}

fn openai_images_message(images: Vec<Value>) -> Value {
    let mut content = vec![json!({
        "type": "text",
        "text": "Imagens devolvidas pelas ferramentas acima:",
    })];
    content.extend(images);
    json!({ "role": "user", "content": content })
}

fn openai_message(message: &LlmMessage) -> Value {
    match message.role {
        LlmRole::System => json!({ "role": "system", "content": message.content }),
        LlmRole::User => json!({ "role": "user", "content": message.content }),
        LlmRole::Assistant => {
            let mut out = json!({
                "role": "assistant",
                "content": if message.content.is_empty() { Value::Null } else { json!(message.content) },
            });
            if !message.tool_calls.is_empty() {
                out["tool_calls"] = Value::Array(
                    message
                        .tool_calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.call_id,
                                "type": "function",
                                "function": { "name": c.name, "arguments": c.input.to_string() },
                            })
                        })
                        .collect(),
                );
            }
            out
        }
        LlmRole::Tool => json!({
            "role": "tool",
            "tool_call_id": message.tool_call_id.clone().unwrap_or_default(),
            "content": message.content,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_round() -> LlmRequest {
        let image = crate::LlmImage {
            media_type: "image/png".to_owned(),
            data: "QUJD".to_owned(),
        };
        LlmRequest {
            model: "m".to_owned(),
            messages: vec![
                LlmMessage::user("o que há na tela?"),
                LlmMessage::assistant(
                    "",
                    vec![
                        crate::ToolUseCall {
                            call_id: "a".to_owned(),
                            name: "screenshot".to_owned(),
                            input: json!({}),
                        },
                        crate::ToolUseCall {
                            call_id: "b".to_owned(),
                            name: "list_windows".to_owned(),
                            input: json!({}),
                        },
                    ],
                ),
                LlmMessage::tool_result("a", "tela 10x10", false).with_images(vec![image]),
                LlmMessage::tool_result("b", "0x1 Bloco de Notas", false),
                LlmMessage::assistant("Vejo o Bloco de Notas.", Vec::new()),
            ],
            max_tokens: None,
            tools: Vec::new(),
        }
    }

    #[test]
    fn anthropic_puts_images_inside_the_tool_result() {
        let body = anthropic_body(&image_round(), 1024);
        let results = &body["messages"][2]["content"];
        let content = &results[0]["content"];
        assert_eq!(content[0], json!({ "type": "text", "text": "tela 10x10" }));
        assert_eq!(content[1]["type"], "image");
        assert_eq!(content[1]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["source"]["data"], "QUJD");
        // Resultado sem imagem continua texto simples.
        assert_eq!(results[1]["content"], "0x1 Bloco de Notas");
    }

    #[test]
    fn openai_sends_images_after_the_block_of_tool_results() {
        let body = openai_body(&image_round());
        let roles: Vec<&str> = body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["role"].as_str().unwrap())
            .collect();
        assert_eq!(
            roles,
            ["user", "assistant", "tool", "tool", "user", "assistant"]
        );
        let images = &body["messages"][4]["content"];
        assert_eq!(images[1]["type"], "image_url");
        assert_eq!(images[1]["image_url"]["url"], "data:image/png;base64,QUJD");
    }

    #[test]
    fn loopback_detection() {
        assert!(is_loopback_url("http://localhost:11434/v1"));
        assert!(is_loopback_url("http://127.0.0.1:9/x"));
        assert!(is_loopback_url("http://[::1]:8080"));
        assert!(!is_loopback_url("https://api.anthropic.com"));
        assert!(!is_loopback_url("https://localhost.evil.com"));
    }

    #[test]
    fn debug_never_shows_the_key() {
        let config = HttpLlmConfig::anthropic("sk-secreta");
        assert!(!format!("{config:?}").contains("sk-secreta"));
    }
}
