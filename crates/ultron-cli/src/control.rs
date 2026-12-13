//! Controle da instância sem janela: `ultron listen` abre uma porta em
//! loopback, com token, e grava porta, token e pid em `listen.json` na pasta
//! de dados. `ultron status`, `say`, `halt` e `stop` leem esse arquivo e
//! falam com ela. O arquivo também impede duas escutas na mesma pasta.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

pub const LOCK_FILE: &str = "listen.json";
const MAX_BODY: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

/// Um pedido vindo de outro terminal.
#[derive(Debug)]
pub enum Control {
    Status,
    Say(String),
    Halt,
    Stop,
}

pub type ControlRequest = (Control, oneshot::Sender<Value>);

pub fn read_lock(data_dir: &Path) -> Option<LockInfo> {
    let text = std::fs::read_to_string(data_dir.join(LOCK_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Apaga `listen.json` ao encerrar a escuta.
pub struct LockGuard(PathBuf);

impl Drop for LockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Abre a porta de controle e grava `listen.json`.
pub async fn serve(data_dir: &Path, tx: mpsc::Sender<ControlRequest>) -> Result<LockGuard, String> {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .map_err(|e| format!("porta de controle: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let info = LockInfo {
        port,
        token: format!("{}", uuid::Uuid::new_v4().simple()),
        pid: std::process::id(),
    };
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let path = data_dir.join(LOCK_FILE);
    let text = serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    let token = info.token;
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let tx = tx.clone();
            let token = token.clone();
            tokio::spawn(async move {
                let _ = handle(stream, &token, tx).await;
            });
        }
    });
    Ok(LockGuard(path))
}

async fn handle(
    stream: TcpStream,
    token: &str,
    tx: mpsc::Sender<ControlRequest>,
) -> std::io::Result<()> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let mut length = 0usize;
    let mut given = None;
    loop {
        let mut header = String::new();
        if stream.read_line(&mut header).await? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim().to_owned();
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.parse().unwrap_or(0),
                "x-ultron-token" => given = Some(value),
                _ => {}
            }
        }
    }
    if length > MAX_BODY {
        return Err(std::io::Error::other("corpo grande demais"));
    }
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).await?;
    let authorized = given
        .as_deref()
        .is_some_and(|t| constant_time_eq(t.as_bytes(), token.as_bytes()));
    let reply = if !authorized {
        json!({ "ok": false, "error": "token inválido" })
    } else if method != "POST" {
        json!({ "ok": false, "error": "use POST" })
    } else {
        let args: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let control = match path.as_str() {
            "/status" => Some(Control::Status),
            "/halt" => Some(Control::Halt),
            "/stop" => Some(Control::Stop),
            "/say" => args
                .get("text")
                .and_then(Value::as_str)
                .map(|t| Control::Say(t.to_owned())),
            _ => None,
        };
        match control {
            None => json!({ "ok": false, "error": "pedido desconhecido" }),
            Some(control) => {
                let (reply_tx, reply_rx) = oneshot::channel();
                if tx.send((control, reply_tx)).await.is_err() {
                    json!({ "ok": false, "error": "a escuta está encerrando" })
                } else {
                    reply_rx
                        .await
                        .unwrap_or_else(|_| json!({ "ok": false, "error": "sem resposta" }))
                }
            }
        }
    };
    let body = reply.to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let s = stream.get_mut();
    s.write_all(head.as_bytes()).await?;
    s.write_all(body.as_bytes()).await?;
    s.flush().await
}

/// Manda um pedido à escuta registrada em `info`.
pub async fn call(info: &LockInfo, command: &str, args: Value) -> Result<Value, String> {
    let request = async {
        let mut stream = TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], info.port)))
            .await
            .map_err(|e| e.to_string())?;
        let body = args.to_string();
        let head = format!(
            "POST /{command} HTTP/1.1\r\nhost: 127.0.0.1\r\nx-ultron-token: {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            info.token,
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stream
            .write_all(body.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .await
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&response);
        let (_, body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| String::from("resposta inválida"))?;
        serde_json::from_str::<Value>(body).map_err(|e| e.to_string())
    };
    tokio::time::timeout(Duration::from_secs(10), request)
        .await
        .map_err(|_| String::from("a escuta não respondeu"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn status_round_trip_and_token_is_required() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut rx) = mpsc::channel::<ControlRequest>(4);
        let guard = serve(dir.path(), tx).await.unwrap();
        tokio::spawn(async move {
            while let Some((control, reply)) = rx.recv().await {
                let _ = reply.send(json!({ "ok": true, "got": format!("{control:?}") }));
            }
        });
        let info = read_lock(dir.path()).unwrap();
        assert_eq!(info.pid, std::process::id());

        let status = call(&info, "status", json!({})).await.unwrap();
        assert_eq!(status["got"], "Status");
        let say = call(&info, "say", json!({ "text": "oi" })).await.unwrap();
        assert_eq!(say["got"], "Say(\"oi\")");

        let wrong = LockInfo {
            token: String::from("errado"),
            ..info.clone()
        };
        let denied = call(&wrong, "status", json!({})).await.unwrap();
        assert_eq!(denied["ok"], false);

        drop(guard);
        assert!(
            read_lock(dir.path()).is_none(),
            "listen.json some ao encerrar"
        );
    }
}
