//! Portas de tempo e identidade. O Core nunca chama `Utc::now()` ou
//! `Uuid::now_v7()` diretamente: usa estas traits (TDD.md, seção 3).

use std::sync::Arc;

use chrono::{DateTime, Utc};
use uuid::Uuid;

pub trait Clock: Send + Sync + std::fmt::Debug {
    fn now(&self) -> DateTime<Utc>;
}

pub trait Ids: Send + Sync + std::fmt::Debug {
    fn new_id(&self) -> Uuid;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// UUID v7: ordenável pelo tempo de criação.
#[derive(Debug, Default, Clone, Copy)]
pub struct UuidV7Ids;

impl Ids for UuidV7Ids {
    fn new_id(&self) -> Uuid {
        Uuid::now_v7()
    }
}

/// Conjunto de portas injetadas no Core.
#[derive(Debug, Clone)]
pub struct Ports {
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn Ids>,
}

impl Default for Ports {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock),
            ids: Arc::new(UuidV7Ids),
        }
    }
}
