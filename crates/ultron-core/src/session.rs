//! Máquina de estados das sessões.
//!
//! | De            | start  | interrupt   | resume | complete  | fail   |
//! |---------------|--------|-------------|--------|-----------|--------|
//! | `Created`     | Active | -           | -      | Completed | -      |
//! | `Active`      | -      | Interrupted | -      | Completed | Failed |
//! | `Interrupted` | -      | -           | Active | Completed | Failed |
//! | `Completed`   | -      | -           | -      | -         | -      |
//! | `Failed`      | -      | -           | -      | -         | -      |
//!
//! `Completed` e `Failed` são terminais. A mesma tabela está nos testes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Created,
    Active,
    Interrupted,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionCommand {
    Start,
    Interrupt,
    Resume,
    Complete,
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("transição inválida: {command:?} a partir de {from:?}")]
pub struct InvalidTransition {
    pub from: SessionState,
    pub command: SessionCommand,
}

impl SessionState {
    pub const ALL: [SessionState; 5] = [
        SessionState::Created,
        SessionState::Active,
        SessionState::Interrupted,
        SessionState::Completed,
        SessionState::Failed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SessionState::Created => "created",
            SessionState::Active => "active",
            SessionState::Interrupted => "interrupted",
            SessionState::Completed => "completed",
            SessionState::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == text)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, SessionState::Completed | SessionState::Failed)
    }

    /// Aplica o comando. Transições inválidas são rejeitadas sem efeito.
    pub fn apply(self, command: SessionCommand) -> Result<SessionState, InvalidTransition> {
        use SessionCommand as C;
        use SessionState as S;
        match (self, command) {
            (S::Created, C::Start) => Ok(S::Active),
            (S::Active, C::Interrupt) => Ok(S::Interrupted),
            (S::Interrupted, C::Resume) => Ok(S::Active),
            (S::Created | S::Active | S::Interrupted, C::Complete) => Ok(S::Completed),
            (S::Active | S::Interrupted, C::Fail) => Ok(S::Failed),
            (from, command) => Err(InvalidTransition { from, command }),
        }
    }
}

impl SessionCommand {
    pub const ALL: [SessionCommand; 5] = [
        SessionCommand::Start,
        SessionCommand::Interrupt,
        SessionCommand::Resume,
        SessionCommand::Complete,
        SessionCommand::Fail,
    ];

    /// Tipo do evento emitido quando o comando é aplicado.
    pub fn event_type(self) -> &'static str {
        use ultron_events::types;
        match self {
            SessionCommand::Start => types::SESSION_STARTED,
            SessionCommand::Interrupt | SessionCommand::Resume => types::SESSION_UPDATED,
            SessionCommand::Complete => types::SESSION_COMPLETED,
            SessionCommand::Fail => types::SESSION_FAILED,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: Uuid,
    pub title: String,
    pub state: SessionState,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::SessionCommand::*;
    use super::SessionState::*;
    use super::*;
    use proptest::prelude::*;

    /// Tabela de decisão completa: (estado, comando) -> resultado esperado.
    /// Qualquer mudança aqui aparece no diff do PR.
    const TABLE: &[(SessionState, SessionCommand, Option<SessionState>)] = &[
        (Created, Start, Some(Active)),
        (Created, Interrupt, None),
        (Created, Resume, None),
        (Created, Complete, Some(Completed)),
        (Created, Fail, None),
        (Active, Start, None),
        (Active, Interrupt, Some(Interrupted)),
        (Active, Resume, None),
        (Active, Complete, Some(Completed)),
        (Active, Fail, Some(Failed)),
        (Interrupted, Start, None),
        (Interrupted, Interrupt, None),
        (Interrupted, Resume, Some(Active)),
        (Interrupted, Complete, Some(Completed)),
        (Interrupted, Fail, Some(Failed)),
        (Completed, Start, None),
        (Completed, Interrupt, None),
        (Completed, Resume, None),
        (Completed, Complete, None),
        (Completed, Fail, None),
        (Failed, Start, None),
        (Failed, Interrupt, None),
        (Failed, Resume, None),
        (Failed, Complete, None),
        (Failed, Fail, None),
    ];

    #[test]
    fn decision_table_covers_every_pair() {
        assert_eq!(
            TABLE.len(),
            SessionState::ALL.len() * SessionCommand::ALL.len()
        );
    }

    #[test]
    fn transitions_match_decision_table() {
        for &(from, command, expected) in TABLE {
            let got = from.apply(command).ok();
            assert_eq!(got, expected, "{from:?} + {command:?}");
        }
    }

    #[test]
    fn invalid_transition_reports_state_and_command() {
        assert_eq!(
            Completed.apply(Start),
            Err(InvalidTransition {
                from: Completed,
                command: Start
            })
        );
    }

    #[test]
    fn state_text_round_trips() {
        for state in SessionState::ALL {
            assert_eq!(SessionState::parse(state.as_str()), Some(state));
        }
        assert_eq!(SessionState::parse("bogus"), None);
    }

    #[test]
    fn event_types_follow_spec_names() {
        assert_eq!(Start.event_type(), "session.started");
        assert_eq!(Interrupt.event_type(), "session.updated");
        assert_eq!(Resume.event_type(), "session.updated");
        assert_eq!(Complete.event_type(), "session.completed");
        assert_eq!(Fail.event_type(), "session.failed");
    }

    fn command() -> impl Strategy<Value = SessionCommand> {
        prop::sample::select(SessionCommand::ALL.to_vec())
    }

    proptest! {
        /// Para qualquer sequência de comandos: rejeições não mudam o estado,
        /// estados terminais são absorventes e o resultado é determinístico.
        #[test]
        fn random_command_sequences_keep_invariants(
            commands in prop::collection::vec(command(), 0..64)
        ) {
            let mut state = Created;
            let mut replay = Created;
            for command in commands {
                let before = state;
                match state.apply(command) {
                    Ok(next) => {
                        prop_assert!(!before.is_terminal(), "saiu de estado terminal");
                        state = next;
                    }
                    Err(err) => {
                        prop_assert_eq!(err.from, before);
                        prop_assert_eq!(state, before);
                    }
                }
                replay = replay.apply(command).unwrap_or(replay);
                prop_assert_eq!(state, replay);
            }
        }
    }
}
