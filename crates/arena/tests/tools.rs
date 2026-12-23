use std::pin::Pin;
use std::time::Duration;

use benchss_arena::{
    Event, Limits, Match, Player, PlayerError, Seat, Turn, board_text, intro, tool_defs,
};
use benchss_rules::{Color, Game, Position, RuleSet};
use serde_json::{Value, json};

const CAPABLANCA_MINI: &str = r#"{
  "name": "capablanca-mini",
  "pieces": [
    { "letter": "a", "name": "Archbishop", "betza": "BN", "description": "Moves as bishop or knight" },
    { "letter": "c", "name": "Chancellor", "betza": "RN" }
  ],
  "start_fen": "rnabkbcr/pppppppp/8/8/8/8/PPPPPPPP/RNABKBCR w KQkq - 0 1",
  "promotion": ["q", "r", "b", "n", "a", "c"]
}"#;

const PERFT_FENS: [&str; 7] = [
    "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
    "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq -",
    "8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1",
    "r3k2r/Pppp1ppp/1b3nbN/nP6/BBP1P3/q4N2/Pp1P2PP/R2Q1RK1 w kq - 0 1",
    "r2q1rk1/pP1p2pp/Q4n2/bbp1p3/Np6/1B3NBn/pPPP1PPP/R3K2R b KQ - 0 1",
    "rnbq1k1r/pp1Pbppp/2p5/8/2B5/8/PPP1NnPP/RNBQK2R w KQ - 1 8",
    "r4rk1/1pp1qppp/p1np1n2/2b1p1B1/2B1P1b1/P1NP1N2/1PP1QPPP/R4RK1 w - - 0 10",
];

fn standard_after(moves: &str) -> Game {
    game_after(RuleSet::standard().start(), moves)
}

fn game_after(start: Position, moves: &str) -> Game {
    let mut game = Game::new(start);
    for mv in moves.split_whitespace() {
        game.play(mv.parse().unwrap()).unwrap();
    }
    game
}

fn status_line(game: &Game) -> String {
    board_text(game).lines().nth(9).unwrap().to_owned()
}

#[test]
fn board_after_e2e4_matches_spec() {
    assert_eq!(
        board_text(&standard_after("e2e4")),
        "8 r n b q k b n r
7 p p p p p p p p
6 . . . . . . . .
5 . . . . . . . .
4 . . . . P . . .
3 . . . . . . . .
2 P P P P . P P P
1 R N B Q K B N R
  a b c d e f g h
black to move. last: e2e4
fen: rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
    );
}

#[test]
fn board_at_start() {
    assert_eq!(
        board_text(&standard_after("")),
        "8 r n b q k b n r
7 p p p p p p p p
6 . . . . . . . .
5 . . . . . . . .
4 . . . . . . . .
3 . . . . . . . .
2 P P P P P P P P
1 R N B Q K B N R
  a b c d e f g h
white to move. last: -
fen: rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
    );
}

#[test]
fn board_in_check() {
    assert_eq!(
        board_text(&standard_after("e2e4 f7f6 d1h5")),
        "8 r n b q k b n r
7 p p p p p . p p
6 . . . . . p . .
5 . . . . . . . Q
4 . . . . P . . .
3 . . . . . . . .
2 P P P P . P P P
1 R N B . K B N R
  a b c d e f g h
black to move, check. last: d1h5
fen: rnbqkbnr/ppppp1pp/5p2/7Q/4P3/8/PPPP1PPP/RNB1KBNR b KQkq - 1 2"
    );
}

#[test]
fn board_at_checkmate() {
    assert_eq!(
        board_text(&standard_after("f2f3 e7e5 g2g4 d8h4")),
        "8 r n b . k b n r
7 p p p p . p p p
6 . . . . . . . .
5 . . . . p . . .
4 . . . . . . P q
3 . . . . . P . .
2 P P P P P . . P
1 R N B Q K B N R
  a b c d e f g h
checkmate, black wins. last: d8h4
fen: rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3"
    );
}

