//! MCPs externos ligados ao Ultron: conexão por stdio e HTTP, nomes seguros,
//! política restritiva e o status nas Configurações.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ultron_app::config::{AntigravitySettings, AppConfig, ClaudeSettings, McpServerSettings};
use ultron_app::external_mcp::ExternalMcps;
use ultron_app::tools::AppTools;
use ultron_app::{UltronApp, commands};
use ultron_core::{ToolExecution, ToolRuntime};
use ultron_security::RiskLevel;
use ultron_testkit::fake_mcp_path;
use uuid::Uuid;

fn stdio_server(name: &str) -> McpServerSettings {
    McpServerSettings {
        name: name.to_owned(),
        command: Some(fake_mcp_path().to_string_lossy().into_owned()),
        allow: vec![String::from("search")],
        ..Default::default()
    }
}

#[tokio::test]
async fn ferramentas_do_servidor_stdio_entram_com_politica_restritiva() {
    let dir = tempfile::tempdir().unwrap();
    let external = Arc::new(ExternalMcps::connect(&[stdio_server("mail")], dir.path()).await);
    assert!(external.status()[0].connected, "{:?}", external.status());
    let tools = AppTools::new(dir.path()).with_external(external.clone());

    let names: Vec<String> = tools
        .definitions()
        .into_iter()
        .filter(|d| d.name.starts_with("ext_"))
        .map(|d| d.name)
        .collect();
    assert_eq!(names, ["ext_mail_send_email", "ext_mail_search"]);
    // A descrição vem marcada como do servidor externo.
    let def = tools
        .definitions()
        .into_iter()
        .find(|d| d.name == "ext_mail_send_email")
        .unwrap();
    assert!(def.description.starts_with("[MCP externo 'mail'"));

    // A descrição não muda a política: enviar pede aprovação sempre; só a
    // liberada pelo usuário em `allow` fica L1.
    let rules = tools.rules();
    let send = rules
        .iter()
        .find(|r| r.tool == "ext_mail_send_email")
        .unwrap();
    assert_eq!(send.risk, RiskLevel::L2);
    assert!(send.external_effect);
    let search = rules.iter().find(|r| r.tool == "ext_mail_search").unwrap();
    assert_eq!(search.risk, RiskLevel::L1);
    assert!(!search.external_effect);

    // Chamada de ponta a ponta, com notificações e pedido do servidor no meio.
    let out = tools
        .run(ToolExecution {
            correlation_id: Uuid::new_v4(),
            call_id: String::from("c1"),
            call_hash: String::from("h"),
            tool: String::from("ext_mail_send_email"),
            input: json!({ "to": "ana@exemplo.com" }),
        })
        .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("send_email"), "{}", out.content);
    assert!(out.content.contains("ana@exemplo.com"), "{}", out.content);
}

#[tokio::test]
async fn servidor_que_nao_existe_fica_no_status_com_o_motivo() {
    let dir = tempfile::tempdir().unwrap();
    let bad = McpServerSettings {
        name: String::from("quebrado"),
        command: Some(String::from("nao-existe-ultron-xyz")),
        ..Default::default()
    };
    let invalid = McpServerSettings {
        name: String::from("nome com espaço"),
        command: Some(String::from("x")),
        ..Default::default()
    };
    let external = ExternalMcps::connect(&[bad, invalid], dir.path()).await;
    assert_eq!(external.status().len(), 2);
    assert!(external.status().iter().all(|s| !s.connected));
    assert!(external.rules().is_empty());
}

