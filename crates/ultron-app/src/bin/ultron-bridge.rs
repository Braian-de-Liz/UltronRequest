//! Ponte HTTP de desenvolvimento: a mesma interface do app desktop, rodando
//! no navegador (`bun run dev`), falando com o Core de verdade.
//!
//! Uso:
//! `ultron-bridge [--port 1421] [--data-dir .ultron-dev] [--origin http://localhost:1420]`
//!
//! Segurança: escuta só em 127.0.0.1, exige o token (`ULTRON_BRIDGE_TOKEN`
//! ou um aleatório impresso na saída) em `x-ultron-token` ou `?token=`, e só
//! responde à origem do Vite. Sem isso, qualquer página aberta no navegador
//! poderia mandar o Ultron agir.
//!
//! - `POST /invoke/<comando>` com os argumentos em JSON → `{ ok, value | error }`
//! - `GET /events?token=…` → Server-Sent Events com os eventos do Core

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use ultron_app::{AppConfig, UltronApp, commands};

const MAX_BODY: usize = 32 * 1024 * 1024;

struct Settings {
    port: u16,
    data_dir: PathBuf,
    origin: String,
    token: String,
}

fn parse_args() -> Result<Settings, String> {
    let mut port = 1421u16;
    let mut data_dir = PathBuf::from(".ultron-dev");
    let mut origin = String::from("http://localhost:1420");
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |flag: &str| args.next().ok_or_else(|| format!("{flag} exige um valor"));
        match arg.as_str() {
            "--port" => port = value("--port")?.parse().map_err(|_| "porta inválida")?,
            "--data-dir" => data_dir = PathBuf::from(value("--data-dir")?),
            "--origin" => origin = value("--origin")?,
            "-h" | "--help" => {
                return Err(String::from(
                    "uso: ultron-bridge [--port 1421] [--data-dir .ultron-dev] [--origin http://localhost:1420]",
                ));
            }
            other => return Err(format!("argumento desconhecido: {other}")),
        }
    }
    let token = std::env::var("ULTRON_BRIDGE_TOKEN")
        .ok()
        .filter(|t| t.len() >= 16)
        .unwrap_or_else(|| format!("{}", uuid::Uuid::new_v4().simple()));
    Ok(Settings {
        port,
        data_dir,
        origin,
        token,
    })
}

#[tokio::main]
async fn main() {
    let settings = match parse_args() {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("ultron-bridge: {msg}");
            std::process::exit(2);
        }
    };
    if let Err(msg) = run(settings).await {
        eprintln!("ultron-bridge: {msg}");
        std::process::exit(1);
    }
}

async fn run(settings: Settings) -> Result<(), String> {
    let config = AppConfig::load(&settings.data_dir).map_err(|e| e.to_string())?;
    let app = UltronApp::start(config, &settings.data_dir)
        .await
        .map_err(|e| e.to_string())?;
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], settings.port)))
        .await
        .map_err(|e| format!("não foi possível abrir a porta {}: {e}", settings.port))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    println!("ultron-bridge ouvindo em http://{addr}");
    println!("token: {}", settings.token);
    for p in app.status().providers {
        println!(
            "  {:<14} {}  {}",
            p.id,
            if p.available { "ok " } else { "—  " },
            p.detail
        );
    }
    let shared = Arc::new((app, settings));
    loop {
        let (stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        let shared = shared.clone();
        tokio::spawn(async move {
            let (app, settings) = &*shared;
            if let Err(err) = handle(stream, app, settings).await {
                eprintln!("ultron-bridge: conexão: {err}");
            }
        });
    }
}

struct Request {
    method: String,
    path: String,
    query: String,
    origin: Option<String>,
    token: Option<String>,
    body: Vec<u8>,
}

