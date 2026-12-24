use benchss_rules::{Color, FenError, Game, Position, RuleSet, RuleSetError};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, watch};

/// Something that happened in a match, in the order it happened.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Event {
    /// The match began.
    Started {
        /// `RuleSet::name()` of the variant.
        variant: String,
        /// `RuleSet::to_json()`, enough to rebuild the variant.
        variant_json: String,
        /// FEN of the start position.
        start_fen: String,
        /// Name of the white player.
        white: String,
        /// Name of the black player.
        black: String,
    },
    /// A player's turn began.
    TurnStarted {
        /// The player to move.
        color: Color,
        /// Half-moves played in this match so far, from 0.
        ply: u32,
    },
    /// A player called a tool.
    ToolCalled {
        /// The calling player.
        color: Color,
        /// Tool name as received.
        name: String,
        /// Arguments as JSON text.
        args: String,
        /// The text returned to the player.
        result: String,
    },
    /// A whole message from a player, such as model reasoning or an engine `info` line.
    Said {
        /// The speaking player.
        color: Color,
        /// The message.
        text: String,
    },
    /// The service behind a player failed, and the player will ask again.
    Retrying {
        /// The waiting player.
        color: Color,
        /// What the service answered.
        error: String,
        /// Milliseconds until the next attempt.
        ms: u64,
    },
    /// A move was played.
    Moved {
        /// The moving player.
        color: Color,
        /// The move in UCI.
        mv: String,
        /// FEN after the move.
        fen: String,
        /// Milliseconds since the turn began; `None` in records from older versions.
        #[serde(default)]
        ms: Option<u64>,
    },
    /// A technical failure paused the match; a retry starts the turn again.
    Paused {
        /// The player that failed.
        color: Color,
        /// Its error.
        error: String,
    },
    /// The match goes on from a saved record, perhaps with other players.
    Resumed {
        /// Name of the white player.
        white: String,
        /// Name of the black player.
        black: String,
    },
    /// The match ended.
    Ended {
        /// How it ended.
        result: MatchResult,
    },
}

/// How a match ended.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum MatchResult {
    /// The rules ended the game.
    Rules {
        /// One of `checkmate`, `stalemate`, `insufficient material`, `repetition`, `fifty moves`.
        outcome: String,
        /// The winner, or `None` for a draw.
        winner: Option<Color>,
    },
    /// A player lost by forfeit.
    Forfeit {
        /// The player who forfeited.
        loser: Color,
        /// Why.
        reason: ForfeitReason,
    },
    /// The match was stopped from outside.
    Stopped,
}

impl MatchResult {
    /// The winning side, or `None` for a draw or a stopped match.
    pub fn winner(&self) -> Option<Color> {
        match self {
            MatchResult::Rules { winner, .. } => *winner,
            MatchResult::Forfeit { loser, .. } => Some(match loser {
                Color::White => Color::Black,
                Color::Black => Color::White,
            }),
            MatchResult::Stopped => None,
        }
    }
}

/// Why a player forfeited.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum ForfeitReason {
    /// The turn ended without a move.
    NoMove,
    /// The tool call limit ran out without a move.
    ToolCalls,
    /// The turn time ran out without a move.
    Timeout,
    /// The player returned an error, with its message.
    PlayerError(String),
}

/// Every event of a match, in order.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct MatchRecord {
    /// The events, from `Started` to `Ended`; without `Ended` if the match was cut off.
    pub events: Vec<Event>,
}

impl MatchRecord {
    /// The result, or `None` if the record has no `Ended` event.
    pub fn result(&self) -> Option<&MatchResult> {
        self.events.iter().find_map(|event| match event {
            Event::Ended { result } => Some(result),
            _ => None,
        })
    }

    /// The game rebuilt from the recorded variant, start position and moves.
    pub fn game(&self) -> Result<Game, RecordError> {
        let start = self.events.iter().find_map(|event| match event {
            Event::Started {
                variant_json,
                start_fen,
                ..
            } => Some((variant_json, start_fen)),
            _ => None,
        });
        let (variant_json, start_fen) = start.ok_or(RecordError::NoStart)?;
        let rules = RuleSet::from_saved_json(variant_json)?;
        let mut game = Game::new(Position::from_fen(&rules, start_fen)?);
        for event in &self.events {
            if let Event::Moved { mv, .. } = event {
                let invalid = || RecordError::Move(mv.clone());
                game.play(mv.parse().map_err(|_| invalid())?)
                    .map_err(|_| invalid())?;
            }
        }
        Ok(game)
    }
}

/// Why a record cannot be replayed or resumed.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    /// There is no `Started` event.
    #[error("the record has no start")]
    NoStart,
    /// The variant does not load.
    #[error("the variant of the record is invalid: {0}")]
    Variant(#[from] RuleSetError),
    /// The start position does not load.
    #[error("the start position of the record is invalid: {0}")]
    Fen(#[from] FenError),
    /// A recorded move cannot be played.
    #[error("the record has an invalid move: {0}")]
    Move(String),
    /// The match ended by itself, so there is nothing to resume.
    #[error("the match is already finished")]
    Finished,
}

/// The single path for events: appended to the record and sent to subscribers.
pub(crate) struct Recorder {
    pub(crate) sender: broadcast::Sender<Event>,
    pub(crate) moves: watch::Sender<MatchRecord>,
    pub(crate) events: Vec<Event>,
}

impl Recorder {
    pub(crate) fn new(capacity: usize) -> Recorder {
        Recorder {
            sender: broadcast::Sender::new(capacity),
            moves: watch::Sender::new(MatchRecord { events: Vec::new() }),
            events: Vec::new(),
        }
    }

    pub(crate) fn emit(&mut self, event: Event) {
        let _ = self.sender.send(event.clone());
        let moved = matches!(event, Event::Moved { .. });
        self.events.push(event);
        if moved && self.moves.receiver_count() > 0 {
            let events = self.events.clone();
            self.moves.send_replace(MatchRecord { events });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winner_and_result() {
        let forfeit = MatchResult::Forfeit {
            loser: Color::White,
            reason: ForfeitReason::PlayerError("down".into()),
        };
        assert_eq!(forfeit.winner(), Some(Color::Black));
        let draw = MatchResult::Rules {
            outcome: "stalemate".into(),
            winner: None,
        };
        assert_eq!(draw.winner(), None);
        assert_eq!(MatchResult::Stopped.winner(), None);
        let mut record = MatchRecord {
            events: vec![Event::TurnStarted {
                color: Color::White,
                ply: 0,
            }],
        };
        assert_eq!(record.result(), None);
        record.events.push(Event::Ended {
            result: forfeit.clone(),
        });
        assert_eq!(record.result(), Some(&forfeit));
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<MatchRecord>(&json).unwrap(), record);
    }
}