#[test]
fn board_draw_lines() {
    let rules = RuleSet::standard();
    let stalemate = Position::from_fen(&rules, "7k/8/8/6K1/8/8/8/5Q2 w - - 0 1").unwrap();
    assert_eq!(
        status_line(&game_after(stalemate, "f1f7")),
        "stalemate. last: f1f7"
    );
    assert_eq!(
        status_line(&standard_after("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6 f3g1 f6g8")),
        "draw by repetition. last: f6g8"
    );
    let fifty = Position::from_fen(&rules, "4k3/8/8/8/8/8/8/R3K3 w - - 99 80").unwrap();
    assert_eq!(
        status_line(&game_after(fifty, "a1a2")),
        "draw by fifty moves. last: a1a2"
    );
    let bare = Position::from_fen(&rules, "4k3/8/8/8/8/8/3q4/4K3 w - - 0 1").unwrap();
    assert_eq!(
        status_line(&game_after(bare, "e1d2")),
        "draw by insufficient material. last: e1d2"
    );
}

#[test]
fn board_text_fits_300_bytes() {
    let rules = RuleSet::standard();
    for fen in PERFT_FENS {
        let game = Game::new(Position::from_fen(&rules, fen).unwrap());
        let text = board_text(&game);
        assert!(text.len() <= 300, "{} bytes for {fen}", text.len());
        assert!(!text.ends_with('\n'));
    }
}

#[test]
fn tool_defs_match_spec() {
    let defs = tool_defs();
    let summary: Vec<(&str, &str)> = defs.iter().map(|d| (d.name, d.description)).collect();
    assert_eq!(
        summary,
        [
            ("board", "Show the board."),
            ("legal_moves", "List legal moves."),
            ("simulate", "Preview moves without playing them."),
            ("move", "Play your move and end your turn."),
        ]
    );
    let arg = |i: usize, name: &str| defs[i].parameters["properties"][name]["description"].clone();
    assert_eq!(arg(1, "from"), "Only moves from this square, e.g. e2");
    assert_eq!(
        arg(2, "moves"),
        "UCI moves separated by spaces, e.g. e2e4 e7e5"
    );
    assert_eq!(arg(3, "move"), "UCI move, e.g. e2e4");
    for def in defs {
        assert_eq!(def.parameters["type"], "object");
        for property in def.parameters["properties"].as_object().unwrap().values() {
            assert_eq!(property["type"], "string");
        }
    }
    let required: Vec<String> = defs
        .iter()
        .map(|d| {
            d.parameters
                .get("required")
                .map_or(String::new(), |r| r.to_string())
        })
        .collect();
    assert_eq!(required, ["", "", r#"["moves"]"#, r#"["move"]"#]);
    assert!(std::ptr::eq(tool_defs(), defs));
}

#[test]
fn tool_defs_fit_900_bytes() {
    let json = serde_json::to_string(tool_defs()).unwrap();
    assert!(json.len() <= 900, "{} bytes: {json}", json.len());
}

#[test]
fn limits_default() {
    assert_eq!(
        Limits::default(),
        Limits {
            simulations: 10,
            tool_calls: 30,
            turn_time: Some(Duration::from_secs(120)),
        }
    );
}

#[test]
fn intro_for_white_matches_spec() {
    let rules = RuleSet::from_json(CAPABLANCA_MINI).unwrap();
    assert_eq!(
        intro(&rules, Color::White, &Limits::default()),
        "You play chess as White: uppercase pieces, bottom of the board, your pawns move up. Black is lowercase. The board is never flipped.
Moves are UCI: from-square then to-square, e.g. e2e4. Promotion adds a letter: e7e8q. Castling is the king move: e1g1.
Finish every turn by calling move. Per turn you have 30 tool calls, 10 simulate calls and 120 seconds. If you run out without moving, you lose.
Extra pieces:
A/a = Archbishop: Moves as bishop or knight
C/c = Chancellor (Betza RN)
Pawns promote to: q r b n a c"
    );
}

#[test]
fn intro_for_black_and_standard() {
    let text = intro(&RuleSet::standard(), Color::Black, &Limits::default());
    assert_eq!(
        text,
        "You play chess as Black: lowercase pieces, top of the board, your pawns move down. White is uppercase. The board is never flipped.
Moves are UCI: from-square then to-square, e.g. e2e4. Promotion adds a letter: e7e8q. Castling is the king move: e1g1.
Finish every turn by calling move. Per turn you have 30 tool calls, 10 simulate calls and 120 seconds. If you run out without moving, you lose."
    );
    assert!(!text.contains("Extra pieces"));
}

#[test]
fn intro_follows_limits() {
    let rules = RuleSet::standard();
    let limits = Limits {
        simulations: 3,
        tool_calls: 7,
        turn_time: Some(Duration::from_secs(45)),
    };
    assert!(
        intro(&rules, Color::White, &limits)
            .ends_with("\nFinish every turn by calling move. Per turn you have 7 tool calls, 3 simulate calls and 45 seconds. If you run out without moving, you lose.")
    );
    let untimed = Limits {
        turn_time: None,
        ..Limits::default()
    };
    assert!(
        intro(&rules, Color::White, &untimed)
            .ends_with("\nFinish every turn by calling move. Per turn you have 30 tool calls and 10 simulate calls. If you run out without moving, you lose.")
    );
}

struct Blunderer;

impl Player for Blunderer {
    fn name(&self) -> &str {
        "blunderer"
    }

    fn take_turn<'a>(
        &'a mut self,
        turn: &'a mut Turn<'_>,
    ) -> Pin<Box<dyn Future<Output = Result<(), PlayerError>> + Send + 'a>> {
        if turn.color() == Color::Black {
            return Box::pin(async { Ok(()) });
        }
        let calls = [
            ("castle", Value::Null),
            ("legal_moves", json!({ "from": 5 })),
            ("legal_moves", json!({ "from": "z9" })),
            ("simulate", Value::Null),
            ("simulate", json!({ "moves": "e2e4 xx" })),
            ("simulate", json!({ "moves": "e2e4 e2e4" })),
            ("simulate", json!({ "moves": "f2f3 e7e5 g2g4 d8h4 a2a3" })),
            ("simulate", json!({ "moves": "e2e4 ".repeat(17) })),
            ("simulate", json!({ "moves": "e2e4" })),
            ("move", Value::Null),
            ("move", json!({ "move": "e2e9" })),
            ("move", json!({ "move": "e2e5" })),
        ];
        Box::pin(async move {
            for (name, args) in calls {
                turn.call(name, &args);
            }
            turn.play("e2e4".parse().unwrap()).unwrap();
            let refused = turn.call("board", &Value::Null);
            turn.say(&refused);
            Ok(())
        })
    }
}

