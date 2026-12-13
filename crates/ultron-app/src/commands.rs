//! Um único despachante de comandos para todas as cascas (Tauri e a ponte
//! HTTP de desenvolvimento): o mesmo nome, os mesmos argumentos e a mesma
//! resposta, venha o pedido de onde vier.

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{UltronApp, parse_profile};

/// Comandos aceitos (para documentação e testes).
pub const COMMANDS: &[&str] = &[
    "status",
    "list_sessions",
    "create_session",
    "list_messages",
    "send_message",
    "cancel_turn",
    "emergency_stop",
    "pending_approvals",
    "resolve_approval",
    "set_profile",
    "add_folder",
    "remove_folder",
    "add_mcp_server",
    "remove_mcp_server",
    "agenda",
    "grants",
    "revoke_grants",
    "timeline",
    "procedures",
    "start_recording",
    "stop_recording",
    "discard_recording",
    "delete_procedure",
    "add_agenda_item",
    "cancel_agenda_item",
    "audit_log",
    "knowledge_graph",
    "transcribe",
    "install_voice",
    "set_tts_engine",
    "speak",
    "stop_speaking",
];

fn arg<T: DeserializeOwned>(args: &Value, name: &str) -> Result<T, String> {
    let value = args
        .get(name)
        .cloned()
        .ok_or_else(|| format!("argumento obrigatório: {name}"))?;
    serde_json::from_value(value).map_err(|e| format!("argumento {name} inválido: {e}"))
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Executa um comando. Erros voltam como texto para a interface mostrar.
pub async fn invoke(app: &UltronApp, command: &str, args: Value) -> Result<Value, String> {
    let e = |err: crate::AppError| err.to_string();
    match command {
        "status" => to_value(app.status()),
        "list_sessions" => to_value(app.sessions().await.map_err(e)?),
        "create_session" => {
            let title: String = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            to_value(app.create_session(&title).await.map_err(e)?)
        }
        "list_messages" => {
            let id: Uuid = arg(&args, "sessionId")?;
            to_value(app.messages(id).await.map_err(e)?)
        }
        "send_message" => {
            let id: Uuid = arg(&args, "sessionId")?;
            let provider: String = arg(&args, "providerId")?;
            let text: String = arg(&args, "text")?;
            to_value(app.send(id, &provider, &text).await.map_err(e)?)
        }
        "cancel_turn" => {
            let id: Uuid = arg(&args, "sessionId")?;
            let provider: String = arg(&args, "providerId")?;
            app.cancel(id, &provider).await.map_err(e)?;
            Ok(Value::Null)
        }
        "emergency_stop" => to_value(app.emergency_stop().await),
        "pending_approvals" => to_value(app.pending_approvals()),
        "resolve_approval" => {
            let id: Uuid = arg(&args, "approvalId")?;
            let approved: bool = arg(&args, "approved")?;
            Ok(json!(
                match args.get("grantMinutes").and_then(Value::as_i64) {
                    Some(minutes) => app.resolve_approval_for(id, approved, minutes),
                    None => app.resolve_approval(id, approved),
                }
            ))
        }
        "grants" => to_value(app.grants()),
        "procedures" => to_value(app.procedures()),
        "install_voice" => {
            let model = args.get("model").and_then(Value::as_str);
            app.install_voice(model).map_err(e)?;
            to_value(app.status())
        }
        "set_tts_engine" => {
            let engine: String = arg(&args, "engine")?;
            app.set_tts_engine(&engine).map_err(e)?;
            to_value(app.status())
        }
        "start_recording" => to_value(app.start_recording().map_err(e)?),
        "stop_recording" => {
            let name: String = arg(&args, "name")?;
            to_value(app.stop_recording(&name).map_err(e)?)
        }
        "discard_recording" => to_value(app.discard_recording()),
        "delete_procedure" => {
            let slug: String = arg(&args, "slug")?;
            to_value(app.delete_procedure(&slug).map_err(e)?)
        }
        "timeline" => {
            let days_ago = args
                .get("daysAgo")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(365);
            to_value(app.timeline(days_ago as u32).await.map_err(e)?)
        }
        "revoke_grants" => {
            app.revoke_grants();
            to_value(app.grants())
        }
        "set_profile" => {
            let text: String = arg(&args, "profile")?;
            let profile =
                parse_profile(&text).ok_or_else(|| format!("perfil desconhecido: {text}"))?;
            app.set_profile(profile).map_err(e)?;
            to_value(app.status())
        }
        "add_folder" => {
            let path: String = arg(&args, "path")?;
            app.add_folder(&path).map_err(e)?;
            to_value(app.status())
        }
        "remove_folder" => {
            let path: String = arg(&args, "path")?;
            app.remove_folder(&path).map_err(e)?;
            to_value(app.status())
        }
        "add_mcp_server" => {
            let name: String = arg(&args, "name")?;
            let text = |key: &str| {
                args.get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            };
            let mut server = crate::config::McpServerSettings {
                name,
                url: text("url"),
                ..Default::default()
            };
            // Linha de comando: primeiro o programa, depois os argumentos.
            if let Some(line) = text("command") {
                let mut parts = line.split_whitespace().map(str::to_owned);
                server.command = parts.next();
                server.args = parts.collect();
            }
            if let Some(token) = text("token") {
                server
                    .headers
                    .insert(String::from("Authorization"), format!("Bearer {token}"));
            }
            app.add_mcp_server(server).map_err(e)?;
            to_value(app.status())
        }
        "remove_mcp_server" => {
            let name: String = arg(&args, "name")?;
            app.remove_mcp_server(&name).map_err(e)?;
            to_value(app.status())
        }
        "agenda" => to_value(app.agenda()),
        "add_agenda_item" => {
            let kind: String = arg(&args, "kind")?;
            let text: String = arg(&args, "text")?;
            let repeat = args.get("repeat").and_then(Value::as_str);
            to_value(
                app.add_agenda_item(&kind, &text, &args, repeat)
                    .map_err(e)?,
            )
        }
        "cancel_agenda_item" => {
            let id: String = arg(&args, "id")?;
            app.cancel_agenda_item(&id).map_err(e)?;
            to_value(app.agenda())
        }
        "audit_log" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
            to_value(app.audit(limit.min(1000)).await.map_err(e)?)
        }
        "knowledge_graph" => to_value(app.knowledge_graph().await.map_err(e)?),
        "transcribe" => {
            let b64: String = arg(&args, "wavBase64")?;
            let wav =
                decode_base64(&b64).ok_or_else(|| String::from("áudio em base64 inválido"))?;
            Ok(json!({ "text": app.transcribe(wav).await.map_err(e)? }))
        }
        "speak" => {
            let text: String = arg(&args, "text")?;
            to_value(app.speak(&text).await.map_err(e)?)
        }
        "stop_speaking" => {
            app.stop_speaking();
            Ok(Value::Null)
        }
        other => Err(format!("comando desconhecido: {other}")),
    }
}

/// Base64 padrão (com ou sem `=`), sem dependências.
pub fn decode_base64(text: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        })
    }
    let clean: Vec<u8> = text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut acc = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            acc |= val(*c)? << (18 - 6 * i);
        }
        let bytes = acc.to_be_bytes();
        match chunk.len() {
            4 => out.extend_from_slice(&bytes[1..4]),
            3 => out.extend_from_slice(&bytes[1..3]),
            2 => out.push(bytes[1]),
            _ => return None,
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes_with_and_without_padding() {
        assert_eq!(decode_base64("UklGRg==").unwrap(), b"RIFF");
        assert_eq!(decode_base64("UklGRg").unwrap(), b"RIFF");
        assert_eq!(decode_base64("b2k=").unwrap(), b"oi");
        assert_eq!(decode_base64("").unwrap(), b"");
        assert!(decode_base64("!!").is_none());
    }
}
