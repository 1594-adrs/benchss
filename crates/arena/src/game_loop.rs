use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use benchss_rules::{Color, Game, Outcome, Position};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{Instant, sleep};

use crate::event::{Event, ForfeitReason, MatchRecord, MatchResult, RecordError, Recorder};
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

#[derive(Debug)]
enum Answer {
    Retry,
    Forfeit,
}

/// Decides how the pause after a technical failure ends.
#[derive(Clone, Debug)]
pub struct Retrier(mpsc::UnboundedSender<Answer>);

impl Retrier {
    /// Ends the pause with a new turn, with its full time and limits; does nothing outside a pause.
    pub fn retry(&self) {
        let _ = self.0.send(Answer::Retry);
    }

    /// Ends the pause and the match: the player that failed forfeits it with its error. Does
    /// nothing outside a pause.
    pub fn forfeit(&self) {
        let _ = self.0.send(Answer::Forfeit);
    }
}

/// A match between two players, ready to run.
pub struct Match {
    game: Game,
    white: Seat,
    black: Seat,
    recorder: Recorder,
    stop: watch::Sender<bool>,
    retries: Option<mpsc::UnboundedReceiver<Answer>>,
    resumed: bool,
}

impl Match {
    /// A match from `start`.
    pub fn new(start: Position, white: Seat, black: Seat) -> Match {
        Match::with_game(Game::new(start), white, black)
    }

    /// A stopped match, ready to go on from its last position. Its record keeps the old events.
    pub fn resume(mut record: MatchRecord, white: Seat, black: Seat) -> Result<Match, RecordError> {
        if !matches!(record.result(), None | Some(MatchResult::Stopped)) {
            return Err(RecordError::Finished);
        }
        let mut resumed = Match::with_game(record.game()?, white, black);
        record
            .events
            .retain(|event| !matches!(event, Event::Ended { .. }));
        resumed.recorder.events = record.events;
        resumed.resumed = true;
        Ok(resumed)
    }

    fn with_game(game: Game, white: Seat, black: Seat) -> Match {
        Match {
            game,
            white,
            black,
            recorder: Recorder::new(EVENT_CAPACITY),
            stop: watch::Sender::new(false),
            retries: None,
            resumed: false,
        }
    }

    /// Makes technical failures pause the match instead of ending it, and returns the handle to
    /// retry. Once every clone of the last handle is dropped, they end it again.
    pub fn retrier(&mut self) -> Retrier {
        let (sender, retries) = mpsc::unbounded_channel();
        self.retries = Some(retries);
        Retrier(sender)
    }

    /// The live event stream. Subscribe before `run`; a receiver that falls more than 1024 events
    /// behind loses the oldest ones and resynchronizes with the FEN of the next `Moved`.
    pub fn events(&self) -> broadcast::Receiver<Event> {
        self.recorder.sender.subscribe()
    }

    /// The record so far, new after every move. A slow reader misses old versions, never the last.
    pub fn records(&self) -> watch::Receiver<MatchRecord> {
        self.recorder.moves.subscribe()
    }

    /// A handle to stop the match.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.stop.clone())
    }

    /// Plays the match to its end and returns the full record.
    pub async fn run(mut self) -> MatchRecord {
        let white = self.white.player.name().to_owned();
        let black = self.black.player.name().to_owned();
        let rules = self.game.position().rules();
        self.recorder.emit(if self.resumed {
            Event::Resumed { white, black }
        } else {
            Event::Started {
                variant: rules.name().to_owned(),
                variant_json: rules.to_json(),
                start_fen: self.game.start().to_fen(),
                white,
                black,
            }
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
            let given_back = AtomicU64::new(0);
            let mut turn = Turn::new(&mut self.game, seat.limits, &mut self.recorder, &given_back);
            let taken = tokio::select! {
                biased;
                _ = async { stop.wait_for(|&stopped| stopped).await.is_ok() } => {
                    return MatchResult::Stopped;
                }
                taken = seat.player.take_turn(&mut turn) => Some(taken),
                () = turn_time_is_up(seat.limits.turn_time, &given_back) => None,
            };
            if *stop.borrow() {
                return MatchResult::Stopped;
            }
            if turn.moved() {
                if let Some(Err(error)) = taken {
                    turn.say(&error.message);
                }
                continue;
            }
            let reason = if turn.out_of_calls() {
                ForfeitReason::ToolCalls
            } else {
                match taken {
                    None => ForfeitReason::Timeout,
                    Some(Err(error)) => {
                        if error.technical
                            && let Some(retries) = &mut self.retries
                        {
                            while retries.try_recv().is_ok() {}
                            self.recorder.emit(Event::Paused {
                                color,
                                error: error.message.clone(),
                            });
                            tokio::select! {
                                biased;
                                _ = async { stop.wait_for(|&stopped| stopped).await.is_ok() } => {
                                    return MatchResult::Stopped;
                                }
                                answer = retries.recv() => if let Some(Answer::Retry) = answer {
                                    continue;
                                }
                            }
                        }
                        ForfeitReason::PlayerError(error.message)
                    }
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

/// Waits for the end of the turn time, which moves away while the player is given time back.
async fn turn_time_is_up(limit: Option<Duration>, given_back: &AtomicU64) {
    let Some(limit) = limit else {
        return std::future::pending().await;
    };
    let started = Instant::now();
    loop {
        let given_back = Duration::from_millis(given_back.load(Ordering::Relaxed));
        let left = limit
            .saturating_add(given_back)
            .saturating_sub(started.elapsed());
        if left.is_zero() {
            return;
        }
        sleep(left).await;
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
