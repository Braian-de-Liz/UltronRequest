#![allow(clippy::unwrap_used, clippy::expect_used)]

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde_json::json;
use ultron_events::{Event, EventSource};
use ultron_storage::{AgentSessionRecord, MessageRecord, SessionRecord, Store};
use uuid::Uuid;

fn t(seconds: i64) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::seconds(seconds)
}

async fn store_with_session(id: u128) -> Store {
    let store = Store::open_in_memory().await.unwrap();
    store
        .save_session(
            SessionRecord {
                id: Uuid::from_u128(id),
                title: "s".into(),
                state: "active".into(),
                created_at: t(0),
                updated_at: t(0),
            },
            None,
        )
        .await
        .unwrap();
    store
}

fn message(n: u128, session: u128, role: &str, at: i64) -> MessageRecord {
    MessageRecord {
        id: Uuid::from_u128(n),
        session_id: Uuid::from_u128(session),
        role: role.into(),
        content: format!("mensagem {n}"),
        created_at: t(at),
    }
}

fn event(n: u128, session: u128) -> Event {
    Event::new(
        Uuid::from_u128(n),
        "message.created",
        t(0),
        Uuid::from_u128(session),
        EventSource::Core,
        json!({}),
    )
}

#[tokio::test]
async fn messages_are_listed_per_session_in_order() {
    let store = store_with_session(1).await;
    store
        .save_session(
            SessionRecord {
                id: Uuid::from_u128(2),
                title: "outra".into(),
                state: "active".into(),
                created_at: t(0),
                updated_at: t(0),
            },
            None,
        )
        .await
        .unwrap();

    store
        .append_message(message(10, 1, "user", 1), vec![])
        .await
        .unwrap();
    store
        .append_message(message(11, 2, "user", 2), vec![])
        .await
        .unwrap();
    store
        .append_message(message(12, 1, "assistant", 3), vec![])
        .await
        .unwrap();

    let got = store.list_messages(Uuid::from_u128(1)).await.unwrap();
    assert_eq!(
        got,
        vec![message(10, 1, "user", 1), message(12, 1, "assistant", 3)]
    );
}

#[tokio::test]
async fn message_and_its_events_are_saved_together() {
    let store = store_with_session(1).await;
    store
        .append_message(message(10, 1, "user", 1), vec![event(20, 1), event(21, 1)])
        .await
        .unwrap();
    assert_eq!(store.list_events().await.unwrap().len(), 2);
}

#[tokio::test]
async fn message_for_unknown_session_is_rejected_atomically() {
    let store = Store::open_in_memory().await.unwrap();
    let result = store
        .append_message(message(10, 99, "user", 1), vec![event(20, 99)])
        .await;
    assert!(result.is_err(), "chave estrangeira deveria rejeitar");
    // O evento da mesma transação também não foi gravado.
    assert!(store.list_events().await.unwrap().is_empty());
}

#[tokio::test]
async fn agent_sessions_are_listed_and_messages_counted() {
    let store = store_with_session(1).await;
    for provider in ["zeta", "alpha"] {
        store
            .save_agent_session(AgentSessionRecord {
                session_id: Uuid::from_u128(1),
                provider_id: provider.into(),
                provider_session_id: format!("{provider}-1"),
                created_at: t(0),
                updated_at: t(0),
            })
            .await
            .unwrap();
    }
    store
        .append_message(message(10, 1, "user", 1), vec![])
        .await
        .unwrap();
    store
        .append_message(message(11, 1, "assistant", 2), vec![])
        .await
        .unwrap();

    let listed = store.list_agent_sessions(Uuid::from_u128(1)).await.unwrap();
    let providers: Vec<_> = listed.iter().map(|r| r.provider_id.as_str()).collect();
    assert_eq!(providers, vec!["alpha", "zeta"]);
    assert_eq!(store.count_messages(Uuid::from_u128(1)).await.unwrap(), 2);
    assert!(
        store
            .list_agent_sessions(Uuid::from_u128(99))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.count_messages(Uuid::from_u128(99)).await.unwrap(), 0);
}

#[tokio::test]
async fn agent_session_is_upserted_and_read_back() {
    let store = store_with_session(1).await;
    let mut record = AgentSessionRecord {
        session_id: Uuid::from_u128(1),
        provider_id: "scripted".into(),
        provider_session_id: "p-1".into(),
        created_at: t(0),
        updated_at: t(0),
    };
    store.save_agent_session(record.clone()).await.unwrap();
    assert_eq!(
        store
            .get_agent_session(Uuid::from_u128(1), "scripted")
            .await
            .unwrap(),
        Some(record.clone())
    );

    record.provider_session_id = "p-2".into();
    record.updated_at = t(5);
    store.save_agent_session(record.clone()).await.unwrap();
    assert_eq!(
        store
            .get_agent_session(Uuid::from_u128(1), "scripted")
            .await
            .unwrap(),
        Some(record)
    );
    assert_eq!(
        store
            .get_agent_session(Uuid::from_u128(1), "outro")
            .await
            .unwrap(),
        None
    );
}
