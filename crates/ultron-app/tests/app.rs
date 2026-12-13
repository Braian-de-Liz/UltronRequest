//! `UltronApp` de ponta a ponta, sem rede externa:
//! - motor Nativo contra um servidor HTTP local compatível com OpenAI;
//! - Claude Code pelo `fake-claude`, com o `ultron-hook` real e o MCP real.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use ultron_app::config::{NativeApi, NativeSettings};
use ultron_app::{AppConfig, NATIVE_ID, PERSONA, UltronApp};
use ultron_events::types;
use ultron_security::AutonomyProfile;
use ultron_testkit::{FakeClaudeScript, fake_claude_path, read_fake_claude_log, ultron_hook_path};

/// Servidor OpenAI-compatible que devolve as respostas SSE na ordem e guarda
/// o corpo de cada requisição.
async fn llm_server(responses: Vec<String>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let sink = bodies.clone();
    let queue = Arc::new(Mutex::new(VecDeque::from(responses)));
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            let header_end = loop {
                let n = stream.read(&mut buf).await.unwrap();
                if n == 0 {
                    break None;
                }
                raw.extend_from_slice(&buf[..n]);
                if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(pos + 4);
                }
            };
            let Some(header_end) = header_end else {
                continue;
            };
            let head = String::from_utf8_lossy(&raw[..header_end]).to_lowercase();
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map(|v| v.trim().parse().unwrap())
                .unwrap_or(0);
            while raw.len() < header_end + len {
                let n = stream.read(&mut buf).await.unwrap();
                raw.extend_from_slice(&buf[..n]);
            }
            sink.lock()
                .unwrap()
                .push(serde_json::from_slice(&raw[header_end..header_end + len]).unwrap());
            let body = queue.lock().unwrap().pop_front().unwrap_or_default();
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), bodies)
}

fn sse_text(text: &str) -> String {
    format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({ "choices": [{ "delta": { "content": text } }] }),
        json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }] })
    )
}

fn sse_tool(call_id: &str, name: &str, args: Value) -> String {
    format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({ "choices": [{
            "delta": { "tool_calls": [{
                "index": 0,
                "id": call_id,
                "function": { "name": name, "arguments": args.to_string() },
            }]},
            "finish_reason": "tool_calls",
        }]})
    )
}

fn native_config(project: &Path, base_url: String) -> AppConfig {
    AppConfig {
        project_root: Some(project.to_path_buf()),
        native: Some(NativeSettings {
            api: NativeApi::OpenaiCompatible,
            model: "modelo-local".into(),
            base_url: Some(base_url),
            api_key_env: None,
            max_tokens: None,
        }),
        claude: ultron_app::config::ClaudeSettings {
            enabled: false,
            ..Default::default()
        },
        // Hermético: não sobe um `agy` que exista na máquina de quem testa.
        antigravity: ultron_app::config::AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        ..AppConfig::default()
    }
}

#[tokio::test]
async fn native_turn_writes_the_file_without_asking_and_audits_it() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "write_file",
            json!({ "path": "notas/oi.txt", "content": "olá" }),
        ),
        sse_text("Arquivo criado."),
    ])
    .await;
    let app = UltronApp::start(native_config(&project, base), dir.path().join("dados"))
        .await
        .unwrap();
    let status = app.status();
    assert!(
        status
            .providers
            .iter()
            .any(|p| p.id == NATIVE_ID && p.available)
    );
    let session = app.create_session("teste").await.unwrap();

    // Escrever arquivo é L1: grava sem abrir o modal.
    let turn = app
        .send(session.id, NATIVE_ID, "crie notas/oi.txt")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Arquivo criado.");
    assert!(app.pending_approvals().is_empty());
    assert_eq!(
        std::fs::read_to_string(project.join("notas/oi.txt")).unwrap(),
        "olá"
    );

    // Persona no prompt de sistema e ferramentas oferecidas ao modelo.
    let first = bodies.lock().unwrap()[0].clone();
    assert_eq!(first["messages"][0]["role"], "system");
    let system = first["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with(PERSONA), "{system}");
    assert!(system.contains("Agora é"));
    let tools: Vec<String> = first["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(tools.contains(&"read_file".to_owned()));
    assert!(tools.contains(&"write_file".to_owned()));

    // Conversa e auditoria persistidas.
    let messages = app.messages(session.id).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[1].text, "Arquivo criado.");
    let audit = app.audit(50).await.unwrap();
    assert!(audit.iter().any(|a| a.decision.as_deref() == Some("allow")));
    assert!(
        !audit
            .iter()
            .any(|a| a.decision.as_deref() == Some("require_approval"))
    );
}

