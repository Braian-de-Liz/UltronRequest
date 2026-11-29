//! O binário `ultron-mcp` abre o SQLite e serve stdio de verdade.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use ultron_storage::{SessionRecord, Store};
use uuid::Uuid;

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + chrono::Duration::seconds(seconds)
}

async fn seed(path: &Path) {
    let store = Store::open(path).await.unwrap();
    store
        .save_session(
            SessionRecord {
                id: Uuid::from_u128(1),
                title: "alpha".into(),
                state: "active".into(),
                created_at: at(0),
                updated_at: at(0),
            },
            None,
        )
        .await
        .unwrap();
}

async fn tool_names(db: &Path, allow: Option<&str>) -> Vec<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ultron-mcp"));
    command
        .arg("--db")
        .arg(db)
        .arg("--project")
        .arg("amotif")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(allow) = allow {
        command.arg("--allow").arg(allow);
    }

    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin
        .write_all(
            concat!(
                "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\n",
                "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
                "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    stdin.flush().await.unwrap();

    let stdout = child.stdout.take().unwrap();
    let mut lines = BufReader::new(stdout).lines();
    let init: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], "ultron-mcp");
    let list: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();

    drop(stdin);
    let status = tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "o servidor deveria sair com sucesso");

    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn binary_serves_stdio_and_denies_tools_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ultron.db");
    seed(&db).await;

    assert_eq!(
        tool_names(&db, Some("project_context")).await,
        vec!["project_context"]
    );
    assert!(tool_names(&db, None).await.is_empty());
}
