//! Redação de segredos (TDD.md, invariante 8).
//!
//! O Policy Engine nunca copia a entrada da ferramenta para auditoria; este
//! módulo existe para o que for exposto em `Debug`, logs e mensagens.

use serde_json::{Map, Value};

const SENSITIVE_KEYS: [&str; 10] = [
    "token",
    "access_token",
    "refresh_token",
    "secret",
    "client_secret",
    "password",
    "api_key",
    "apikey",
    "authorization",
    "credential",
];

fn is_sensitive_key(key: &str) -> bool {
    let normalized = key.to_ascii_lowercase().replace('-', "_");
    SENSITIVE_KEYS.contains(&normalized.as_str())
}

/// Substitui valores de chaves sensíveis e remove padrões de credencial do
/// texto. É uma proteção de melhor esforço: a garantia forte é não registrar a
/// entrada bruta.
pub fn redact_text(text: &str) -> String {
    let text = redact_bearer(text);
    redact_sk(&text)
}

pub fn redact_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut redacted = Map::new();
            for (key, value) in map {
                if is_sensitive_key(key) {
                    redacted.insert(key.clone(), Value::String("[redacted]".to_owned()));
                } else {
                    redacted.insert(key.clone(), redact_json(value));
                }
            }
            Value::Object(redacted)
        }
        Value::Array(items) => Value::Array(items.iter().map(redact_json).collect()),
        Value::String(text) => Value::String(redact_text(text)),
        other => other.clone(),
    }
}

fn redact_bearer(text: &str) -> String {
    const MARKER: &str = "Bearer ";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find(MARKER) {
        let after_marker = position + MARKER.len();
        out.push_str(&rest[..after_marker]);
        let tail = &rest[after_marker..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';'))
            .unwrap_or(tail.len());
        out.push_str("[redacted]");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn redact_sk(text: &str) -> String {
    const MARKER: &str = "sk-";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(position) = rest.find(MARKER) {
        out.push_str(&rest[..position]);
        let tail = &rest[position..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '}'))
            .unwrap_or(tail.len());
        if end >= 6 {
            out.push_str("sk-[redacted]");
        } else {
            out.push_str(&tail[..end]);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}