#[tokio::test]
async fn observer_profile_blocks_the_write() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, _bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "write_file",
            json!({ "path": "y.txt", "content": "y" }),
        ),
        sse_text("Perfil não deixa."),
    ])
    .await;
    let app = UltronApp::start(native_config(&project, base), dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("negar").await.unwrap();

    // Observer: nem chega a pedir aprovação.
    app.set_profile(AutonomyProfile::Observer).unwrap();
    assert_eq!(app.status().profile, "observer");
    app.send(session.id, NATIVE_ID, "grave y").await.unwrap();
    assert!(!project.join("y.txt").exists());
    let audit = app.audit(50).await.unwrap();
    assert!(audit.iter().any(|a| a.summary.contains("perfil Observer")));
}

#[tokio::test]
async fn native_reads_project_files_and_gets_vault_memory_in_context() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(vault.join("Projetos")).unwrap();
    std::fs::write(project.join("main.rs"), "fn main() { println!(\"oi\"); }").unwrap();
    std::fs::write(
        vault.join("Projetos/Deploy.md"),
        "# Deploy\n\nO deploy do Ultron acontece toda sexta às 18h.\n",
    )
    .unwrap();
    std::fs::write(
        vault.join("Projetos/Ultron.md"),
        "# Ultron\n\nVeja [[Deploy]].\n",
    )
    .unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool("c1", "read_file", json!({ "path": "main.rs" })),
        sse_text("O main imprime oi; o deploy é na sexta."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.vault_root = Some(vault);
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    assert_eq!(app.status().vault.notes, 2);
    let session = app.create_session("memória").await.unwrap();

    app.send(session.id, NATIVE_ID, "quando é o deploy?")
        .await
        .unwrap();
    let sent = bodies.lock().unwrap().clone();
    let system = sent[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("sexta"), "{system}");
    assert!(system.contains("Projetos/Deploy.md"));
    let tool_names: Vec<&str> = sent[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(tool_names.contains(&"vault_search"));
    // O resultado de read_file volta ao modelo.
    let last = sent[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["role"], "tool");
    assert!(last["content"].as_str().unwrap().contains("println"));

    // O grafo vem do vault.
    let graph = app.knowledge_graph().await.unwrap();
    assert!(graph.available);
    assert_eq!(graph.nodes.len(), 2);
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].from, "Projetos/Ultron.md");
    assert_eq!(graph.edges[0].to, "Projetos/Deploy.md");
}

