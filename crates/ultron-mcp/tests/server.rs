//! Contrato do MCP Server (TDD.md, Fase 2): escopo por projeto, esquemas
//! validados e protocolo JSON-RPC sobre stdio.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use ultron_mcp::{
    AGENT_SESSION_STATUS, BUILTIN_TOOLS, McpServer, PROJECT_CONTEXT, PROTOCOL_VERSION,
    ProjectScope, ToolSpec,
};
use ultron_storage::{AgentSessionRecord, MessageRecord, SessionRecord, Store};
use uuid::Uuid;

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::seconds(seconds)
}

async fn fixture() -> Store {
    let store = Store::open_in_memory().await.unwrap();
    for (id, title, updated) in [(1, "alpha", 10), (2, "beta", 20)] {
        store
            .save_session(
                SessionRecord {
                    id: Uuid::from_u128(id),
                    title: title.into(),
                    state: "active".into(),
                    created_at: at(0),
                    updated_at: at(updated),
                },
                None,
            )
            .await
            .unwrap();
    }
    store
        .append_message(
            MessageRecord {
                id: Uuid::from_u128(100),
                session_id: Uuid::from_u128(1),
                role: "user".into(),
                content: "oi".into(),
                created_at: at(1),
            },
            vec![],
        )
        .await
        .unwrap();
    store
        .save_agent_session(AgentSessionRecord {
            session_id: Uuid::from_u128(1),
            provider_id: "claude-code".into(),
            provider_session_id: "p-1".into(),
            created_at: at(1),
            updated_at: at(2),
        })
        .await
        .unwrap();
    store
}

fn server(store: Store, allowed: &[&str]) -> McpServer {
    McpServer::new(store, ProjectScope::new("amotif", allowed.to_vec()))
}

async fn request(server: &McpServer, method: &str, params: Value) -> Value {
    server
        .handle(json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": method,
            "params": params,
        }))
        .await
        .unwrap()
}

async fn call(server: &McpServer, name: &str, arguments: Value) -> Value {
    request(
        server,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await
}

fn tool_names(response: &Value) -> Vec<String> {
    response["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn initialize_negotiates_a_supported_protocol_version() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let response = request(
        &server,
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "teste", "version": "1" } }),
    )
    .await;

    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["id"], 7);
    assert_eq!(response["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(response["result"]["serverInfo"]["name"], "ultron-mcp");
    assert_eq!(
        response["result"]["capabilities"]["tools"]["listChanged"],
        false
    );

    let unknown = request(
        &server,
        "initialize",
        json!({ "protocolVersion": "1999-01-01" }),
    )
    .await;
    assert_eq!(unknown["result"]["protocolVersion"], PROTOCOL_VERSION);
}

#[tokio::test]
async fn tools_list_only_returns_tools_in_the_project_scope() {
    let only_context = server(fixture().await, &[PROJECT_CONTEXT]);
    let response = request(&only_context, "tools/list", json!({})).await;
    assert_eq!(tool_names(&response), vec![PROJECT_CONTEXT]);

    let nothing = server(fixture().await, &[]);
    let response = request(&nothing, "tools/list", json!({})).await;
    assert!(tool_names(&response).is_empty());

    let everything = server(fixture().await, &BUILTIN_TOOLS);
    let response = request(&everything, "tools/list", json!({})).await;
    assert_eq!(
        tool_names(&response),
        vec![AGENT_SESSION_STATUS, PROJECT_CONTEXT]
    );

    let tool = &response["result"]["tools"][0];
    assert_eq!(tool["inputSchema"]["type"], "object");
    assert_eq!(tool["outputSchema"]["type"], "object");
}

#[tokio::test]
async fn calling_a_tool_outside_the_scope_is_rejected() {
    let server = server(fixture().await, &[PROJECT_CONTEXT]);
    let response = call(
        &server,
        AGENT_SESSION_STATUS,
        json!({ "session_id": Uuid::from_u128(1) }),
    )
    .await;

    assert_eq!(response["error"]["code"], -32602);
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("fora do escopo")
    );
    assert!(response.get("result").is_none());
}

#[tokio::test]
async fn unknown_tool_is_indistinguishable_from_out_of_scope() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let response = call(&server, "does_not_exist", json!({})).await;
    assert_eq!(response["error"]["code"], -32602);
    assert!(
        response["error"]["message"]
            .as_str()
            .unwrap()
            .contains("fora do escopo")
    );
}

#[tokio::test]
async fn invalid_arguments_are_protocol_errors() {
    let server = server(fixture().await, &BUILTIN_TOOLS);

    let extra = call(
        &server,
        PROJECT_CONTEXT,
        json!({ "limit": 1, "project": "outro" }),
    )
    .await;
    assert_eq!(extra["error"]["code"], -32602);

    let out_of_range = call(&server, PROJECT_CONTEXT, json!({ "limit": 0 })).await;
    assert_eq!(out_of_range["error"]["code"], -32602);

    let bad_uuid = call(&server, AGENT_SESSION_STATUS, json!({ "session_id": "x" })).await;
    assert_eq!(bad_uuid["error"]["code"], -32602);

    let not_an_object = request(
        &server,
        "tools/call",
        json!({ "name": PROJECT_CONTEXT, "arguments": [1, 2] }),
    )
    .await;
    assert_eq!(not_an_object["error"]["code"], -32602);
}