async fn read_request(stream: &mut BufReader<TcpStream>) -> std::io::Result<Option<Request>> {
    let mut line = String::new();
    if stream.read_line(&mut line).await? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let (path, query) = target
        .split_once('?')
        .map(|(p, q)| (p.to_owned(), q.to_owned()))
        .unwrap_or((target.clone(), String::new()));
    let mut length = 0usize;
    let mut origin = None;
    let mut token = None;
    loop {
        let mut header = String::new();
        if stream.read_line(&mut header).await? == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim().to_owned();
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.parse().unwrap_or(0),
                "origin" => origin = Some(value),
                "x-ultron-token" => token = Some(value),
                _ => {}
            }
        }
    }
    if length > MAX_BODY {
        return Err(std::io::Error::other("corpo grande demais"));
    }
    let mut body = vec![0u8; length];
    stream.read_exact(&mut body).await?;
    if token.is_none() {
        token = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("token="))
            .map(str::to_owned);
    }
    Ok(Some(Request {
        method,
        path,
        query,
        origin,
        token,
        body,
    }))
}

fn cors(settings: &Settings) -> String {
    format!(
        "access-control-allow-origin: {}\r\naccess-control-allow-headers: content-type, x-ultron-token\r\naccess-control-allow-methods: GET, POST, OPTIONS\r\nvary: origin\r\n",
        settings.origin
    )
}

async fn respond(
    stream: &mut BufReader<TcpStream>,
    settings: &Settings,
    status: &str,
    body: &Value,
) -> std::io::Result<()> {
    let body = body.to_string();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{}connection: close\r\n\r\n",
        body.len(),
        cors(settings)
    );
    let s = stream.get_mut();
    s.write_all(head.as_bytes()).await?;
    s.write_all(body.as_bytes()).await?;
    s.flush().await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn handle(stream: TcpStream, app: &UltronApp, settings: &Settings) -> std::io::Result<()> {
    let mut stream = BufReader::new(stream);
    let Some(req) = read_request(&mut stream).await? else {
        return Ok(());
    };
    let _ = &req.query;
    if req.origin.as_deref().is_some_and(|o| o != settings.origin) {
        return respond(
            &mut stream,
            settings,
            "403 Forbidden",
            &json!({ "ok": false, "error": "origem não permitida" }),
        )
        .await;
    }
    if req.method == "OPTIONS" {
        let head = format!(
            "HTTP/1.1 204 No Content\r\n{}content-length: 0\r\nconnection: close\r\n\r\n",
            cors(settings)
        );
        return stream.get_mut().write_all(head.as_bytes()).await;
    }
    let authorized = req
        .token
        .as_deref()
        .is_some_and(|t| constant_time_eq(t.as_bytes(), settings.token.as_bytes()));
    if !authorized {
        return respond(
            &mut stream,
            settings,
            "401 Unauthorized",
            &json!({ "ok": false, "error": "token inválido" }),
        )
        .await;
    }

    if req.method == "GET" && req.path == "/events" {
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\n{}connection: keep-alive\r\n\r\n: ok\n\n",
            cors(settings)
        );
        let mut events = app.subscribe();
        let s = stream.get_mut();
        s.write_all(head.as_bytes()).await?;
        s.flush().await?;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(15), events.recv()).await;
            let chunk = match next {
                Err(_) => String::from(": ping\n\n"),
                Ok(Ok(event)) => format!(
                    "data: {}\n\n",
                    serde_json::to_string(&UltronApp::to_ui_event(&event)).unwrap_or_default()
                ),
                // Atrasado demais: avisa a interface para recarregar.
                Ok(Err(ultron_events::RecvError::Lagged(_))) => {
                    String::from("data: {\"kind\":\"ui.resync\"}\n\n")
                }
                Ok(Err(_)) => return Ok(()),
            };
            s.write_all(chunk.as_bytes()).await?;
            s.flush().await?;
        }
    }

    if req.method == "POST"
        && let Some(command) = req.path.strip_prefix("/invoke/")
    {
        let args: Value = if req.body.is_empty() {
            json!({})
        } else {
            match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(err) => {
                    return respond(
                        &mut stream,
                        settings,
                        "400 Bad Request",
                        &json!({ "ok": false, "error": err.to_string() }),
                    )
                    .await;
                }
            }
        };
        let (status, body) = match commands::invoke(app, command, args).await {
            Ok(value) => ("200 OK", json!({ "ok": true, "value": value })),
            Err(error) => ("200 OK", json!({ "ok": false, "error": error })),
        };
        return respond(&mut stream, settings, status, &body).await;
    }
    respond(
        &mut stream,
        settings,
        "404 Not Found",
        &json!({ "ok": false, "error": "rota desconhecida" }),
    )
    .await
}
