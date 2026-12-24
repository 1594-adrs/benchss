use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use benchss_rules::{Color, Game, Move, Outcome, Piece, PlayError, RuleSet, Square};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::event::{Event, Recorder};

const STANDARD_LETTERS: &str = "kqrbnp";
const TURN_OVER: &str = "error: your turn is over.";
const MAX_SIMULATED: usize = 16;
const ECHO_CHARS: usize = 20;

/// Per-turn limits of one player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `simulate` calls allowed per turn; 10 by default.
    pub simulations: u32,
    /// Tool calls of any kind allowed per turn; 30 by default.
    pub tool_calls: u32,
    /// Time allowed per turn; 120 s by default, `None` for no limit (humans).
    pub turn_time: Option<Duration>,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            simulations: 10,
            tool_calls: 30,
            turn_time: Some(Duration::from_secs(120)),
        }
    }
}

/// A tool as offered to a model: name, description and JSON Schema of its arguments.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolDef {
    /// Tool name, as passed to `Turn::call`.
    pub name: &'static str,
    /// One-line description shown to the model.
    pub description: &'static str,
    /// JSON Schema of type `object`; every argument is a string.
    pub parameters: Value,
}

static TOOL_DEFS: LazyLock<Vec<ToolDef>> = LazyLock::new(|| {
    let string = |description: &str| json!({ "type": "string", "description": description });
    vec![
        ToolDef {
            name: "board",
            description: "Show the board.",
            parameters: json!({ "type": "object", "properties": {} }),
        },
        ToolDef {
            name: "legal_moves",
            description: "List legal moves.",
            parameters: json!({
                "type": "object",
                "properties": { "from": string("Only moves from this square, e.g. e2") },
            }),
        },
        ToolDef {
            name: "simulate",
            description: "Preview moves without playing them.",
            parameters: json!({
                "type": "object",
                "properties": { "moves": string("UCI moves separated by spaces, e.g. e2e4 e7e5") },
                "required": ["moves"],
            }),
        },
        ToolDef {
            name: "move",
            description: "Play your move and end your turn.",
            parameters: json!({
                "type": "object",
                "properties": { "move": string("UCI move, e.g. e2e4") },
                "required": ["move"],
            }),
        },
    ]
});

/// The four tools, identical for every model and every turn.
pub fn tool_defs() -> &'static [ToolDef] {
    &TOOL_DEFS
}

fn color_name(color: Color) -> &'static str {
    match color {
        Color::White => "white",
        Color::Black => "black",
    }
}

/// The board as models see it: ranks 8 to 1 with White at the bottom, a status line and the FEN, without a final newline.
pub fn board_text(game: &Game) -> String {
    let position = game.position();
    let squares: Vec<Square> = Square::all().collect();
    let mut text = String::new();
    for (rank, row) in squares.chunks(8).enumerate().rev() {
        text.push_str(&(rank + 1).to_string());
        for &sq in row {
            text.push(' ');
            text.push(position.piece_at(sq).map_or('.', Piece::to_char));
        }
        text.push('\n');
    }
    text.push_str("  a b c d e f g h\n");
    let side = color_name(position.side_to_move());
    let state = match game.outcome() {
        None if position.is_check() => format!("{side} to move, check"),
        None => format!("{side} to move"),
        Some(Outcome::Checkmate { winner }) => format!("checkmate, {} wins", color_name(winner)),
        Some(Outcome::Stalemate) => "stalemate".to_owned(),
        Some(Outcome::Repetition) => "draw by repetition".to_owned(),
        Some(Outcome::FiftyMoves) => "draw by fifty moves".to_owned(),
        Some(Outcome::InsufficientMaterial) => "draw by insufficient material".to_owned(),
    };
    let last = game.moves().last().map_or("-".to_owned(), Move::to_string);
    text.push_str(&format!(
        "{state}. last: {last}\nfen: {}",
        position.to_fen()
    ));
    text
}

