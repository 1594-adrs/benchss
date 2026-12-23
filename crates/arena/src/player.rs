use std::pin::Pin;

use crate::tools::Turn;

/// Why a player could not finish its turn, such as a lost connection; the message goes to the record.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PlayerError(pub String);

/// Anything that can take a turn: a human, a model or an engine.
pub trait Player: Send {
    /// The name shown in the record.
    fn name(&self) -> &str;

    /// Plays one turn through `turn` and returns right after moving.
    ///
    /// Never block the thread: wait only with `.await`. The future is dropped, not resumed, when
    /// the turn time runs out or the match is stopped. The player itself is dropped when the match
    /// ends and frees its resources then.
    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>>;
}
