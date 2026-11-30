//! Máquina de estados do Push-to-Talk (TDD.md, Fase 8).

use serde::{Deserialize, Serialize};

use crate::error::VoiceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PttState {
    Idle,
    Recording,
    Transcribing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PttEvent {
    Press,
    Release,
    TranscriptionFinished,
    Cancel,
}

#[derive(Debug, Clone)]
pub struct PushToTalk {
    state: PttState,
}

impl Default for PushToTalk {
    fn default() -> Self {
        Self::new()
    }
}

impl PushToTalk {
    pub fn new() -> Self {
        Self {
            state: PttState::Idle,
        }
    }

    pub fn state(&self) -> PttState {
        self.state
    }

    pub fn apply(&mut self, event: PttEvent) -> Result<PttState, VoiceError> {
        let next = match (self.state, event) {
            (PttState::Idle, PttEvent::Press) => PttState::Recording,
            (PttState::Recording, PttEvent::Release) => PttState::Transcribing,
            (PttState::Transcribing, PttEvent::TranscriptionFinished) => PttState::Idle,
            (PttState::Recording | PttState::Transcribing, PttEvent::Cancel) => PttState::Idle,
            (from, event) => return Err(VoiceError::InvalidPttTransition { from, event }),
        };
        self.state = next;
        Ok(next)
    }
}