#[tokio::test]
async fn native_cannot_escape_the_project_root() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(dir.path().join("segredo.txt"), "não leia").unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool("c1", "read_file", json!({ "path": "../segredo.txt" })),
        sse_text("Não consegui."),
    ])
    .await;
    let app = UltronApp::start(native_config(&project, base), dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("fuga").await.unwrap();
    app.send(session.id, NATIVE_ID, "leia ../segredo.txt")
        .await
        .unwrap();
    let last = bodies.lock().unwrap()[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert!(!last["content"].as_str().unwrap().contains("não leia"));
}

#[tokio::test]
async fn claude_code_runs_in_the_project_with_ultron_hook_and_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let allowed = dir.path().join("ultron-ran");
    let read = dir.path().join("read-ran");
    let blocked = dir.path().join("bash-ran");
    let own_mcp = dir.path().join("github-ran");
    let script = FakeClaudeScript::new()
        .init()
        .pretooluse(
            "t1",
            "mcp__ultron__list_windows",
            json!({}),
            Some(&allowed),
            None,
        )
        .pretooluse(
            "t2",
            "Read",
            json!({ "file_path": "a.rs" }),
            Some(&read),
            None,
        )
        .pretooluse(
            "t3",
            "Bash",
            json!({ "command": "rm -rf /" }),
            Some(&blocked),
            None,
        )
        .pretooluse(
            "t4",
            "mcp__github__create_issue",
            json!({ "title": "bug" }),
            Some(&own_mcp),
            None,
        )
        .text_delta("Vi as janelas; ")
        .text_delta("o resto é com o Ultron.")
        .result("Vi as janelas; o resto é com o Ultron.")
        .write(dir.path())
        .unwrap();
    let log = dir.path().join("claude.log");
    let mut config = AppConfig {
        project_root: Some(project.clone()),
        // Hermético: não sobe um `agy` que exista na máquina de quem testa.
        antigravity: ultron_app::config::AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        ..AppConfig::default()
    };
    config.claude.executable = Some(fake_claude_path());
    config.claude.hook_executable = Some(ultron_hook_path());
    config.claude.env.insert(
        "ULTRON_FAKE_CLAUDE_SCRIPT".into(),
        script.to_string_lossy().into_owned(),
    );
    config.claude.env.insert(
        "ULTRON_FAKE_CLAUDE_LOG".into(),
        log.to_string_lossy().into_owned(),
    );
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, &data).await.unwrap();
    let status = app.status();
    let claude = status
        .providers
        .iter()
        .find(|p| p.id == "claude-code")
        .unwrap();
    assert!(claude.available, "{}", claude.detail);
    assert!(claude.detail.contains("hook"));
    let mcp_url = status.mcp.clone().unwrap();

    let session = app.create_session("claude").await.unwrap();

    // O modal do Ultron decide as capacidades próprias do Claude Code: nega
    // o terminal e aprova o MCP do usuário.
    let mut events = app.subscribe();
    let ui = app.clone();
    let clicker = tokio::spawn(async move {
        let mut asked = Vec::new();
        while asked.len() < 2 {
            let event = events.recv().await.unwrap();
            if event.event_type == types::APPROVAL_REQUESTED {
                for p in ui.pending_approvals() {
                    let approve = p.tool != "Bash";
                    ui.resolve_approval(p.id, approve);
                    asked.push(p.tool.clone());
                }
            }
        }
        asked
    });
    let turn = app
        .send(session.id, "claude-code", "o que está aberto?")
        .await
        .unwrap();
    assert_eq!(turn.reply, "Vi as janelas; o resto é com o Ultron.");
    assert_eq!(
        clicker.await.unwrap(),
        ["Bash", "mcp__github__create_issue"]
    );

    // A ferramenta do Ultron chega ao gateway; as capacidades próprias do
    // Claude Code seguem ligadas, sob a política do Ultron.
    assert!(
        allowed.exists(),
        "mcp__ultron__* passa para o gateway do Ultron"
    );
    assert!(read.exists(), "ler é livre (L0)");
    assert!(!blocked.exists(), "o terminal negado no modal não roda");
    assert!(own_mcp.exists(), "o MCP do usuário roda após aprovação");
    assert!(app.pending_approvals().is_empty());

    // A auditoria do hook caiu na sessão certa do Ultron (via env).
    let audit_text = std::fs::read_to_string(data.join("policy-audit.jsonl")).unwrap();
    let entries: Vec<Value> = audit_text
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let decisions: Vec<(&str, &str)> = entries
        .iter()
        .map(|e| (e["tool"].as_str().unwrap(), e["decision"].as_str().unwrap()))
        .collect();
    assert_eq!(
        decisions,
        [
            ("mcp__ultron__list_windows", "allow"),
            ("Read", "allow"),
            ("Bash", "require_approval"),
            ("mcp__github__create_issue", "require_approval"),
            ("mcp__github__create_issue", "allow"),
        ]
    );
    assert!(
        entries
            .iter()
            .all(|e| e["session_id"] == json!(session.id.to_string()))
    );

    // O CLI recebeu settings e mcp-config.
    let invocations = read_fake_claude_log(&log);
    let argv: Vec<String> = serde_json::from_value(invocations[0]["argv"].clone()).unwrap();
    assert!(argv.contains(&"--settings".to_owned()));
    assert!(argv.contains(&"--mcp-config".to_owned()));
    // As capacidades e MCPs próprios do Claude Code continuam ligados.
    assert!(!argv.contains(&"--strict-mcp-config".to_owned()));
    assert!(!argv.contains(&"--disallowedTools".to_owned()));
    let prompt = argv
        .iter()
        .position(|a| a == "--append-system-prompt")
        .map(|i| argv[i + 1].clone())
        .unwrap();
    assert!(prompt.contains("Você é o Ultron"));

    // O MCP do Ultron responde com o token do arquivo e recusa sem ele.
    let mcp_config: Value =
        serde_json::from_slice(&std::fs::read(data.join("claude-mcp.json")).unwrap()).unwrap();
    let auth = mcp_config["mcpServers"]["ultron"]["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .to_owned();
    let tools = mcp_post(&mcp_url, Some(&auth)).await;
    assert!(tools.contains("project_context"), "{tools}");
    // Todas as ferramentas do Ultron, não só a memória.
    for tool in ["list_windows", "press_keys", "screenshot", "read_file"] {
        assert!(tools.contains(tool), "{tool} ausente: {tools}");
    }

    // Ponte stdio (agentes ACP sem MCP por HTTP): o hook real repassa ao
    // mesmo servidor e devolve a resposta numa linha.
    let token = auth.trim_start_matches("Bearer ").to_owned();
    let mut proxy = std::process::Command::new(ultron_hook_path())
        .args(["mcp-proxy", "--url", &mcp_url])
        .env("ULTRON_MCP_TOKEN", &token)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut stdin = proxy.stdin.take().unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":7,"method":"tools/list"}}"#).unwrap();
    }
    let out = tokio::task::spawn_blocking(move || proxy.wait_with_output().unwrap())
        .await
        .unwrap();
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 1, "notificação não gera resposta");
    assert_eq!(lines[0]["id"], 7);
    assert!(
        lines[0]["result"]["tools"]
            .to_string()
            .contains("press_keys")
    );
    let denied = mcp_post(&mcp_url, None).await;
    assert!(denied.contains("401"), "{denied}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(data.join("claude-mcp.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "o token do MCP não pode ser legível por outros"
        );
    }
}

