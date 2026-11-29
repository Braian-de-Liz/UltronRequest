use std::sync::Arc;

use tokio::sync::broadcast;

use crate::Event;

/// Erro ao receber do bus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecvError {
    /// O assinante ficou para trás e perdeu `n` eventos. A próxima leitura
    /// continua a partir do evento mais antigo ainda disponível.
    Lagged(u64),
    /// O bus foi encerrado.
    Closed,
}

/// Event Bus em memória. Publicar nunca bloqueia: um assinante lento perde
/// eventos (e é avisado com `Lagged`) em vez de travar o produtor.
/// Eventos que precisam sobreviver são persistidos pelo Store, não pelo bus.
#[derive(Debug, Clone)]
pub struct EventBus {
    tx: broadcast::Sender<Arc<Event>>,
}

impl EventBus {
    pub fn new(capacity: usize) -> Self {
        let (tx, _) = broadcast::channel(capacity.max(1));
        Self { tx }
    }

    /// Publica o evento e retorna quantos assinantes o receberam.
    pub fn publish(&self, event: Event) -> usize {
        // Sem assinantes, `send` retorna erro; isso não é falha do bus.
        self.tx.send(Arc::new(event)).unwrap_or(0)
    }

    /// Assina todos os eventos.
    pub fn subscribe(&self) -> Subscriber {
        Subscriber {
            rx: self.tx.subscribe(),
            topic: None,
        }
    }

    /// Assina eventos cujo `event_type` começa com `prefix` (ex.: `"session."`).
    pub fn subscribe_topic(&self, prefix: impl Into<String>) -> Subscriber {
        Subscriber {
            rx: self.tx.subscribe(),
            topic: Some(prefix.into()),
        }
    }
}

#[derive(Debug)]
pub struct Subscriber {
    rx: broadcast::Receiver<Arc<Event>>,
    topic: Option<String>,
}

impl Subscriber {
    pub async fn recv(&mut self) -> Result<Arc<Event>, RecvError> {
        loop {
            match self.rx.recv().await {
                Ok(event) if self.accepts(&event) => return Ok(event),
                Ok(_) => continue,
                Err(broadcast::error::RecvError::Lagged(n)) => return Err(RecvError::Lagged(n)),
                Err(broadcast::error::RecvError::Closed) => return Err(RecvError::Closed),
            }
        }
    }

    fn accepts(&self, event: &Event) -> bool {
        self.topic
            .as_deref()
            .is_none_or(|prefix| event.event_type.starts_with(prefix))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventSource, UltronEvent};
    use chrono::{TimeZone, Utc};
    use serde_json::json;
    use std::time::Duration;
    use uuid::Uuid;

    fn event(n: u128, event_type: &str) -> Event {
        UltronEvent::new(
            Uuid::from_u128(n),
            event_type,
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
            Uuid::from_u128(1),
            EventSource::Core,
            json!({ "n": n as u64 }),
        )
    }

    #[tokio::test]
    async fn subscriber_receives_published_events_in_order() {
        let bus = EventBus::new(16);
        let mut sub = bus.subscribe();
        for n in 1..=3 {
            bus.publish(event(n, "session.created"));
        }
        for n in 1..=3 {
            assert_eq!(sub.recv().await.unwrap().event_id, Uuid::from_u128(n));
        }
    }

    #[tokio::test]
    async fn publish_without_subscribers_does_not_fail() {
        let bus = EventBus::new(4);
        assert_eq!(bus.publish(event(1, "system.started")), 0);
    }

    #[tokio::test]
    async fn slow_subscriber_does_not_block_producer() {
        let bus = EventBus::new(8);
        let mut slow = bus.subscribe();
        let mut fast = bus.subscribe_topic("task.");

        // O produtor publica muito mais que a capacidade sem que ninguém leia.
        // Se publish bloqueasse, o timeout estouraria.
        tokio::time::timeout(Duration::from_secs(1), async {
            for n in 1..=1000 {
                bus.publish(event(n, "session.updated"));
            }
            bus.publish(event(1001, "task.created"));
        })
        .await
        .expect("publish bloqueou");

        // O lento é avisado de que perdeu eventos e continua funcionando.
        assert!(matches!(slow.recv().await, Err(RecvError::Lagged(_))));
        assert!(slow.recv().await.is_ok());

        // O assinante de tópico também perdeu eventos de outro tópico, mas
        // recebe o evento do seu tópico depois de ser avisado.
        let first = fast.recv().await;
        let got = match first {
            Err(RecvError::Lagged(_)) => fast.recv().await.unwrap(),
            other => other.unwrap(),
        };
        assert_eq!(got.event_type, "task.created");
    }

    #[tokio::test]
    async fn topic_subscriber_receives_only_its_topic_in_order() {
        let bus = EventBus::new(64);
        let mut sessions = bus.subscribe_topic("session.");
        bus.publish(event(1, "session.created"));
        bus.publish(event(2, "task.created"));
        bus.publish(event(3, "session.started"));
        bus.publish(event(4, "task.started"));
        bus.publish(event(5, "session.completed"));
        drop(bus);

        let mut ids = Vec::new();
        while let Ok(e) = sessions.recv().await {
            ids.push(e.event_id);
        }
        assert_eq!(
            ids,
            vec![Uuid::from_u128(1), Uuid::from_u128(3), Uuid::from_u128(5)]
        );
    }

    #[tokio::test]
    async fn dropped_subscriber_does_not_affect_others() {
        let bus = EventBus::new(8);
        let gone = bus.subscribe();
        let mut alive = bus.subscribe();
        drop(gone);
        assert_eq!(bus.publish(event(1, "system.started")), 1);
        assert_eq!(alive.recv().await.unwrap().event_id, Uuid::from_u128(1));
    }

    #[tokio::test]
    async fn panicking_consumer_does_not_bring_down_bus() {
        let bus = EventBus::new(8);
        let mut crashing = bus.subscribe();
        let mut alive = bus.subscribe();

        let handle = tokio::spawn(async move {
            let _ = crashing.recv().await;
            panic!("consumidor falhou");
        });

        bus.publish(event(1, "system.started"));
        assert!(handle.await.unwrap_err().is_panic());

        bus.publish(event(2, "system.stopped"));
        assert_eq!(alive.recv().await.unwrap().event_id, Uuid::from_u128(1));
        assert_eq!(alive.recv().await.unwrap().event_id, Uuid::from_u128(2));
    }

    #[tokio::test]
    async fn recv_returns_closed_after_bus_is_dropped() {
        let bus = EventBus::new(4);
        let mut sub = bus.subscribe();
        drop(bus);
        assert_eq!(sub.recv().await.unwrap_err(), RecvError::Closed);
    }
}
