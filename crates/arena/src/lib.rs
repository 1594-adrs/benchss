//! Match arbitration for Benchss: the turn loop between any two players and the
//! single definition of the tools, texts and limits every model sees.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod event;
mod game_loop;
mod player;
mod tools;

pub use event::{Event, ForfeitReason, MatchRecord, MatchResult, RecordError};
pub use game_loop::{Match, Retrier, Seat, Stopper};
pub use player::{Player, PlayerError};
pub use tools::{Limits, ToolDef, Turn, TurnError, board_text, intro, tool_defs, turn_prompt};