#[tokio::test]
async fn project_context_returns_sessions_most_recent_first() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let response = call(&server, PROJECT_CONTEXT, json!({})).await;
    let result = &response["result"];

    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["project"], "amotif");
    assert_eq!(result["structuredContent"]["session_count"], 2);
    let sessions = result["structuredContent"]["sessions"].as_array().unwrap();
    assert_eq!(sessions[0]["title"], "beta");
    assert_eq!(sessions[1]["title"], "alpha");
    assert_eq!(sessions[0]["updated_at"], "2026-01-01T00:00:20Z");
    // O texto repete o resultado estruturado para clientes antigos.
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("\"beta\"")
    );

    let limited = call(&server, PROJECT_CONTEXT, json!({ "limit": 1 })).await;
    let sessions = limited["result"]["structuredContent"]["sessions"]
        .as_array()
        .unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(limited["result"]["structuredContent"]["session_count"], 2);

    // `arguments` ausente ou nulo equivale a `{}`.
    let omitted = request(&server, "tools/call", json!({ "name": PROJECT_CONTEXT })).await;
    assert_eq!(omitted["result"]["isError"], false);
    let null = call(&server, PROJECT_CONTEXT, Value::Null).await;
    assert_eq!(null["result"]["isError"], false);
}

#[tokio::test]
async fn agent_session_status_returns_messages_and_agents() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let response = call(
        &server,
        AGENT_SESSION_STATUS,
        json!({ "session_id": Uuid::from_u128(1) }),
    )
    .await;
    let content = &response["result"]["structuredContent"];

    assert_eq!(content["session"]["id"], Uuid::from_u128(1).to_string());
    assert_eq!(content["session"]["state"], "active");
    assert_eq!(content["message_count"], 1);
    let agents = content["agents"].as_array().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0]["provider_id"], "claude-code");
    assert_eq!(agents[0]["provider_session_id"], "p-1");
}

#[tokio::test]
async fn agent_session_status_for_an_unknown_session_is_a_tool_error() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let response = call(
        &server,
        AGENT_SESSION_STATUS,
        json!({ "session_id": Uuid::from_u128(99) }),
    )
    .await;

    assert!(response.get("error").is_none());
    assert_eq!(response["result"]["isError"], true);
    assert!(
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("não encontrado")
    );
}

#[tokio::test]
async fn notifications_and_unknown_methods_follow_json_rpc() {
    let server = server(fixture().await, &BUILTIN_TOOLS);

    let notification = server
        .handle(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
        .await;
    assert!(notification.is_none());

    let ping = request(&server, "ping", json!({})).await;
    assert_eq!(ping["result"], json!({}));

    let unknown = request(&server, "resources/list", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);

    let bad_version = server
        .handle(json!({ "jsonrpc": "1.0", "id": 3, "method": "ping" }))
        .await
        .unwrap();
    assert_eq!(bad_version["error"]["code"], -32600);

    let missing_method = server
        .handle(json!({ "jsonrpc": "2.0", "id": 4 }))
        .await
        .unwrap();
    assert_eq!(missing_method["error"]["code"], -32600);
}

#[tokio::test]
async fn stdio_transport_answers_one_line_per_message() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let input = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "isto não é json\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
    );

    let (writer, mut output) = tokio::io::duplex(64 * 1024);
    server
        .serve(input.as_bytes(), writer)
        .await
        .expect("transporte stdio");

    let mut text = String::new();
    output.read_to_string(&mut text).await.unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines.len(),
        3,
        "notificação não deve gerar resposta: {text}"
    );

    let first: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(first["id"], 1);
    assert_eq!(first["result"]["serverInfo"]["name"], "ultron-mcp");

    let second: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(second["id"], Value::Null);
    assert_eq!(second["error"]["code"], -32700);

    let third: Value = serde_json::from_str(lines[2]).unwrap();
    assert_eq!(third["id"], 2);
    assert_eq!(third["result"]["tools"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn oversized_messages_close_the_transport() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let mut input = vec![b' '; (1 << 20) + 1];
    input.push(b'\n');

    let (writer, mut output) = tokio::io::duplex(2 << 20);
    server.serve(&input[..], writer).await.expect("transporte");
    let mut text = String::new();
    output.read_to_string(&mut text).await.unwrap();

    let response: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(response["id"], Value::Null);
    assert_eq!(response["error"]["code"], -32600);
}

#[tokio::test]
async fn tool_schemas_match_the_snapshot() {
    let server = server(fixture().await, &BUILTIN_TOOLS);
    let schemas: Vec<Value> = server.tools().iter().map(ToolSpec::to_json).collect();
    insta::assert_json_snapshot!(schemas);
}
