use std::pin::Pin;

use benchss_arena::{Player, PlayerError, Turn};

/// A player under the name the user gave it.
pub struct NamedPlayer {
    pub name: String,
    pub player: Box<dyn Player>,
}

impl Player for NamedPlayer {
    fn name(&self) -> &str {
        &self.name
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        self.player.take_turn(turn)
    }
}