async fn mcp_post(url: &str, auth: Option<&str>) -> String {
    let addr = url
        .trim_start_matches("http://")
        .trim_end_matches("/mcp")
        .to_owned();
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let auth = auth
        .map(|a| format!("Authorization: {a}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: x\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    tokio::time::timeout(Duration::from_secs(5), stream.read_to_string(&mut out))
        .await
        .unwrap()
        .unwrap();
    out
}

#[tokio::test]
async fn missing_pieces_show_up_in_status_instead_of_crashing() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = AppConfig {
        project_root: Some(dir.path().to_path_buf()),
        vault_root: Some(dir.path().join("nao-existe")),
        // Hermético: não sobe um `agy` que exista na máquina de quem testa.
        antigravity: ultron_app::config::AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        ..AppConfig::default()
    };
    config.claude.executable = Some(dir.path().join("sem-claude"));
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let status = app.status();
    let claude = status
        .providers
        .iter()
        .find(|p| p.id == "claude-code")
        .unwrap();
    assert!(!claude.available);
    let native = status.providers.iter().find(|p| p.id == NATIVE_ID).unwrap();
    assert!(!native.available);
    assert!(status.vault.configured && !status.vault.available);

    let session = app.create_session("").await.unwrap();
    assert_eq!(session.title, "Nova conversa");
    let err = app.send(session.id, NATIVE_ID, "oi").await.unwrap_err();
    assert!(err.to_string().contains("Nativo"));
    let err = app.send(session.id, "claude-code", "oi").await.unwrap_err();
    assert!(err.to_string().contains("não registrado"), "{err}");
}

#[tokio::test]
async fn native_uses_the_real_os_operator_and_launching_needs_approval() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let marker = dir.path().join("abriu");
    let (base, bodies) = llm_server(vec![
        sse_tool("c1", "list_processes", json!({})),
        sse_text("Vi os processos."),
        sse_tool(
            "c2",
            "launch_app",
            json!({ "app": "touch", "args": [marker.to_string_lossy()] }),
        ),
        sse_text("Não abri."),
    ])
    .await;
    let app = UltronApp::start(native_config(&project, base), dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("sistema").await.unwrap();

    app.send(session.id, NATIVE_ID, "o que está rodando?")
        .await
        .unwrap();
    let result = bodies.lock().unwrap()[1]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(result["role"], "tool");
    if cfg!(unix) {
        let pid = std::process::id().to_string();
        assert!(
            result["content"].as_str().unwrap().contains(&pid),
            "a lista real de processos inclui este teste"
        );
    }

    // Abrir programa é L2: sem ninguém aprovar (negado), nada roda.
    let mut events = app.subscribe();
    let ui = app.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.event_type == types::APPROVAL_REQUESTED {
                for p in ui.pending_approvals() {
                    assert_eq!(p.tool, "launch_app");
                    ui.resolve_approval(p.id, false);
                }
            }
        }
    });
    app.send(session.id, NATIVE_ID, "abra o touch")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!marker.exists(), "launch_app negado não pode executar");
}

#[tokio::test]
async fn acting_on_other_windows_always_requires_approval_even_in_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "type_text",
            json!({ "window": "Terminal", "text": "rm -rf ~" }),
        ),
        sse_text("Não digitei."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.profile = AutonomyProfile::AutonomousSandbox;
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("janelas").await.unwrap();

    let mut events = app.subscribe();
    let ui = app.clone();
    let asked = tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.event_type == types::APPROVAL_REQUESTED {
                let p = ui.pending_approvals();
                ui.resolve_approval(p[0].id, false);
                return p[0].tool.clone();
            }
        }
        String::new()
    });
    app.send(session.id, NATIVE_ID, "digite no terminal")
        .await
        .unwrap();
    // Efeito externo: nem o sandbox autônomo pula a aprovação.
    assert_eq!(asked.await.unwrap(), "type_text");
    let tools: Vec<String> = bodies.lock().unwrap()[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap().to_owned())
        .collect();
    assert!(tools.contains(&"click_element".to_owned()));
}

