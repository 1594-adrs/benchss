use super::*;

struct Setup {
    game: Game,
    recorder: Recorder,
    given_back: AtomicU64,
}

impl Setup {
    fn new(moves: &str) -> Setup {
        let mut game = Game::new(RuleSet::standard().start());
        for mv in moves.split_whitespace() {
            game.play(mv.parse().unwrap()).unwrap();
        }
        Setup {
            game,
            recorder: Recorder::new(16),
            given_back: AtomicU64::new(0),
        }
    }

    fn turn(&mut self, limits: Limits) -> Turn<'_> {
        Turn::new(&mut self.game, limits, &mut self.recorder, &self.given_back)
    }

    fn snapshot(&self) -> (String, Vec<Move>) {
        (self.game.position().to_fen(), self.game.moves().to_vec())
    }
}

fn limits(simulations: u32, tool_calls: u32) -> Limits {
    Limits {
        simulations,
        tool_calls,
        turn_time: None,
    }
}

fn assert_error(moves: &str, name: &str, args: Value, expected: &str) {
    let mut setup = Setup::new(moves);
    let before = setup.snapshot();
    let mut turn = setup.turn(Limits::default());
    assert_eq!(turn.call(name, &args), expected, "{name} {args}");
    assert!(!turn.moved());
    assert!(!turn.over());
    assert_eq!(setup.snapshot(), before);
}

#[test]
fn turn_is_send() {
    fn assert_send<T: Send>() {}
    assert_send::<Turn<'static>>();
}

#[test]
fn turn_prompt_at_game_start() {
    let mut setup = Setup::new("");
    let turn = setup.turn(Limits::default());
    assert_eq!(
        turn_prompt(&turn),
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
    let mut setup = Setup::new("e2e4");
    let turn = setup.turn(Limits::default());
    let prompt = turn_prompt(&turn);
    assert_eq!(
        prompt,
        format!(
            "Opponent played e2e4. Your move.\n{}",
            board_text(turn.game())
        )
    );
    assert!(prompt.contains("\nblack to move. last: e2e4\n"));
}

#[test]
fn error_unknown_tool() {
    assert_error(
        "",
        "castle",
        json!({}),
        "error: unknown tool \"castle\". Tools: board, legal_moves, simulate, move.",
    );
    assert_error(
        "",
        "Abcdefghijklmnopqrstuvwxyz",
        Value::Null,
        "error: unknown tool \"abcdefghijklmnopqrst\". Tools: board, legal_moves, simulate, move.",
    );
}

#[test]
fn error_missing_argument() {
    let cases = [
        (
            "legal_moves",
            json!({ "from": 5 }),
            "error: legal_moves needs from as text, e.g. e2.",
        ),
        (
            "simulate",
            json!({}),
            "error: simulate needs moves as text, e.g. e2e4 e7e5.",
        ),
        (
            "simulate",
            Value::Null,
            "error: simulate needs moves as text, e.g. e2e4 e7e5.",
        ),
        (
            "simulate",
            json!({ "moves": ["e2e4"] }),
            "error: simulate needs moves as text, e.g. e2e4 e7e5.",
        ),
        (
            "simulate",
            json!({ "moves": "  " }),
            "error: simulate needs moves as text, e.g. e2e4 e7e5.",
        ),
        (
            "move",
            Value::Null,
            "error: move needs move as text, e.g. e2e4.",
        ),
        (
            "move",
            json!({ "move": 7 }),
            "error: move needs move as text, e.g. e2e4.",
        ),
        (
            "move",
            json!({ "move": null }),
            "error: move needs move as text, e.g. e2e4.",
        ),
        (
            "move",
            json!({ "move": " " }),
            "error: move needs move as text, e.g. e2e4.",
        ),
    ];
    for (name, args, expected) in cases {
        assert_error("", name, args, expected);
    }
}

#[test]
fn empty_simulate_spends_no_simulation() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(limits(1, 30));
    turn.call("simulate", &json!({ "moves": "" }));
    turn.call("simulate", &json!({}));
    assert!(
        turn.call("simulate", &json!({ "moves": "e2e4" }))
            .starts_with("simulated:\n")
    );
}

