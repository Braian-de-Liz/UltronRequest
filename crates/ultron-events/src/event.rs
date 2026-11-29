use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Origem de um evento.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum EventSource {
    System,
    Core,
    SessionManager,
    Provider { id: String },
    Ui,
}

/// Evento do Ultron. `correlation_id` é obrigatório por tipo: não existe
/// evento sem correlação (TDD.md, Fase 1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UltronEvent<T> {
    pub event_id: Uuid,
    pub event_type: String,
    pub timestamp: DateTime<Utc>,
    pub correlation_id: Uuid,
    pub causation_id: Option<Uuid>,
    pub source: EventSource,
    pub payload: T,
}

/// Evento com payload dinâmico, usado pelo bus e pela persistência.
pub type Event = UltronEvent<serde_json::Value>;

impl<T> UltronEvent<T> {
    pub fn new(
        event_id: Uuid,
        event_type: impl Into<String>,
        timestamp: DateTime<Utc>,
        correlation_id: Uuid,
        source: EventSource,
        payload: T,
    ) -> Self {
        Self {
            event_id,
            event_type: event_type.into(),
            timestamp,
            correlation_id,
            causation_id: None,
            source,
            payload,
        }
    }

    /// Cria um evento causado por `self`: herda a correlação e aponta a causa.
    pub fn caused<U>(
        &self,
        event_id: Uuid,
        event_type: impl Into<String>,
        timestamp: DateTime<Utc>,
        source: EventSource,
        payload: U,
    ) -> UltronEvent<U> {
        UltronEvent {
            event_id,
            event_type: event_type.into(),
            timestamp,
            correlation_id: self.correlation_id,
            causation_id: Some(self.event_id),
            source,
            payload,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use serde_json::json;

    fn ts() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()
    }

    fn sample() -> Event {
        Event::new(
            Uuid::from_u128(1),
            "session.created",
            ts(),
            Uuid::from_u128(100),
            EventSource::SessionManager,
            json!({ "title": "AMOTIF" }),
        )
    }

    #[test]
    fn serialization_is_stable() {
        insta::assert_json_snapshot!(sample(), @r#"
        {
          "event_id": "00000000-0000-0000-0000-000000000001",
          "event_type": "session.created",
          "timestamp": "2026-01-02T03:04:05Z",
          "correlation_id": "00000000-0000-0000-0000-000000000064",
          "causation_id": null,
          "source": {
            "kind": "session_manager"
          },
          "payload": {
            "title": "AMOTIF"
          }
        }
        "#);
    }

    #[test]
    fn provider_source_serializes_with_id() {
        let json = serde_json::to_value(EventSource::Provider {
            id: "claude-code".into(),
        })
        .unwrap();
        assert_eq!(json, json!({ "kind": "provider", "id": "claude-code" }));
    }

    #[test]
    fn round_trip_preserves_event() {
        let event = sample();
        let text = serde_json::to_string(&event).unwrap();
        let back: Event = serde_json::from_str(&text).unwrap();
        assert_eq!(back, event);
    }

    #[test]
    fn deserialization_without_correlation_id_fails() {
        let mut value = serde_json::to_value(sample()).unwrap();
        value.as_object_mut().unwrap().remove("correlation_id");
        assert!(serde_json::from_value::<Event>(value).is_err());
    }

    #[test]
    fn caused_event_inherits_correlation_and_points_to_cause() {
        let parent = sample();
        let child = parent.caused(
            Uuid::from_u128(2),
            "session.started",
            ts(),
            EventSource::Core,
            json!({}),
        );
        assert_eq!(child.correlation_id, parent.correlation_id);
        assert_eq!(child.causation_id, Some(parent.event_id));
        assert_eq!(child.event_type, "session.started");
    }
}
