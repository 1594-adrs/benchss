use benchss_rules::{Color, Game, Outcome, Position};
use tokio::sync::{broadcast, watch};
use tokio::time::timeout;

use crate::event::{Event, ForfeitReason, MatchRecord, MatchResult, Recorder};
use crate::player::Player;
use crate::tools::{Limits, Turn};

const EVENT_CAPACITY: usize = 1024;

/// A player and its own limits.
pub struct Seat {
    /// The player.
    pub player: Box<dyn Player>,
    /// Its per-turn limits.
    pub limits: Limits,
}

/// Stops a match from outside, even while a player is thinking.
#[derive(Clone, Debug)]
pub struct Stopper(watch::Sender<bool>);

impl Stopper {
    /// Ends the match with `MatchResult::Stopped`; does nothing once it has ended.
    pub fn stop(&self) {
        self.0.send_replace(true);
    }
}

/// A match between two players, ready to run.
pub struct Match {
    game: Game,
    white: Seat,
    black: Seat,
    recorder: Recorder,
    stop: watch::Sender<bool>,
}

impl Match {
    /// A match from `start`.
    pub fn new(start: Position, white: Seat, black: Seat) -> Match {
        Match {
            game: Game::new(start),
            white,
            black,
            recorder: Recorder::new(EVENT_CAPACITY),
            stop: watch::Sender::new(false),
        }
    }

    /// The live event stream. Subscribe before `run`; a receiver that falls more than 1024 events
    /// behind loses the oldest ones and resynchronizes with the FEN of the next `Moved`.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.recorder.sender.subscribe()
    }

    /// A handle to stop the match.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.stop.clone())
    }

    /// Plays the match to its end and returns the full record.
    pub async fn run(mut self) -> MatchRecord {
        let rules = self.game.position().rules();
        self.recorder.emit(Event::Started {
            variant: rules.name().to_owned(),
            variant_json: rules.to_json(),
            start_fen: self.game.start().to_fen(),
            white: self.white.player.name().to_owned(),
            black: self.black.player.name().to_owned(),
        });
        let result = self.play().await;
        self.recorder.emit(Event::Ended { result });
        MatchRecord {
            events: self.recorder.events,
        }
    }

    async fn play(&mut self) -> MatchResult {
        let mut stop = self.stop.subscribe();
        loop {
            if *stop.borrow() {
                return MatchResult::Stopped;
            }
            if let Some(outcome) = self.game.outcome() {
                return rules_result(outcome);
            }
            let color = self.game.position().side_to_move();
            self.recorder.emit(Event::TurnStarted {
                color,
                ply: self.game.moves().len() as u32,
            });
            let seat = match color {
                Color::White => &mut self.white,
                Color::Black => &mut self.black,
            };
            let mut turn = Turn::new(&mut self.game, seat.limits, &mut self.recorder);
            let taken = {
                let take_turn = seat.player.take_turn(&mut turn);
                let limited = async {
                    match seat.limits.turn_time {
                        Some(time) => timeout(time, take_turn).await.ok(),
                        None => Some(take_turn.await),
                    }
                };
                tokio::select! {
                    biased;
                    _ = async { stop.wait_for(|&stopped| stopped).await.is_ok() } => {
                        return MatchResult::Stopped;
                    }
                    taken = limited => taken,
                }
            };
            if *stop.borrow() {
                return MatchResult::Stopped;
            }
            if turn.moved() {
                if let Some(Err(error)) = taken {
                    turn.say(&error.0);
                }
                continue;
            }
            let reason = if turn.out_of_calls() {
                ForfeitReason::ToolCalls
            } else {
                match taken {
                    None => ForfeitReason::Timeout,
                    Some(Err(error)) => ForfeitReason::PlayerError(error.0),
                    Some(Ok(())) => ForfeitReason::NoMove,
                }
            };
            return MatchResult::Forfeit {
                loser: color,
                reason,
            };
        }
    }
}

fn rules_result(outcome: Outcome) -> MatchResult {
    let (outcome, winner) = match outcome {
        Outcome::Checkmate { winner } => ("checkmate", Some(winner)),
        Outcome::Stalemate => ("stalemate", None),
        Outcome::InsufficientMaterial => ("insufficient material", None),
        Outcome::Repetition => ("repetition", None),
        Outcome::FiftyMoves => ("fifty moves", None),
    };
    MatchResult::Rules {
        outcome: outcome.to_owned(),
        winner,
    }
}