/// The instructions given to a model once per game, without a final newline.
pub fn intro(rules: &RuleSet, color: Color, limits: &Limits) -> String {
    let mut lines = vec![
        match color {
            Color::White => "You play chess as White: uppercase pieces, bottom of the board, your pawns move up. Black is lowercase. The board is never flipped.",
            Color::Black => "You play chess as Black: lowercase pieces, top of the board, your pawns move down. White is uppercase. The board is never flipped.",
        }
        .to_owned(),
        "Moves are UCI: from-square then to-square, e.g. e2e4. Promotion adds a letter: e7e8q. Castling is the king move: e1g1.".to_owned(),
    ];
    let budget = match limits.turn_time {
        Some(time) => format!(
            "{} tool calls, {} simulate calls and {} seconds",
            limits.tool_calls,
            limits.simulations,
            time.as_secs()
        ),
        None => format!(
            "{} tool calls and {} simulate calls",
            limits.tool_calls, limits.simulations
        ),
    };
    lines.push(format!(
        "Finish every turn by calling move. Per turn you have {budget}. If you run out without moving, you lose."
    ));
    let extra: Vec<_> = rules
        .pieces()
        .iter()
        .filter(|p| !STANDARD_LETTERS.contains(p.letter.to_char()))
        .collect();
    if !extra.is_empty() {
        lines.push("Extra pieces:".to_owned());
        for piece in extra {
            let letter = piece.letter.to_char();
            let about = match &piece.description {
                Some(description) => format!(": {description}"),
                None => format!(" (Betza {})", piece.betza),
            };
            lines.push(format!(
                "{}/{letter} = {}{about}",
                letter.to_ascii_uppercase(),
                piece.name
            ));
        }
        let promotion: Vec<String> = rules
            .promotion()
            .iter()
            .map(|l| l.to_char().to_string())
            .collect();
        lines.push(format!("Pawns promote to: {}", promotion.join(" ")));
    }
    lines.join("\n")
}

fn turn_prompt_text(game: &Game) -> String {
    let opening = match game.moves().last() {
        Some(mv) => format!("Opponent played {mv}. Your move."),
        None => "Game start. Your move.".to_owned(),
    };
    format!("{opening}\n{}", board_text(game))
}

/// The message that opens each turn: the opponent's last move and the board. It is not a tool call and emits no event.
pub fn turn_prompt(turn: &Turn<'_>) -> String {
    turn_prompt_text(turn.game())
}

/// Why [`Turn::play`] rejected a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TurnError {
    /// The move is not legal in the current position; nothing changed.
    #[error("illegal move {0}")]
    Illegal(Move),
    /// The turn is already over; the game was not touched.
    #[error("the turn is over")]
    TurnOver,
}

/// One player's turn: runs tools, counts them against the player's [`Limits`] and publishes events.
pub struct Turn<'a> {
    game: &'a mut Game,
    recorder: &'a mut Recorder,
    color: Color,
    limits: Limits,
    calls: u32,
    simulations: u32,
    moved: bool,
    started: Instant,
    /// Milliseconds that do not count, shared with the turn time of the match.
    given_back: &'a AtomicU64,
}

impl<'a> Turn<'a> {
    pub(crate) fn new(
        game: &'a mut Game,
        limits: Limits,
        recorder: &'a mut Recorder,
        given_back: &'a AtomicU64,
    ) -> Turn<'a> {
        let color = game.position().side_to_move();
        Turn {
            game,
            recorder,
            color,
            limits,
            calls: 0,
            simulations: 0,
            moved: false,
            started: Instant::now(),
            given_back,
        }
    }

    pub(crate) fn out_of_calls(&self) -> bool {
        !self.moved && self.calls >= self.limits.tool_calls
    }
}

