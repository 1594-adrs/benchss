use std::pin::Pin;

use crate::tools::Turn;

/// Why a player could not finish its turn; the message goes to the record.
#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct PlayerError {
    /// What happened.
    pub message: String,
    /// Whether something outside the player failed, so the turn may be tried again.
    pub technical: bool,
}

impl PlayerError {
    /// The player's own failure, such as resigning: always a forfeit.
    pub fn new(message: impl Into<String>) -> PlayerError {
        PlayerError {
            message: message.into(),
            technical: false,
        }
    }

    /// A lost connection, a rejected key or a dead process: pauses a match that has a
    /// [`Retrier`](crate::Retrier).
    pub fn technical(message: impl Into<String>) -> PlayerError {
        PlayerError {
            message: message.into(),
            technical: true,
        }
    }
}

/// Anything that can take a turn: a human, a model or an engine.
pub trait Player: Send {
    /// The name shown in the record.
    fn name(&self) -> &str;

    /// Plays one turn through `turn` and returns right after moving.
    ///
    /// Never block the thread: wait only with `.await`. The future is dropped, not resumed, when
    /// the turn time runs out or the match is stopped. After a technical error it may be called
    /// again for the same position. The player itself is dropped when the match
    /// ends and frees its resources then.
    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>>;
}
