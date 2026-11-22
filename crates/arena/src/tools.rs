use std::sync::LazyLock;
use std::time::Duration;

use benchss_rules::{Color, Game, Move, Outcome, Piece, RuleSet, Square};
use serde::Serialize;
use serde_json::{Value, json};

const STANDARD_LETTERS: &str = "kqrbnp";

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

#[cfg_attr(not(test), expect(dead_code))]
pub(crate) fn turn_prompt_text(game: &Game) -> String {
    let opening = match game.moves().last() {
        Some(mv) => format!("Opponent played {mv}. Your move."),
        None => "Game start. Your move.".to_owned(),
    };
    format!("{opening}\n{}", board_text(game))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_prompt_at_game_start() {
        let game = Game::new(RuleSet::standard().start());
        assert_eq!(
            turn_prompt_text(&game),
            "Game start. Your move.\n\
             8 r n b q k b n r\n\
             7 p p p p p p p p\n\
             6 . . . . . . . .\n\
             5 . . . . . . . .\n\
             4 . . . . . . . .\n\
             3 . . . . . . . .\n\
             2 P P P P P P P P\n\
             1 R N B Q K B N R\n  \
             a b c d e f g h\n\
             white to move. last: -\n\
             fen: rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
        );
    }

    #[test]
    fn turn_prompt_after_opponent_move() {
        let mut game = Game::new(RuleSet::standard().start());
        game.play("e2e4".parse().unwrap()).unwrap();
        let prompt = turn_prompt_text(&game);
        assert_eq!(
            prompt,
            format!("Opponent played e2e4. Your move.\n{}", board_text(&game))
        );
        assert!(prompt.contains("\nblack to move. last: e2e4\n"));
    }
}