#[test]
fn failed_simulate_spends_a_simulation() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(limits(1, 30));
    assert_eq!(
        turn.call("simulate", &json!({ "moves": "e2e5" })),
        "error: step 1: e2e5 is illegal."
    );
    assert_eq!(
        turn.call("simulate", &json!({ "moves": "e2e4" })),
        "error: no simulations left this turn. Call move."
    );
}

#[test]
fn error_not_a_square() {
    assert_error(
        "",
        "legal_moves",
        json!({ "from": "z9" }),
        "error: \"z9\" is not a square. Use e.g. e2.",
    );
    assert_error(
        "",
        "legal_moves",
        json!({ "from": "  the square e2, please" }),
        "error: \"the square e2, pleas\" is not a square. Use e.g. e2.",
    );
}

#[test]
fn error_move_not_a_move() {
    assert_error(
        "",
        "move",
        json!({ "move": "e2e9" }),
        "error: \"e2e9\" is not a move. Use UCI like e2e4 or e7e8q.",
    );
    assert_error(
        "",
        "move",
        json!({ "move": "This is definitely not a move" }),
        "error: \"this is definitely n\" is not a move. Use UCI like e2e4 or e7e8q.",
    );
}

#[test]
fn echoed_text_is_cut_by_characters() {
    assert_error(
        "",
        "move",
        json!({ "move": "ñ♞".repeat(15) }),
        &format!(
            "error: \"{}\" is not a move. Use UCI like e2e4 or e7e8q.",
            "ñ♞".repeat(10)
        ),
    );
}

#[test]
fn error_move_illegal() {
    assert_error(
        "",
        "move",
        json!({ "move": "e2e5" }),
        "error: e2e5 is illegal. Call legal_moves.",
    );
}

#[test]
fn error_simulate_not_a_move() {
    assert_error(
        "",
        "simulate",
        json!({ "moves": "e2e4 xx" }),
        "error: step 2: \"xx\" is not a move. Use UCI like e2e4 or e7e8q.",
    );
}

#[test]
fn error_simulate_illegal() {
    assert_error(
        "",
        "simulate",
        json!({ "moves": "e2e4 e2e4" }),
        "error: step 2: e2e4 is illegal.",
    );
}

#[test]
fn error_simulate_game_over() {
    assert_error(
        "",
        "simulate",
        json!({ "moves": "f2f3 e7e5 g2g4 d8h4 a2a3" }),
        "error: step 5: the game is already over.",
    );
}

#[test]
fn error_simulate_too_many_moves() {
    let sixteen = "a2a3 a7a6 b2b3 b7b6 c2c3 c7c6 d2d3 d7d6 e2e3 e7e6 f2f3 f7f6 g2g3 g7g6 h2h3 h7h6";
    assert_error(
        "",
        "simulate",
        json!({ "moves": format!("{sixteen} g1f3") }),
        "error: at most 16 moves per simulate.",
    );
    let mut setup = Setup::new("");
    let mut turn = setup.turn(Limits::default());
    assert!(
        turn.call("simulate", &json!({ "moves": sixteen }))
            .starts_with("simulated:\n")
    );
}

#[test]
fn error_no_simulations_left() {
    let mut setup = Setup::new("");
    let before = setup.snapshot();
    let mut turn = setup.turn(limits(3, 30));
    for _ in 0..3 {
        assert!(
            turn.call("simulate", &json!({ "moves": "e2e4" }))
                .starts_with("simulated:\n")
        );
    }
    assert_eq!(
        turn.call("simulate", &json!({ "moves": "e2e4" })),
        "error: no simulations left this turn. Call move."
    );
    assert_eq!(turn.call("board", &Value::Null), board_text(turn.game()));
    assert!(!turn.moved());
    assert_eq!(setup.snapshot(), before);
}

