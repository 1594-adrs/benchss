//! Chess rules for Benchss: the single source of truth on which moves are legal,
//! for standard chess and variants with custom pieces.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod betza;
mod game;
mod perft;
mod position;
mod ruleset;
mod types;

pub use betza::BetzaError;
pub use game::{Game, Outcome, PlayError};
pub use perft::perft;
pub use position::{FenError, IllegalMove, Position};
pub use ruleset::{PieceDef, RuleSet, RuleSetError};
pub use types::{Color, Move, ParseMoveError, ParseSquareError, Piece, PieceLetter, Square};
