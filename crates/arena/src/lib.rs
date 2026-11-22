//! Match arbitration for Benchss: the turn loop between any two players and the
//! single definition of the tools, texts and limits every model sees.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod tools;

pub use tools::{Limits, ToolDef, board_text, intro, tool_defs};