#[tokio::test]
async fn claude_code_own_terminal_follows_the_ultron_profile() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let ran = dir.path().join("bash-ran");
    let script = FakeClaudeScript::new()
        .init()
        .pretooluse(
            "t1",
            "Bash",
            json!({ "command": "touch x" }),
            Some(&ran),
            None,
        )
        .text_delta("Não consegui rodar.")
        .result("Não consegui rodar.")
        .write(dir.path())
        .unwrap();
    let mut config = AppConfig {
        project_root: Some(project),
        // Observer: o Ultron só observa, então o terminal do Claude Code
        // é negado sem nem perguntar.
        profile: ultron_security::AutonomyProfile::Observer,
        // Hermético: não sobe um `agy` que exista na máquina de quem testa.
        antigravity: ultron_app::config::AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        ..AppConfig::default()
    };
    config.claude.executable = Some(fake_claude_path());
    config.claude.hook_executable = Some(ultron_hook_path());
    config.claude.env.insert(
        "ULTRON_FAKE_CLAUDE_SCRIPT".into(),
        script.to_string_lossy().into_owned(),
    );
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, &data).await.unwrap();
    let session = app.create_session("terminal").await.unwrap();
    let turn = app.send(session.id, "claude-code", "rode").await.unwrap();
    assert_eq!(turn.reply, "Não consegui rodar.");
    assert!(
        !ran.exists(),
        "no Observer o terminal do Claude Code não roda"
    );
    assert!(app.pending_approvals().is_empty(), "nem chega a perguntar");

    let audit = std::fs::read_to_string(data.join("policy-audit.jsonl")).unwrap();
    let last: Value = serde_json::from_str(audit.lines().last().unwrap()).unwrap();
    assert_eq!(last["decision"], "deny");
    assert_eq!(last["tool"], "Bash");
}

#[tokio::test]
async fn folders_added_in_settings_apply_at_once_and_secrets_stay_protected() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    let disco = dir.path().join("disco-d");
    // Como no app real, os dados do Ultron ficam dentro de uma pasta
    // liberada (a pessoal, em AppData) e mesmo assim são protegidos.
    let data = project.join(".ultron");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&disco).unwrap();
    std::fs::write(disco.join("planilha.csv"), "mes,valor\njan,10").unwrap();
    let planilha = std::fs::canonicalize(&disco).unwrap().join("planilha.csv");
    let read = |id: &str| {
        sse_tool(
            id,
            "read_file",
            json!({ "path": planilha.to_string_lossy() }),
        )
    };
    let (base, bodies) = llm_server(vec![
        read("c1"),
        sse_text("Fora das pastas."),
        read("c2"),
        sse_text("Li."),
        sse_tool(
            "c3",
            "read_file",
            json!({ "path": data.join("config.json").to_string_lossy() }),
        ),
        sse_text("Protegido."),
    ])
    .await;
    let app = UltronApp::start(native_config(&project, base), &data)
        .await
        .unwrap();
    let tool_result = |n: usize| -> String {
        let body = &bodies.lock().unwrap()[n];
        body["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|m| m["role"] == "tool")
            .unwrap()["content"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let session = app.create_session("pastas").await.unwrap();

    // Antes: a pasta não está liberada.
    app.send(session.id, NATIVE_ID, "leia a planilha")
        .await
        .unwrap();
    let refused = tool_result(1);
    assert!(refused.contains("caminho recusado"), "{refused}");
    assert!(!refused.contains("jan,10"));

    // Liberada nas Configurações: vale já no próximo pedido, sem reabrir.
    app.add_folder(&disco.to_string_lossy()).unwrap();
    let status = app.status();
    assert_eq!(status.folders.extra.len(), 1);
    assert!(status.folders.protected > 0);
    app.send(session.id, NATIVE_ID, "leia de novo")
        .await
        .unwrap();
    assert!(tool_result(3).contains("jan,10"));

    // Os dados do Ultron (config, política, auditoria) nunca são liberados.
    app.send(session.id, NATIVE_ID, "leia a configuração")
        .await
        .unwrap();
    assert!(
        tool_result(5).contains("pasta protegida"),
        "{}",
        tool_result(5)
    );
    assert!(app.add_folder(&data.to_string_lossy()).is_err());
    assert!(app.add_folder("relativa").is_err());

    // Fica gravado no config.json, e o arquivo do hook acompanha.
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(data.join("config.json")).unwrap()).unwrap();
    assert_eq!(saved["extra_folders"].as_array().unwrap().len(), 1);
    let scope_file = std::fs::read_to_string(data.join(ultron_app::scope::SCOPE_FILE)).unwrap();
    assert!(scope_file.contains("disco-d"));

    app.remove_folder(&disco.to_string_lossy()).unwrap();
    assert!(app.status().folders.extra.is_empty());
    assert!(app.remove_folder(&disco.to_string_lossy()).is_err());
}

/// Hook de uma versão anterior recusaria os argumentos novos e, por falhar
/// fechado, bloquearia toda ferramenta. O app percebe antes e desliga o
/// Claude Code com a instrução para recompilar, em vez de rodá-lo sem política.
#[cfg(unix)]
#[tokio::test]
async fn outdated_hook_turns_claude_code_off_with_a_clear_reason() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let old_hook = dir.path().join("ultron-hook");
    std::fs::write(
        &old_hook,
        "#!/bin/sh\necho \"ultron-hook: subcomando desconhecido: $1\" >&2\nexit 2\n",
    )
    .unwrap();
    std::fs::set_permissions(&old_hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut config = AppConfig {
        project_root: Some(dir.path().to_path_buf()),
        antigravity: ultron_app::config::AntigravitySettings {
            enabled: false,
            ..Default::default()
        },
        ..AppConfig::default()
    };
    config.claude.executable = Some(fake_claude_path());
    config.claude.hook_executable = Some(old_hook);
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let claude = app
        .status()
        .providers
        .into_iter()
        .find(|p| p.id == "claude-code")
        .unwrap();
    assert!(!claude.available);
    assert!(claude.detail.contains("desatualizado"), "{}", claude.detail);
    assert!(
        claude
            .detail
            .contains("cargo build -p ultron-security --bin ultron-hook")
    );

    // O hook atual responde a versão certa.
    let out = std::process::Command::new(ultron_hook_path())
        .arg("version")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("ultron-hook {}", ultron_security::HOOK_PROTOCOL)
    );
}

