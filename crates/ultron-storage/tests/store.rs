#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::json;
use ultron_events::{Event, EventSource};
use ultron_storage::{SessionRecord, Store};
use uuid::Uuid;

fn t(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::seconds(seconds)
}

fn event(n: u128, correlation: u128, at: DateTime<Utc>) -> Event {
    Event::new(
        Uuid::from_u128(n),
        "session.updated",
        at,
        Uuid::from_u128(correlation),
        EventSource::Core,
        json!({ "n": n as u64 }),
    )
}

fn session(n: u128, created: i64) -> SessionRecord {
    SessionRecord {
        id: Uuid::from_u128(n),
        title: format!("sessão {n}"),
        state: "created".into(),
        created_at: t(created),
        updated_at: t(created),
    }
}

#[tokio::test]
async fn file_database_uses_wal() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("ultron.db")).await.unwrap();
    assert_eq!(store.journal_mode().await.unwrap(), "wal");
}

#[tokio::test]
async fn session_round_trip_and_update() {
    let store = Store::open_in_memory().await.unwrap();
    let mut s = session(1, 0);
    store.save_session(s.clone(), None).await.unwrap();
    assert_eq!(store.get_session(s.id).await.unwrap(), Some(s.clone()));

    s.state = "active".into();
    s.updated_at = t(10);
    store.save_session(s.clone(), None).await.unwrap();
    assert_eq!(store.get_session(s.id).await.unwrap(), Some(s));
    assert_eq!(store.list_sessions().await.unwrap().len(), 1);
}

#[tokio::test]
async fn unknown_session_is_none() {
    let store = Store::open_in_memory().await.unwrap();
    assert_eq!(store.get_session(Uuid::from_u128(9)).await.unwrap(), None);
}

#[tokio::test]
async fn sessions_are_listed_in_creation_order() {
    let store = Store::open_in_memory().await.unwrap();
    for (n, created) in [(1, 30), (2, 10), (3, 20)] {
        store.save_session(session(n, created), None).await.unwrap();
    }
    let ids: Vec<_> = store
        .list_sessions()
        .await
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(
        ids,
        vec![Uuid::from_u128(2), Uuid::from_u128(3), Uuid::from_u128(1)]
    );
}

#[tokio::test]
async fn session_and_event_are_saved_together() {
    let store = Store::open_in_memory().await.unwrap();
    let s = session(1, 0);
    store
        .save_session(s.clone(), Some(event(10, 1, t(0))))
        .await
        .unwrap();
    let events = store.list_events_by_correlation(s.id).await.unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event.event_id, Uuid::from_u128(10));
}

#[tokio::test]
async fn event_round_trip_preserves_every_field() {
    let store = Store::open_in_memory().await.unwrap();
    let parent = event(1, 7, t(0));
    let child = parent.caused(
        Uuid::from_u128(2),
        "session.started",
        t(1),
        EventSource::Provider {
            id: "claude-code".into(),
        },
        json!({ "nested": { "ok": true } }),
    );
    store.append_event(parent.clone()).await.unwrap();
    store.append_event(child.clone()).await.unwrap();

    let stored: Vec<_> = store
        .list_events()
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event)
        .collect();
    assert_eq!(stored, vec![parent, child]);
}

#[tokio::test]
async fn events_are_ordered_by_sequence_not_timestamp() {
    let store = Store::open_in_memory().await.unwrap();
    // Timestamps fora de ordem: a sequência de gravação é que vale.
    store.append_event(event(1, 1, t(50))).await.unwrap();
    store.append_event(event(2, 1, t(10))).await.unwrap();
    store.append_event(event(3, 1, t(30))).await.unwrap();

    let stored = store.list_events().await.unwrap();
    let ids: Vec<_> = stored.iter().map(|e| e.event.event_id).collect();
    assert_eq!(
        ids,
        vec![Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)]
    );
    assert!(stored.windows(2).all(|w| w[0].sequence < w[1].sequence));
}

#[tokio::test]
async fn duplicate_event_is_stored_once() {
    let store = Store::open_in_memory().await.unwrap();
    let first = store.append_event(event(1, 1, t(0))).await.unwrap();
    store.append_event(event(2, 1, t(1))).await.unwrap();
    let again = store.append_event(event(1, 1, t(0))).await.unwrap();
    assert_eq!(first, again);
    assert_eq!(store.list_events().await.unwrap().len(), 2);
}

#[tokio::test]
async fn events_are_filtered_by_correlation() {
    let store = Store::open_in_memory().await.unwrap();
    store.append_event(event(1, 100, t(0))).await.unwrap();
    store.append_event(event(2, 200, t(1))).await.unwrap();
    store.append_event(event(3, 100, t(2))).await.unwrap();
    let ids: Vec<_> = store
        .list_events_by_correlation(Uuid::from_u128(100))
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event.event_id)
        .collect();
    assert_eq!(ids, vec![Uuid::from_u128(1), Uuid::from_u128(3)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn hundred_parallel_writers_produce_hundred_rows() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("ultron.db")).await.unwrap();

    let tasks: Vec<_> = (1..=100u128)
        .map(|n| {
            let store = store.clone();
            tokio::spawn(async move { store.append_event(event(n, n, t(0))).await })
        })
        .collect();
    for task in tasks {
        task.await.unwrap().expect("escrita falhou (SQLITE_BUSY?)");
    }
    assert_eq!(store.list_events().await.unwrap().len(), 100);
}

#[tokio::test]
async fn data_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ultron.db");
    {
        let store = Store::open(&path).await.unwrap();
        store
            .save_session(session(1, 0), Some(event(1, 1, t(0))))
            .await
            .unwrap();
    }
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.list_sessions().await.unwrap(), vec![session(1, 0)]);
    assert_eq!(store.list_events().await.unwrap().len(), 1);
}

#[tokio::test]
async fn backup_restores_identical_data() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("ultron.db")).await.unwrap();
    for n in 1..=5 {
        store
            .save_session(session(n, n as i64), Some(event(n, n, t(n as i64))))
            .await
            .unwrap();
    }

    let backup = dir.path().join("backup.db");
    store.backup_to(&backup).await.unwrap();
    let restored = Store::open(&backup).await.unwrap();

    assert_eq!(
        restored.list_sessions().await.unwrap(),
        store.list_sessions().await.unwrap()
    );
    assert_eq!(
        restored.list_events().await.unwrap(),
        store.list_events().await.unwrap()
    );
}
