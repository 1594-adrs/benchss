use thiserror::Error;

use crate::position::{Position, RepetitionKey};
use crate::types::{Color, Move, Square};

/// How a game ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The side to move is checkmated.
    Checkmate {
        /// The side that gave mate.
        winner: Color,
    },
    /// The side to move has no legal move and is not in check.
    Stalemate,
    /// Neither side can mate: K-K, K+minor-K, or KB-KB with same-colored bishops.
    InsufficientMaterial,
    /// The current position has appeared for the third time.
    Repetition,
    /// 100 half-moves without a capture or a pawn move.
    FiftyMoves,
}

/// Why [`Game::play`] rejected a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum PlayError {
    /// The move is not legal in the current position.
    #[error("illegal move {0}")]
    Illegal(Move),
    /// The game already has an outcome.
    #[error("the game is over")]
    GameOver,
}

/// A game from a start position: its moves, current position and outcome.
#[derive(Clone, Debug)]
pub struct Game {
    start: Position,
    position: Position,
    moves: Vec<Move>,
    keys: Vec<RepetitionKey>,
}

impl Game {
    /// A game with no moves played from `start`, which counts as the first appearance of that position.
    pub fn new(start: Position) -> Game {
        let keys = vec![start.repetition_key()];
        Game {
            position: start.clone(),
            start,
            moves: Vec::new(),
            keys,
        }
    }

    /// The start position.
    pub fn start(&self) -> &Position {
        &self.start
    }

    /// The current position.
    pub fn position(&self) -> &Position {
        &self.position
    }

    /// The moves played so far.
    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    /// Plays `mv`, unless the game is over or the move is illegal.
    pub fn play(&mut self, mv: Move) -> Result<(), PlayError> {
        if self.outcome().is_some() {
            return Err(PlayError::GameOver);
        }
        self.position = self.position.play(mv).map_err(|_| PlayError::Illegal(mv))?;
        self.moves.push(mv);
        self.keys.push(self.position.repetition_key());
        Ok(())
    }

    /// The outcome of the game, if it has ended; draws are automatic.
    pub fn outcome(&self) -> Option<Outcome> {
        let pos = &self.position;
        if pos.legal_moves().is_empty() {
            return Some(if pos.is_check() {
                Outcome::Checkmate {
                    winner: pos.side_to_move().opposite(),
                }
            } else {
                Outcome::Stalemate
            });
        }
        if insufficient_material(pos) {
            return Some(Outcome::InsufficientMaterial);
        }
        if let Some(current) = self.keys.last()
            && self.keys.iter().filter(|&key| key == current).count() >= 3
        {
            return Some(Outcome::Repetition);
        }
        if pos.halfmove >= 100 {
            return Some(Outcome::FiftyMoves);
        }
        None
    }
}

fn insufficient_material(pos: &Position) -> bool {
    let pieces: Vec<(Square, char, Color)> = Square::all()
        .filter_map(|sq| pos.piece_at(sq).map(|p| (sq, p.letter.to_char(), p.color)))
        .filter(|&(_, letter, _)| letter != 'k')
        .collect();
    let dark = |sq: Square| (sq.file() + sq.rank()).is_multiple_of(2);
    match pieces.as_slice() {
        [] => true,
        [(_, letter, _)] => matches!(letter, 'b' | 'n'),
        [(a, 'b', ca), (b, 'b', cb)] => ca != cb && dark(*a) == dark(*b),
        _ => false,
    }
}