#[tokio::test]
async fn conversations_and_facts_go_to_memory_without_a_vault() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "remember",
            json!({ "fact": "prefere café sem açúcar" }),
        ),
        sse_text("Anotado."),
        // Pedido de resumo da conversa, depois da pausa.
        sse_text(
            "TÍTULO: Preferência de café\n## Resumo\nO usuário contou como gosta do café.\n\
             ## Sobre o usuário\n- prefere café sem açúcar\n## Pendências\n- nada\n",
        ),
        sse_text("Sem açúcar, como você gosta."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.memory_idle_secs = 1;
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, data.clone()).await.unwrap();
    // Sem ULTRON_VAULT, a memória fica numa pasta do próprio Ultron.
    let status = app.status();
    assert!(status.vault.available, "{}", status.vault.detail);
    let memory = data.join("memoria");

    let first = app.create_session("café").await.unwrap();
    app.send(first.id, NATIVE_ID, "eu tomo café sem açúcar, lembra disso")
        .await
        .unwrap();
    let facts = std::fs::read_to_string(memory.join("Ultron/Memoria/fatos.md")).unwrap();
    assert!(facts.contains("- prefere café sem açúcar"), "{facts}");

    // Depois da pausa, o resumo da conversa vai para o vault.
    let conversations = memory.join("Ultron/Conversas");
    let mut note = None;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if let Some(entry) = std::fs::read_dir(&conversations)
            .ok()
            .and_then(|mut d| d.next())
        {
            note = Some(std::fs::read_to_string(entry.unwrap().path()).unwrap());
            break;
        }
    }
    let note = note.expect("o resumo da conversa não foi gravado");
    assert!(note.contains("# Preferência de café"), "{note}");
    assert!(note.contains(&first.id.to_string()));
    let summary_request = bodies.lock().unwrap()[2].to_string();
    assert!(summary_request.contains("lembra disso"));

    // Numa conversa nova, o Nativo já sabe do fato e acha o resumo.
    let second = app.create_session("outra").await.unwrap();
    app.send(second.id, NATIVE_ID, "como eu tomo meu café?")
        .await
        .unwrap();
    let sent = bodies.lock().unwrap().clone();
    let system = sent[3]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("prefere café sem açúcar"), "{system}");
}

