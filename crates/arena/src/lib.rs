//! Match arbitration for Benchss: the turn loop between any two players and the
//! single definition of the tools, texts and limits every model sees.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod event;
mod tools;

pub use event::{Event, ForfeitReason, MatchRecord, MatchResult};
pub use tools::{Limits, ToolDef, Turn, TurnError, board_text, intro, tool_defs, turn_prompt};