#[test]
fn error_turn_over_after_move() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(Limits::default());
    assert_eq!(turn.call("move", &json!({ "move": "e2e4" })), "ok");
    let after = (
        turn.game().position().to_fen(),
        turn.game().moves().to_vec(),
    );
    assert!(turn.over());
    for (name, args) in [
        ("board", Value::Null),
        ("move", json!({ "move": "d2d4" })),
        ("nope", Value::Null),
    ] {
        assert_eq!(turn.call(name, &args), "error: your turn is over.");
    }
    assert_eq!(turn.play("d2d4".parse().unwrap()), Err(TurnError::TurnOver));
    assert!(turn.moved());
    assert!(!turn.out_of_calls());
    assert_eq!(setup.snapshot(), after);
    assert_eq!(setup.recorder.events.len(), 2);
}

#[test]
fn error_turn_over_after_tool_calls() {
    let mut setup = Setup::new("");
    let before = setup.snapshot();
    let mut turn = setup.turn(limits(10, 2));
    turn.call("board", &Value::Null);
    turn.call("nope", &Value::Null);
    assert!(turn.over());
    assert!(turn.out_of_calls());
    assert_eq!(
        turn.call("move", &json!({ "move": "e2e4" })),
        "error: your turn is over."
    );
    assert_eq!(turn.play("e2e4".parse().unwrap()), Err(TurnError::TurnOver));
    assert!(!turn.moved());
    assert_eq!(setup.snapshot(), before);
    assert_eq!(setup.recorder.events.len(), 2);
}

#[test]
fn last_call_warning() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(limits(10, 3));
    let board = board_text(turn.game());
    assert_eq!(turn.call("board", &Value::Null), board);
    let warned = turn.call("board", &Value::Null);
    assert_eq!(warned, format!("{board}\n1 call left. Call move."));
    assert!(!turn.over());
    assert_eq!(turn.call("board", &Value::Null), board);
    assert!(turn.out_of_calls());
    match &setup.recorder.events[1] {
        Event::ToolCalled { result, .. } => assert_eq!(result, &warned),
        other => panic!("{other:?}"),
    }
}