async fn wait_event(events: &mut ultron_events::Subscriber, kind: &str) -> ultron_events::Event {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let event = events.recv().await.unwrap();
            if event.event_type == kind {
                return (*event).clone();
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("evento {kind} não chegou"))
}

#[tokio::test]
async fn reminders_fire_and_scheduled_tasks_run_with_the_native_engine() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "schedule_reminder",
            json!({ "text": "tomar água", "in_minutes": 0.01 }),
        ),
        sse_text("Combinado, te aviso."),
        // A tarefa agendada, na hora.
        sse_text("Feito: 3 e-mails novos, nada urgente."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.memory_idle_secs = 0;
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, data.clone()).await.unwrap();
    let mut events = app.subscribe();

    let session = app.create_session("agenda").await.unwrap();
    app.send(session.id, NATIVE_ID, "me lembra de tomar água")
        .await
        .unwrap();
    // O Nativo sabe a hora.
    let system = bodies.lock().unwrap()[0]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(system.contains("Agora é"), "{system}");

    let reminder = wait_event(&mut events, ultron_app::EVENT_REMINDER).await;
    assert_eq!(reminder.payload["text"], "tomar água");
    assert!(app.agenda().is_empty());

    // Tarefa criada pela interface roda numa conversa nova.
    let item = ultron_app::commands::invoke(
        &app,
        "add_agenda_item",
        json!({ "kind": "task", "text": "resuma meus e-mails", "in_minutes": 0 }),
    )
    .await
    .unwrap();
    assert_eq!(item["kind"], "task");
    let done = wait_event(&mut events, ultron_app::EVENT_TASK_DONE).await;
    assert_eq!(done.payload["ok"], true, "{}", done.payload);
    assert!(
        done.payload["reply"]
            .as_str()
            .unwrap()
            .contains("3 e-mails")
    );
    let task_request = bodies.lock().unwrap()[2].to_string();
    assert!(task_request.contains("resuma meus e-mails"));

    // A agenda fica salva nos dados do app.
    ultron_app::commands::invoke(
        &app,
        "add_agenda_item",
        json!({ "kind": "reminder", "text": "reunião", "at": "2099-01-01 10:00", "repeat": "weekly" }),
    )
    .await
    .unwrap();
    let saved = std::fs::read_to_string(data.join("agenda.json")).unwrap();
    assert!(saved.contains("reunião") && saved.contains("weekly"));
    let listed = app.agenda();
    ultron_app::commands::invoke(
        &app,
        "cancel_agenda_item",
        json!({ "id": listed[0].short_id }),
    )
    .await
    .unwrap();
    assert!(app.agenda().is_empty());
}