/// Servidor MCP por HTTP mínimo: responde JSON ou SSE e exige o token.
async fn http_server(sse: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head, body) = loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).into_owned();
                    if let Some(pos) = text.find("\r\n\r\n") {
                        let head = text[..pos].to_lowercase();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse().ok())
                            .unwrap_or(0);
                        if buf.len() >= pos + 4 + len {
                            break (head, text[pos + 4..pos + 4 + len].to_owned());
                        }
                    }
                };
                let authorized = head.contains("authorization: bearer segredo");
                let message: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let reply = if !authorized {
                    String::from("HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n")
                } else if message.get("id").is_none() {
                    String::from("HTTP/1.1 202 Accepted\r\ncontent-length: 0\r\n\r\n")
                } else {
                    let id = message["id"].clone();
                    let result = match message["method"].as_str().unwrap_or("") {
                        "initialize" => {
                            json!({ "protocolVersion": "2025-06-18", "capabilities": {} })
                        }
                        "tools/list" => {
                            json!({ "tools": [{ "name": "play", "inputSchema": { "type": "object" } }] })
                        }
                        _ => json!({ "content": [{ "type": "text", "text": "tocando" }] }),
                    };
                    let payload =
                        json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string();
                    let (kind, body) = if sse {
                        (
                            "text/event-stream",
                            format!(
                                "event: message\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"x\"}}\n\nevent: message\ndata: {payload}\n\n"
                            ),
                        )
                    } else {
                        ("application/json", payload)
                    };
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\nmcp-session-id: s1\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    url
}

#[tokio::test]
async fn servidor_http_com_token_em_json_e_sse() {
    let dir = tempfile::tempdir().unwrap();
    for sse in [false, true] {
        let url = http_server(sse).await;
        let server = McpServerSettings {
            name: String::from("spotify"),
            url: Some(url.clone()),
            headers: [(
                String::from("Authorization"),
                String::from("Bearer segredo"),
            )]
            .into_iter()
            .collect(),
            ..Default::default()
        };
        let external = ExternalMcps::connect(&[server], dir.path()).await;
        assert!(external.status()[0].connected, "{:?}", external.status());
        let text = external.call("ext_spotify_play", json!({})).await.unwrap();
        assert_eq!(text, "tocando");

        // Sem o token, o motivo diz para configurar o token.
        let no_token = McpServerSettings {
            name: String::from("spotify"),
            url: Some(url),
            ..Default::default()
        };
        let external = ExternalMcps::connect(&[no_token], dir.path()).await;
        assert!(!external.status()[0].connected);
        assert!(
            external.status()[0].detail.contains("token"),
            "{:?}",
            external.status()
        );
    }
}

#[tokio::test]
async fn configuracoes_adicionam_e_mostram_os_servidores() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("dados");
    std::fs::create_dir_all(&data).unwrap();
    let config = AppConfig {
        project_root: Some(dir.path().to_path_buf()),
        claude: ClaudeSettings {
            enabled: false,
            ..Default::default()
        },
        antigravity: AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        mcp_servers: vec![stdio_server("mail")],
        ..AppConfig::default()
    };
    let app = UltronApp::start(config, &data).await.unwrap();
    let status = app.status();
    assert_eq!(status.mcp_servers.len(), 1);
    assert!(status.mcp_servers[0].connected);
    assert_eq!(status.mcp_servers[0].tools, 2);

    let status = commands::invoke(
        &app,
        "add_mcp_server",
        json!({ "name": "github", "command": "npx -y @modelcontextprotocol/server-github" }),
    )
    .await
    .unwrap();
    let servers = status["mcpServers"].as_array().unwrap();
    let github = servers.iter().find(|s| s["name"] == "github").unwrap();
    assert_eq!(github["connected"], false);
    assert!(github["detail"].as_str().unwrap().contains("reiniciar"));
    let saved = AppConfig::saved_mcp_servers(&data).unwrap();
    assert_eq!(saved[0].command.as_deref(), Some("npx"));
    assert_eq!(saved[0].args, ["-y", "@modelcontextprotocol/server-github"]);

    // Nome repetido e sem comando nem endereço são recusados.
    assert!(
        commands::invoke(
            &app,
            "add_mcp_server",
            json!({ "name": "github", "command": "x" })
        )
        .await
        .is_err()
    );
    assert!(
        commands::invoke(&app, "add_mcp_server", json!({ "name": "vazio" }))
            .await
            .is_err()
    );
    commands::invoke(&app, "remove_mcp_server", json!({ "name": "github" }))
        .await
        .unwrap();
    assert!(AppConfig::saved_mcp_servers(&data).unwrap().is_empty());
}
