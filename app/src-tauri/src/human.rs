use std::pin::Pin;

use benchss_arena::{Player, PlayerError, Turn};
use tokio::sync::mpsc;

use crate::session::Message;

pub enum HumanInput {
    Move(String),
    Resign,
}

pub struct HumanPlayer {
    asks: mpsc::UnboundedSender<Message>,
    inputs: mpsc::UnboundedReceiver<HumanInput>,
}

impl HumanPlayer {
    pub fn new(
        asks: mpsc::UnboundedSender<Message>,
    ) -> (HumanPlayer, mpsc::UnboundedSender<HumanInput>) {
        let (sender, inputs) = mpsc::unbounded_channel();
        (HumanPlayer { asks, inputs }, sender)
    }

    async fn play(&mut self, turn: &mut Turn<'_>) -> Result<(), PlayerError> {
        // Clicks left over from the previous turn must not play this one.
        while let Ok(input) = self.inputs.try_recv() {
            if let HumanInput::Resign = input {
                return Err(PlayerError("resigned".to_owned()));
            }
        }
        loop {
            let legal = turn.game().position().legal_moves();
            let _ = self.asks.send(Message::YourTurn {
                color: turn.color(),
                legal: legal.iter().map(ToString::to_string).collect(),
            });
            match self.inputs.recv().await {
                Some(HumanInput::Move(mv)) => {
                    if mv.parse().is_ok_and(|mv| turn.play(mv).is_ok()) {
                        return Ok(());
                    }
                }
                Some(HumanInput::Resign) | None => return Err(PlayerError("resigned".to_owned())),
            }
        }
    }
}

impl Player for HumanPlayer {
    fn name(&self) -> &str {
        "Human"
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        Box::pin(self.play(turn))
    }
}