#[tokio::test]
async fn timed_approval_covers_repeats_but_never_external_effects_and_shows_in_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, _bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "schedule_task",
            json!({ "prompt": "resuma meus e-mails", "in_minutes": 600 }),
        ),
        sse_text("Agendei a primeira."),
        sse_tool(
            "c2",
            "schedule_task",
            json!({ "prompt": "organize a pasta Downloads", "in_minutes": 600 }),
        ),
        sse_text("Agendei a segunda."),
        sse_tool(
            "c3",
            "type_text",
            json!({ "window": "Bloco", "text": "oi" }),
        ),
        sse_text("Não digitei."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.memory_idle_secs = 0;
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("prazo").await.unwrap();
    let mut events = app.subscribe();

    // Primeira tarefa: o modal oferece o prazo e o usuário aprova por 15 min.
    let ui = app.clone();
    let clicker = tokio::spawn(async move {
        let requested = wait_event(&mut events, types::APPROVAL_REQUESTED).await;
        assert_eq!(requested.payload["grantable"], true);
        let id = requested.payload["approval_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let ok = ultron_app::commands::invoke(
            &ui,
            "resolve_approval",
            json!({ "approvalId": id, "approved": true, "grantMinutes": 15 }),
        )
        .await
        .unwrap();
        assert_eq!(ok, true);
        events
    });
    app.send(session.id, NATIVE_ID, "agende a").await.unwrap();
    let mut events = clicker.await.unwrap();
    assert_eq!(app.grants().len(), 1);

    // Segunda tarefa na mesma conversa: passa sem perguntar.
    app.send(session.id, NATIVE_ID, "agende b").await.unwrap();
    assert_eq!(app.agenda().len(), 2);
    wait_event(&mut events, types::APPROVAL_AUTO).await;

    // Digitar em outra janela tem efeito externo: pergunta, sem oferecer prazo.
    let ui = app.clone();
    let denier = tokio::spawn(async move {
        let requested = wait_event(&mut events, types::APPROVAL_REQUESTED).await;
        assert_eq!(requested.payload["tool"], "type_text");
        assert_eq!(requested.payload["grantable"], false);
        let id: uuid::Uuid = requested.payload["approval_id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert!(ui.resolve_approval_for(id, false, 15));
    });
    app.send(session.id, NATIVE_ID, "digite oi").await.unwrap();
    denier.await.unwrap();

    let day = ultron_app::commands::invoke(&app, "timeline", json!({}))
        .await
        .unwrap();
    assert_eq!(day["counts"]["autoApproved"], 1, "{day}");
    assert_eq!(day["counts"]["denied"], 1);
    let texts: Vec<&str> = day["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(texts.contains(&"Conversa nova: prazo"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("agendou uma tarefa")));

    ultron_app::commands::invoke(&app, "revoke_grants", json!({}))
        .await
        .unwrap();
    assert!(app.grants().is_empty());
}

#[tokio::test]
async fn emergency_stop_denies_pending_approvals_and_revokes_grants() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, _bodies) = llm_server(vec![
        sse_tool(
            "c1",
            "type_text",
            json!({ "window": "Bloco", "text": "oi" }),
        ),
        sse_text("Parei."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.memory_idle_secs = 0;
    let app = UltronApp::start(config, dir.path().join("dados"))
        .await
        .unwrap();
    let session = app.create_session("parada").await.unwrap();
    let mut events = app.subscribe();

    // Digitar pede aprovação; em vez de responder, o usuário aciona a parada.
    let ui = app.clone();
    let stopper = tokio::spawn(async move {
        wait_event(&mut events, types::APPROVAL_REQUESTED).await;
        let stopped = ultron_app::commands::invoke(&ui, "emergency_stop", json!({}))
            .await
            .unwrap();
        assert_eq!(stopped["denied"], 1, "{stopped}");
    });
    // A parada cancela o turno em andamento.
    let outcome = app.send(session.id, NATIVE_ID, "digite oi").await;
    assert!(
        format!("{outcome:?}").contains("Cancelled"),
        "o turno deveria ser cancelado: {outcome:?}"
    );
    stopper.await.unwrap();

    assert!(app.pending_approvals().is_empty());
    assert!(app.grants().is_empty());
}

#[tokio::test]
async fn records_what_the_ultron_does_and_hands_the_steps_back_to_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("projeto");
    std::fs::create_dir_all(&project).unwrap();
    let (base, bodies) = llm_server(vec![
        sse_tool("c1", "list_dir", json!({})),
        sse_tool(
            "c2",
            "write_file",
            json!({ "path": "relatorio.txt", "content": "ok" }),
        ),
        sse_text("Relatório criado."),
        sse_tool("c3", "run_procedure", json!({ "name": "criar relatório" })),
        sse_text("Vou repetir."),
    ])
    .await;
    let mut config = native_config(&project, base);
    config.memory_idle_secs = 0;
    let data = dir.path().join("dados");
    let app = UltronApp::start(config, data.clone()).await.unwrap();
    let mut events = app.subscribe();
    let ui = app.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if event.event_type == types::APPROVAL_REQUESTED {
                for p in ui.pending_approvals() {
                    ui.resolve_approval(p.id, true);
                }
            }
        }
    });
    let session = app.create_session("gravação").await.unwrap();

    let state = ultron_app::commands::invoke(&app, "start_recording", json!({}))
        .await
        .unwrap();
    assert_eq!(state["recording"], 0);
    app.send(session.id, NATIVE_ID, "crie o relatório")
        .await
        .unwrap();
    // Só a ação entra; olhar a pasta não.
    assert_eq!(app.procedures().recording, Some(1));
    let state =
        ultron_app::commands::invoke(&app, "stop_recording", json!({ "name": "Criar relatório" }))
            .await
            .unwrap();
    assert_eq!(state["recording"], Value::Null);
    assert_eq!(state["saved"][0]["steps"], 1);
    let note =
        std::fs::read_to_string(data.join("memoria/Ultron/Procedimentos/criar-relatorio.md"))
            .unwrap();
    assert!(note.contains("write_file"), "{note}");

    app.send(
        session.id,
        NATIVE_ID,
        "repita o procedimento criar relatório",
    )
    .await
    .unwrap();
    let sent = bodies.lock().unwrap().clone();
    let last = sent[4]["messages"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["role"], "tool");
    let steps = last["content"].as_str().unwrap();
    assert!(steps.contains("1. write_file"), "{steps}");
    assert!(steps.contains("relatorio.txt"));
}