impl Turn<'_> {
    /// Runs a tool by name for a model and returns its text; errors are text too and never end the turn.
    pub fn call(&mut self, name: &str, args: &Value) -> String {
        if self.over() {
            return TURN_OVER.to_owned();
        }
        self.calls += 1;
        let (mut result, played) = self.dispatch(name, args);
        if played.is_none() && self.limits.tool_calls.saturating_sub(self.calls) == 1 {
            result.push_str("\n1 call left. Call move.");
        }
        self.recorder.emit(Event::ToolCalled {
            color: self.color,
            name: name.to_owned(),
            args: args.to_string(),
            result: result.clone(),
        });
        if let Some(mv) = played {
            self.emit_moved(mv);
        }
        result
    }

    /// Plays a move for a player without tools (human, engine); spends no tool call.
    pub fn play(&mut self, mv: Move) -> Result<(), TurnError> {
        if self.over() {
            return Err(TurnError::TurnOver);
        }
        self.game.play(mv).map_err(|_| TurnError::Illegal(mv))?;
        self.moved = true;
        self.emit_moved(mv);
        Ok(())
    }

    /// Publishes a whole message of the player, such as model reasoning or an engine `info` line.
    pub fn say(&mut self, text: &str) {
        self.recorder.emit(Event::Said {
            color: self.color,
            text: text.to_owned(),
        });
    }

    /// Publishes that the player's service failed with `error` and that it asks again after
    /// `wait`. The wait still counts against the player unless it is given back.
    pub fn retrying(&mut self, error: &str, wait: Duration) {
        self.recorder.emit(Event::Retrying {
            color: self.color,
            error: error.to_owned(),
            ms: u64::try_from(wait.as_millis()).unwrap_or(u64::MAX),
        });
    }

    /// The game, including the move of this turn once played.
    pub fn game(&self) -> &Game {
        self.game
    }

    /// The side of the player whose turn this is.
    pub fn color(&self) -> Color {
        self.color
    }

    /// The limits of this player.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// The time that counts against the player so far.
    pub fn spent(&self) -> Duration {
        let given_back = Duration::from_millis(self.given_back.load(Ordering::Relaxed));
        self.started.elapsed().saturating_sub(given_back)
    }

    /// Stops counting `time` against the player, in the turn time and in the record: a wait for
    /// something outside it, such as a busy server, already over or about to begin. The turn
    /// lasts that much longer, so the sum of these waits must have a limit.
    pub fn give_back(&mut self, time: Duration) {
        let ms = u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        let total = self.given_back.load(Ordering::Relaxed).saturating_add(ms);
        self.given_back.store(total, Ordering::Relaxed);
    }

    /// Whether the player has moved.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Whether the turn is over: the player moved or used up its tool calls.
    pub fn over(&self) -> bool {
        self.moved || self.calls >= self.limits.tool_calls
    }

    fn dispatch(&mut self, name: &str, args: &Value) -> (String, Option<Move>) {
        match normalize(name).as_str() {
            "board" => (board_text(self.game), None),
            "legal_moves" => (self.legal_moves(args), None),
            "simulate" => (self.simulate(args), None),
            "move" => self.move_tool(args),
            other => (
                format!(
                    "error: unknown tool \"{}\". Tools: board, legal_moves, simulate, move.",
                    echo(other)
                ),
                None,
            ),
        }
    }

    fn legal_moves(&self, args: &Value) -> String {
        let Some(from) = text_arg(args, "from") else {
            return missing("legal_moves", "from", "e2");
        };
        let filter = if from.is_empty() {
            None
        } else {
            match from.parse::<Square>() {
                Ok(sq) => Some(sq),
                Err(_) => {
                    return format!("error: \"{}\" is not a square. Use e.g. e2.", echo(&from));
                }
            }
        };
        let mut moves: Vec<String> = self
            .game
            .position()
            .legal_moves()
            .into_iter()
            .filter(|mv| filter.is_none_or(|sq| mv.from == sq))
            .map(|mv| mv.to_string())
            .collect();
        moves.sort();
        if moves.is_empty() {
            "none".to_owned()
        } else {
            moves.join(" ")
        }
    }

    fn simulate(&mut self, args: &Value) -> String {
        let text = match text_arg(args, "moves") {
            Some(text) if !text.is_empty() => text,
            _ => return missing("simulate", "moves", "e2e4 e7e5"),
        };
        if self.simulations >= self.limits.simulations {
            return "error: no simulations left this turn. Call move.".to_owned();
        }
        self.simulations += 1;
        let steps: Vec<&str> = text.split_whitespace().collect();
        if steps.len() > MAX_SIMULATED {
            return format!("error: at most {MAX_SIMULATED} moves per simulate.");
        }
        let mut copy = self.game.clone();
        for (i, step) in steps.into_iter().enumerate() {
            let n = i + 1;
            let Ok(mv) = step.parse::<Move>() else {
                return format!(
                    "error: step {n}: \"{}\" is not a move. Use UCI like e2e4 or e7e8q.",
                    echo(step)
                );
            };
            match copy.play(mv) {
                Ok(()) => {}
                Err(PlayError::GameOver) => {
                    return format!("error: step {n}: the game is already over.");
                }
                Err(PlayError::Illegal(_)) => return format!("error: step {n}: {mv} is illegal."),
            }
        }
        format!("simulated:\n{}", board_text(&copy))
    }

    fn move_tool(&mut self, args: &Value) -> (String, Option<Move>) {
        let text = match text_arg(args, "move") {
            Some(text) if !text.is_empty() => text,
            _ => return (missing("move", "move", "e2e4"), None),
        };
        let Ok(mv) = text.parse::<Move>() else {
            return (
                format!(
                    "error: \"{}\" is not a move. Use UCI like e2e4 or e7e8q.",
                    echo(&text)
                ),
                None,
            );
        };
        match self.game.play(mv) {
            Ok(()) => {
                self.moved = true;
                ("ok".to_owned(), Some(mv))
            }
            Err(_) => (format!("error: {mv} is illegal. Call legal_moves."), None),
        }
    }

    fn emit_moved(&mut self, mv: Move) {
        self.recorder.emit(Event::Moved {
            color: self.color,
            mv: mv.to_string(),
            fen: self.game.position().to_fen(),
            ms: Some(self.spent().as_millis() as u64),
        });
    }
}

fn normalize(text: &str) -> String {
    text.trim().to_lowercase()
}

fn echo(text: &str) -> String {
    text.chars().take(ECHO_CHARS).collect()
}

fn missing(tool: &str, arg: &str, example: &str) -> String {
    format!("error: {tool} needs {arg} as text, e.g. {example}.")
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    match args.get(key) {
        None | Some(Value::Null) => Some(String::new()),
        Some(Value::String(text)) => Some(normalize(text)),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests;