#[test]
fn last_allowed_call_can_move() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(limits(10, 2));
    assert!(
        turn.call("board", &Value::Null)
            .ends_with("\n1 call left. Call move.")
    );
    assert_eq!(turn.call("move", &json!({ "move": "e2e4" })), "ok");
    assert!(turn.moved());
    assert!(turn.over());
    assert!(!turn.out_of_calls());
    assert_eq!(setup.game.moves().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn move_tool_is_tolerant_and_emits_in_order() {
    let mut setup = Setup::new("e2e4 d7d5 e4d5 c7c6 d5c6 g8f6 c6b7 e7e6");
    let mut turn = setup.turn(Limits::default());
    let args = json!({ "move": "  B7A8Q ", "why": "free rook" });
    assert_eq!(turn.call(" Move", &args), "ok");
    let fen = turn.game().position().to_fen();
    assert_eq!(
        setup.recorder.events,
        [
            Event::ToolCalled {
                color: Color::White,
                name: " Move".into(),
                args: args.to_string(),
                result: "ok".into(),
            },
            Event::Moved {
                color: Color::White,
                mv: "b7a8q".into(),
                fen,
                ms: Some(0),
            },
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn play_spends_no_tool_call() {
    let mut setup = Setup::new("");
    let before = setup.snapshot();
    let mut turn = setup.turn(limits(10, 1));
    let illegal: Move = "e2e5".parse().unwrap();
    assert_eq!(turn.play(illegal), Err(TurnError::Illegal(illegal)));
    assert!(!turn.over());
    turn.say("thinking");
    assert_eq!(turn.play("e2e4".parse().unwrap()), Ok(()));
    assert!(turn.moved());
    assert_eq!(turn.play("d2d4".parse().unwrap()), Err(TurnError::TurnOver));
    assert_eq!(setup.game.moves().len(), 1);
    assert_ne!(setup.snapshot(), before);
    assert_eq!(
        setup.recorder.events,
        [
            Event::Said {
                color: Color::White,
                text: "thinking".into(),
            },
            Event::Moved {
                color: Color::White,
                mv: "e2e4".into(),
                fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".into(),
                ms: Some(0),
            },
        ]
    );
}

#[test]
fn legal_moves_texts() {
    let mut setup = Setup::new("");
    let mut turn = setup.turn(Limits::default());
    let all = turn.call("legal_moves", &Value::Null);
    assert_eq!(all.len(), 99);
    let mut sorted: Vec<&str> = all.split(' ').collect();
    sorted.sort();
    assert_eq!(sorted.join(" "), all);
    assert_eq!(turn.call("legal_moves", &json!({ "from": null })), all);
    assert_eq!(turn.call("legal_moves", &json!({ "from": "" })), all);
    assert_eq!(
        turn.call("legal_moves", &json!({ "from": " E2 " })),
        "e2e3 e2e4"
    );
    assert_eq!(turn.call("legal_moves", &json!({ "from": "e4" })), "none");
    assert_eq!(turn.call("legal_moves", &json!({ "from": "e7" })), "none");
    assert_eq!(turn.call("legal_moves", &json!({ "from": "a1" })), "none");
}

#[test]
fn simulate_reaches_mate_without_changing_the_game() {
    let mut setup = Setup::new("");
    let before = setup.snapshot();
    let mut turn = setup.turn(Limits::default());
    let result = turn.call("simulate", &json!({ "moves": "F2F3 e7e5  g2g4 d8h4" }));
    assert!(
        result.starts_with("simulated:\n8 r n b . k b n r\n"),
        "{result}"
    );
    assert!(
        result.ends_with(
            "\ncheckmate, black wins. last: d8h4\n\
             fen: rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3"
        ),
        "{result}"
    );
    assert!(!turn.moved());
    assert_eq!(setup.snapshot(), before);
}

#[test]
fn simulate_sees_repetition_through_real_history() {
    let mut setup = Setup::new("g1f3 g8f6 f3g1 f6g8 g1f3 g8f6");
    let before = setup.snapshot();
    let mut turn = setup.turn(Limits::default());
    let result = turn.call("simulate", &json!({ "moves": "f3g1 f6g8" }));
    assert!(
        result.contains("\ndraw by repetition. last: f6g8\n"),
        "{result}"
    );
    assert_eq!(setup.snapshot(), before);

    let mut fresh = Setup::new("g1f3 g8f6");
    let mut turn = fresh.turn(Limits::default());
    let result = turn.call("simulate", &json!({ "moves": "f3g1 f6g8" }));
    assert!(result.contains("\nwhite to move. last: f6g8\n"), "{result}");
}

#[test]
fn limits_are_per_player() {
    let mut setup = Setup::new("");
    let sim = json!({ "moves": "e2e4" });
    let mut white = setup.turn(limits(1, 30));
    assert!(white.call("simulate", &sim).starts_with("simulated:"));
    assert_eq!(
        white.call("simulate", &sim),
        "error: no simulations left this turn. Call move."
    );
    white.call("move", &json!({ "move": "e2e4" }));
    let sim = json!({ "moves": "e7e5" });
    let mut black = setup.turn(limits(3, 30));
    assert_eq!(black.color(), Color::Black);
    assert_eq!(black.limits(), &limits(3, 30));
    for _ in 0..3 {
        assert!(black.call("simulate", &sim).starts_with("simulated:"));
    }
    assert_eq!(
        black.call("simulate", &sim),
        "error: no simulations left this turn. Call move."
    );
}

#[test]
fn recorder_sends_to_subscribers() {
    let mut setup = Setup::new("");
    let mut receiver = setup.recorder.sender.subscribe();
    let mut turn = setup.turn(Limits::default());
    turn.say("hi");
    assert_eq!(
        receiver.try_recv().unwrap(),
        Event::Said {
            color: Color::White,
            text: "hi".into(),
        }
    );
    assert_eq!(setup.recorder.events.len(), 1);
}