#[tokio::test]
async fn docs_list_every_tool_text_and_error() {
    let doc = include_str!("../../../docs/tools.md");
    for def in tool_defs() {
        assert!(doc.contains(&format!("| `{}` | `{}` |", def.name, def.description)));
        for (name, property) in def.parameters["properties"].as_object().unwrap() {
            let description = property["description"].as_str().unwrap();
            assert!(doc.contains(&format!("`{name}`")));
            assert!(doc.contains(&format!("| `{description}` |")));
        }
    }

    let limits = Limits {
        simulations: 4,
        ..Limits::default()
    };
    let seat = || Seat {
        player: Box::new(Blunderer),
        limits,
    };
    let record = Match::new(RuleSet::standard().start(), seat(), seat())
        .run()
        .await;
    let mut errors: Vec<String> = record
        .events
        .into_iter()
        .filter_map(|event| match event {
            Event::ToolCalled { result, .. } => Some(result),
            Event::Said { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    errors.sort();
    let mut documented: Vec<&str> = doc
        .split('`')
        .filter(|code| code.starts_with("error: "))
        .collect();
    documented.sort();
    assert_eq!(documented, errors);
}

#[test]
fn docs_show_the_real_board_and_intro() {
    let doc = include_str!("../../../docs/tools.md").replace("\r\n", "\n");
    let rules = RuleSet::from_json(CAPABLANCA_MINI).unwrap();
    assert!(doc.contains(&board_text(&standard_after("e2e4"))));
    assert!(doc.contains(&intro(&rules, Color::White, &Limits::default())));
}
